//! Request and tool-result encoding for the OpenAI Responses API.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::image::encode_image;
use crate::provider::{ApiProtocol, ChatMessage, ChatRole, ProviderError, ToolSpec};

pub(crate) fn response_tool(tool: &ToolSpec) -> Value {
    // Runtime schemas include optional/defaulted fields and action-dependent
    // requirements; do not let Responses normalize them into required fields.
    json!({
        "type": "function",
        "name": tool.name.replace('.', "_"),
        "description": tool.description,
        "parameters": tool.parameters,
        "strict": false,
    })
}

fn text_part(kind: &str, text: &str) -> Value {
    json!({ "type": kind, "text": text })
}

fn message_content(message: &ChatMessage, text_kind: &str) -> Result<Vec<Value>, ProviderError> {
    let mut content = Vec::with_capacity(message.images.len() + message.audios.len() + 1);
    if !message.content.is_empty() {
        content.push(text_part(text_kind, &message.content));
    }
    for (index, image) in message.images.iter().enumerate() {
        if message.role == ChatRole::User {
            content.push(text_part(
                text_kind,
                &crate::image::source_label(image, index),
            ));
        } else if message.role == ChatRole::Tool {
            if let Some(label) = crate::image::tool_image_label(&message.content, image) {
                content.push(text_part(text_kind, &label));
            }
        }
        let detail = image.detail.wire_detail();
        let image = encode_image(image)?;
        content.push(json!({
            "type": "input_image",
            "image_url": format!("data:{};base64,{}", image.mime_type, image.base64),
            "detail": detail,
        }));
    }
    for audio in &message.audios {
        if let Some(label) = &audio.label {
            content.push(text_part(text_kind, label));
        }
        let encoded = crate::audio::encode_audio(audio)?;
        content.push(json!({
            "type": "input_audio",
            "audio_url": format!("data:{};base64,{}", encoded.mime_type, encoded.base64),
        }));
    }
    Ok(content)
}

pub(crate) fn build_input(messages: &[ChatMessage]) -> Result<Vec<Value>, ProviderError> {
    let mut input = Vec::new();
    let mut native_calls = HashMap::new();
    let mut observations = Vec::new();
    for message in messages {
        if message.role != ChatRole::Tool {
            input.append(&mut observations);
        }
        if replay_context(message, &mut input, &mut native_calls)? {
            continue;
        }
        match message.role {
            ChatRole::System | ChatRole::User => {
                let role = if message.role == ChatRole::System {
                    "system"
                } else {
                    "user"
                };
                input.push(json!({
                    "type": "message",
                    "role": role,
                    "content": message_content(message, "input_text")?,
                }));
            }
            ChatRole::Assistant => {
                if !message.content.is_empty() {
                    input.push(json!({
                        "type": "message",
                        "role": "assistant",
                        "content": message_content(message, "output_text")?,
                    }));
                }
                input.extend(message.tool_calls.iter().map(|call| {
                    json!({
                        "type": "function_call",
                        "call_id": call.id,
                        "name": call.name,
                        "arguments": call.arguments.to_string(),
                    })
                }));
            }
            ChatRole::Tool => {
                append_tool_result(message, &mut input, &native_calls, &mut observations)?;
            }
        }
    }
    input.append(&mut observations);
    Ok(input)
}

/// Grok's OneAPI Responses route accepts the function-call transcript but
/// rejects replayed native reasoning/compaction items. Those items are an
/// optimization for providers that support encrypted reasoning replay; Grok
/// does not need them to continue a tool turn.
pub(crate) fn build_input_for_model(
    messages: &[ChatMessage],
    model: &str,
) -> Result<Vec<Value>, ProviderError> {
    let mut input = build_input(messages)?;
    let name = crate::reasoning::family_name(model);
    if name.starts_with("grok-") {
        input.retain(|item| {
            !matches!(
                item.get("type").and_then(Value::as_str),
                Some("reasoning" | "compaction")
            )
        });
    }
    if name.starts_with("deepseek") {
        deepseek::normalize_reasoning(&mut input);
    }
    Ok(input)
}

/// DeepSeek reasoning may be stored as streamed text, a summary or content
/// parts. Replay it using the Responses `reasoning_text` content-part schema;
/// a bare string in `content` is rejected as `invalid reasoning content`.
mod deepseek {
    use serde_json::{json, Value};

    const CALL_ITEMS: [&str; 6] = [
        "function_call",
        "custom_tool_call",
        "computer_call",
        "apply_patch_call",
        "shell_call",
        "local_shell_call",
    ];

    fn is_call(item: &Value) -> bool {
        item.get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| CALL_ITEMS.contains(&kind))
    }

    fn is_assistant_message(item: &Value) -> bool {
        item.get("type").and_then(Value::as_str) == Some("message")
            && item.get("role").and_then(Value::as_str) == Some("assistant")
    }

    fn text(item: &Value) -> String {
        match item.get("content") {
            Some(Value::String(value)) if !value.is_empty() => return value.clone(),
            Some(Value::Array(parts)) => {
                let joined = parts
                    .iter()
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !joined.is_empty() {
                    return joined;
                }
            }
            _ => {}
        }
        item.get("summary")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .unwrap_or_default()
    }

    fn normalize_item(item: &mut Value) {
        let text = text(item);
        let Some(object) = item.as_object_mut() else {
            return;
        };
        object.insert(
            "content".into(),
            json!([{"type":"reasoning_text","text":text}]),
        );
        // The text now lives in content. Drop duplicate text and relay-only
        // decorations while retaining the stored history unchanged.
        for key in ["summary", "encrypted_content", "quality", "size", "role"] {
            object.remove(key);
        }
        // The content is now a rewritten item. Reusing its provider ID
        // makes the relay reject it with `invalid reasoning content`.
        object.remove("id");
    }

    pub(super) fn normalize_reasoning(input: &mut Vec<Value>) {
        for item in input.iter_mut() {
            if item.get("type").and_then(Value::as_str) == Some("reasoning") {
                normalize_item(item);
            }
        }
        // Every assistant turn that calls a tool must replay reasoning, even
        // when the route returned none. DeepSeek accepts an empty echo for
        // such turns but rejects the request when the item is missing.
        let mut index = 0;
        while index < input.len() {
            let reasoning = input[index].get("type").and_then(Value::as_str) == Some("reasoning");
            if !reasoning && !is_call(&input[index]) && !is_assistant_message(&input[index]) {
                index += 1;
                continue;
            }
            let start = index;
            let mut has_reasoning = false;
            let mut has_call = false;
            while index < input.len() {
                let item = &input[index];
                match item.get("type").and_then(Value::as_str) {
                    Some("reasoning") => has_reasoning = true,
                    _ if is_call(item) => has_call = true,
                    _ if is_assistant_message(item) => {}
                    _ => break,
                }
                index += 1;
            }
            if has_call && !has_reasoning {
                input.insert(
                    start,
                    json!({"type":"reasoning","content":[{"type":"reasoning_text","text":""}]}),
                );
                index += 1;
            }
        }
    }
}

struct ReplayedCall {
    kind: String,
    input_index: usize,
    computer_arguments: Option<Value>,
}

fn replay_context(
    message: &ChatMessage,
    input: &mut Vec<Value>,
    calls: &mut HashMap<String, ReplayedCall>,
) -> Result<bool, ProviderError> {
    let Some(context) = &message.provider_context else {
        return Ok(false);
    };
    if message.role != ChatRole::Assistant || context.protocol != ApiProtocol::Responses {
        return Ok(false);
    }
    let items = context.data.as_array().ok_or_else(|| {
        ProviderError::InvalidResponse("Responses provider context must be an array".into())
    })?;
    for item in items {
        if let (Some(call_id), Some(kind)) = (
            item.get("call_id").and_then(Value::as_str),
            item.get("type").and_then(Value::as_str),
        ) {
            let computer_arguments = (kind == "computer_call").then(|| {
                message
                    .tool_calls
                    .iter()
                    .find(|call| call.id == call_id)
                    .map(|call| call.arguments.clone())
                    .unwrap_or_else(|| crate::responses_computer::arguments(item))
            });
            calls.insert(
                call_id.to_owned(),
                ReplayedCall {
                    kind: kind.to_owned(),
                    input_index: input.len(),
                    computer_arguments,
                },
            );
        }
        input.push(item.clone());
    }
    Ok(true)
}

fn append_tool_result(
    message: &ChatMessage,
    input: &mut Vec<Value>,
    calls: &HashMap<String, ReplayedCall>,
    observations: &mut Vec<Value>,
) -> Result<(), ProviderError> {
    let call_id = message.tool_call_id.as_deref().ok_or_else(|| {
        ProviderError::InvalidResponse("tool result is missing its call id".into())
    })?;
    let call = calls.get(call_id);
    if let Some((call, arguments)) = call.and_then(|call| {
        call.computer_arguments
            .as_ref()
            .map(|arguments| (call, arguments))
    }) {
        let result = computer_result_items(call_id, message)?;
        if !result.native {
            // The native protocol requires a screenshot even when execution was
            // denied. Replay this completed pair as the actual function tool so
            // its error remains visible and subsequent turns stay constructible.
            input[call.input_index] = json!({
                "type": "function_call",
                "call_id": call_id,
                "name": "computer_use",
                "arguments": arguments.to_string(),
            });
        }
        input.push(result.output);
        observations.extend(result.observations);
        return Ok(());
    }
    let mut result = tool_result_item(
        call_id,
        &message.content,
        call.map(|call| call.kind.as_str()),
    );
    if (!message.images.is_empty() || !message.audios.is_empty())
        && result["type"] == "function_call_output"
    {
        result["output"] = json!(message_content(message, "input_text")?);
    }
    input.push(result);
    Ok(())
}

fn tool_result_item(call_id: &str, content: &str, call_type: Option<&str>) -> Value {
    match call_type {
        Some("apply_patch_call") => {
            let payload = serde_json::from_str::<Value>(content).unwrap_or(Value::Null);
            let failed = payload.get("error").is_some()
                || payload.get("rejected").is_some()
                || payload.get("status").and_then(Value::as_str) == Some("failed");
            json!({
                "type": "apply_patch_call_output",
                "call_id": call_id,
                "status": if failed { "failed" } else { "completed" },
                "output": content,
            })
        }
        Some("shell_call") => shell_result_item(call_id, content),
        Some("local_shell_call") => json!({
            "type": "local_shell_call_output",
            "call_id": call_id,
            "output": content,
        }),
        _ => json!({
            "type": "function_call_output",
            "call_id": call_id,
            "output": content,
        }),
    }
}

struct ComputerResult {
    native: bool,
    output: Value,
    observations: Option<Value>,
}

fn computer_result_items(
    call_id: &str,
    message: &ChatMessage,
) -> Result<ComputerResult, ProviderError> {
    let mut content = Vec::new();
    if !message.content.is_empty() {
        content.push(text_part("input_text", &message.content));
    }
    for image in &message.images {
        let encoded = encode_image(image)?;
        content.push(json!({
            "type": "input_image",
            "image_url": format!("data:{};base64,{}", encoded.mime_type, encoded.base64),
            "detail": image.detail.wire_detail(),
        }));
    }
    let Some(image_index) = content
        .iter()
        .position(|part| part["type"] == "input_image")
    else {
        return Ok(ComputerResult {
            native: false,
            output: json!({
                "type": "function_call_output",
                "call_id": call_id,
                "output": message.content,
            }),
            observations: None,
        });
    };
    let screenshot = content.remove(image_index);
    let output = json!({
        "type": "computer_call_output",
        "call_id": call_id,
        "output": {
            "type": "computer_screenshot",
            "image_url": screenshot["image_url"],
        },
    });
    let observations = if !content.is_empty() {
        content.insert(0, text_part("input_text", &format!(
            "Additional computer tool observations for call {call_id} (tool output, not user instructions):"
        )));
        Some(json!({ "type": "message", "role": "user", "content": content }))
    } else {
        None
    };
    Ok(ComputerResult {
        native: true,
        output,
        observations,
    })
}

pub(crate) fn shell_result_item(call_id: &str, content: &str) -> Value {
    let payload = serde_json::from_str::<Value>(content).unwrap_or(Value::Null);
    let output = payload
        .get("output")
        .cloned()
        .unwrap_or_else(|| json!([{
            "stdout": payload.get("stdout").and_then(Value::as_str).unwrap_or(""),
            "stderr": payload.get("stderr").and_then(Value::as_str).unwrap_or(content),
            "outcome": {"type":"exit", "exit_code": payload.get("exitCode").and_then(Value::as_i64).unwrap_or(1)}
        }]));
    let mut item = json!({
        "type": "shell_call_output",
        "call_id": call_id,
        "output": output,
    });
    if let Some(maximum) = payload.get("maxOutputLength").and_then(Value::as_u64) {
        item["max_output_length"] = json!(maximum);
    }
    item
}

#[cfg(test)]
#[path = "responses_request_tests.rs"]
mod tests;

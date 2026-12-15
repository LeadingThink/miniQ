use super::*;
use crate::{ChatImage, ToolSpec};

fn provider() -> AnthropicProvider {
    AnthropicProvider::new(ProviderConfig {
        base_url: "https://example.test/v1".into(),
        api_key: String::new(),
        model: "claude-test".into(),
        api_protocol: ApiProtocol::AnthropicMessages,
        reasoning_effort: None,
    })
}

fn request(messages: Vec<ChatMessage>) -> CompletionRequest {
    CompletionRequest {
        context_compact_threshold: None,
        trace: Default::default(),
        messages,
        tools: vec![ToolSpec {
            name: "file.read".into(),
            description: "Read a file".into(),
            parameters: json!({"type":"object"}),
        }],
        temperature: None,
        max_output_tokens: Some(4096),
    }
}

#[test]
fn no_tools_explicitly_disables_native_tool_use_without_disabling_normal_tools() {
    let mut completion = request(vec![ChatMessage::user("summarize")]);
    assert!(provider()
        .build_body(&completion)
        .get("tool_choice")
        .is_none());
    completion.tools.clear();
    let body = provider().build_body(&completion);
    assert_eq!(body["tool_choice"], json!({"type":"none"}));
    assert!(body.get("tools").is_none());
}

#[test]
fn claude_tasks_cache_only_stable_context_and_enable_supported_thinking() {
    let mut adapter = provider();
    adapter.config.model = "anthropic/claude-opus-5-5".into();
    let prefix = crate::SYSTEM_CONTEXT_SECTION_PREFIX;
    let mut completion = request(vec![
        ChatMessage::system(format!("Stable base{prefix}runtime\">\nworkspace info")),
        ChatMessage::user("Find the call site"),
    ]);
    let body = adapter.build_body(&completion);
    assert_eq!(body["thinking"], json!({"type":"adaptive"}));
    assert!(body.get("output_config").is_none());
    assert_eq!(
        body["system"],
        json!([
            {"type":"text", "text":"Stable base", "cache_control":{"type":"ephemeral"}},
            {"type":"text", "text":format!("{prefix}runtime\">\nworkspace info")}
        ])
    );
    adapter.config.reasoning_effort = Some(miniq_protocol::ReasoningEffort::Low);
    assert_eq!(
        adapter.build_body(&completion)["output_config"]["effort"],
        "low"
    );
    adapter.config.reasoning_effort = None;
    completion.trace.purpose = crate::ModelCallPurpose::Compaction;
    let body = adapter.build_body(&completion);
    assert!(body.get("thinking").is_none());
    assert!(body["system"].is_string());

    completion.trace.purpose = crate::ModelCallPurpose::Task;
    adapter.config.model = "claude-opus-4-5".into();
    assert!(adapter.build_body(&completion).get("thinking").is_none());
    adapter.config.model = "deepseek-v4-pro".into();
    let body = adapter.build_body(&completion);
    assert!(body.get("thinking").is_none());
    assert!(body["system"].is_string());
}

#[test]
fn refusal_retains_diagnostics_and_is_not_an_empty_completion_retry() {
    let mut decoder = AnthropicDecoder::default();
    let event = decode(
        &mut decoder,
        json!({
            "type":"message_delta", "delta":{"stop_reason":"refusal"},
            "usage":{"output_tokens":0}
        }),
    );
    assert!(event.terminal);
    assert!(event.items.iter().any(|item| matches!(item,
        Ok(ChatDelta::ResponseInfo(info)) if info.stop_reason.as_deref() == Some("refusal")
    )));
    assert!(event
        .items
        .iter()
        .any(|item| matches!(item, Err(ProviderError::Refusal))));
    assert!(!ProviderError::Refusal.is_retryable());
}

#[test]
fn builds_messages_system_tools_and_grouped_tool_results() {
    let body = provider().build_body(&request(vec![
        ChatMessage::system("system"),
        ChatMessage::user("hello"),
        ChatMessage::tool_result("call-1", "one"),
        ChatMessage::tool_result("call-2", "two"),
    ]));
    assert_eq!(body["system"], "system");
    assert_eq!(body["tools"][0]["name"], "file_read");
    assert_eq!(body["messages"][0]["content"].as_array().unwrap().len(), 3);
    assert_eq!(body["messages"][0]["content"][1]["tool_use_id"], "call-1");
    assert_eq!(body["messages"][0]["content"][1]["is_error"], false);
}

#[test]
fn removes_unsupported_root_combinators_from_tool_schemas() {
    let mut completion = request(vec![ChatMessage::user("use tools")]);
    completion.tools = vec![
        ToolSpec {
            name: "apply_patch".into(),
            description: "Patch files".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "operation": {
                        "oneOf": [
                            {"type":"object","properties":{"type":{"const":"create_file"}}},
                            {"type":"object","properties":{"type":{"const":"delete_file"}}}
                        ]
                    },
                    "patch": {"type": "string"}
                },
                "oneOf": [{"required":["operation"]}, {"required":["patch"]}]
            }),
        },
        ToolSpec {
            name: "custom".into(),
            description: "Plugin tool".into(),
            parameters: json!({
                "anyOf": [
                    {"type":"object","properties":{"path":{"type":"string"}}},
                    {"type":"object","properties":{"query":{"type":"string"}}}
                ]
            }),
        },
    ];

    let body = provider().build_body(&completion);
    for schema in body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| &tool["input_schema"])
    {
        assert_eq!(schema["type"], "object");
        assert!(schema.get("oneOf").is_none());
        assert!(schema.get("anyOf").is_none());
        assert!(schema.get("allOf").is_none());
    }
    assert_eq!(
        body["tools"][0]["input_schema"]["properties"]["operation"]["properties"]["type"]["enum"],
        json!(["create_file", "delete_file"])
    );
    assert_eq!(
        body["tools"][1]["input_schema"]["properties"]["path"]["type"],
        "string"
    );
    assert_eq!(
        body["tools"][1]["input_schema"]["properties"]["query"]["type"],
        "string"
    );
}

#[test]
fn merges_every_tagged_action_and_keeps_only_common_required_fields() {
    let schema = anthropic_input_schema(&json!({
        "oneOf":[
            {"type":"object","required":["action"],"properties":{
                "action":{"type":"string","enum":["list"]},
                "limit":{"type":"integer","minimum":1,"maximum":50}
            }},
            {"type":"object","required":["action","ids"],"properties":{
                "action":{"type":"string","enum":["read"]},
                "ids":{"type":"array","items":{"type":"string"},"minItems":1}
            }},
            {"type":"object","required":["action","id"],"properties":{
                "action":{"type":"string","const":"sources"},
                "id":{"type":"string"}
            }}
        ]
    }));
    assert_eq!(
        schema["properties"]["action"]["enum"],
        json!(["list", "read", "sources"])
    );
    assert_eq!(schema["required"], json!(["action"]));
    assert_eq!(schema["properties"]["limit"]["maximum"], 50);
    assert_eq!(schema["properties"]["ids"]["minItems"], 1);
    assert_eq!(schema["properties"]["id"]["type"], "string");
    assert!(schema.get("oneOf").is_none());
}

#[test]
fn marks_structured_tool_failures_for_claude() {
    let body = provider().build_body(&request(vec![ChatMessage::tool_result(
        "call-1",
        r#"{"error":"denied"}"#,
    )]));
    assert_eq!(body["messages"][0]["content"][0]["is_error"], true);
}

#[test]
fn replays_signed_thinking_blocks_without_modification() {
    let context = json!([
        {"type":"thinking","thinking":"private","signature":"signed"},
        {"type":"tool_use","id":"call-1","name":"file_read","input":{"path":"README.md"}}
    ]);
    let mut assistant = ChatMessage::assistant("");
    assistant.provider_context = Some(ProviderContext {
        protocol: ApiProtocol::AnthropicMessages,
        data: context.clone(),
    });
    let body = provider().build_body(&request(vec![assistant]));
    assert_eq!(body["messages"][0]["content"], context);
}

#[test]
fn encodes_images_as_anthropic_source_blocks() {
    let path = std::env::temp_dir().join("miniq-anthropic-image.png");
    std::fs::write(&path, [0x89_u8, b'P', b'N', b'G']).unwrap();
    let mut message = ChatMessage::user("inspect");
    message.images.push(ChatImage {
        detail: crate::ImageDetail::Auto,
        path: path.to_string_lossy().into_owned(),
        mime_type: "image/png".into(),
    });
    let body = provider().build_body(&request(vec![message]));
    assert_eq!(
        body["messages"][0]["content"][2]["source"]["type"],
        "base64"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn default_oneapi_channel_never_swaps_images_for_remote_references() {
    // The gateway resolves `source.type: url` itself and reports a storage fetch
    // that overruns its deadline as a failed request, so this protocol must not
    // offer an uploader even on the channel that supports one.
    let provider = AnthropicProvider::new(ProviderConfig {
        base_url: "https://oneapi.zaiwenai.com/v1".into(),
        api_key: "fixture-key".into(),
        model: "claude-test".into(),
        api_protocol: ApiProtocol::AnthropicMessages,
        reasoning_effort: None,
    });
    assert!(provider.media_uploader().is_none());
}

#[test]
fn tool_results_preserve_images_inside_the_tool_use_pair() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("image.png");
    std::fs::write(&path, [0x89_u8, b'P', b'N', b'G']).unwrap();
    let mut message = ChatMessage::tool_result("toolu-image", "observation metadata");
    message.images.push(ChatImage {
        path: path.to_string_lossy().into(),
        mime_type: "image/png".into(),
        detail: crate::ImageDetail::High,
    });
    let body = provider().build_body(&request(vec![message]));
    let result = &body["messages"][0]["content"][0];
    assert_eq!(result["type"], "tool_result");
    assert_eq!(result["tool_use_id"], "toolu-image");
    assert_eq!(result["content"][0]["text"], "observation metadata");
    assert_eq!(result["content"][1]["source"]["type"], "base64");
    assert_eq!(result["content"][1]["source"]["media_type"], "image/png");
    assert_eq!(result["is_error"], false);
}

#[test]
fn video_tool_results_interleave_labels_and_note_unsupported_audio() {
    let directory = tempfile::tempdir().unwrap();
    let frame_id = "cc8091e1-3bf0-4b0f-b699-260f2ac9e081";
    let image_path = directory.path().join(format!("{frame_id}.png"));
    std::fs::write(&image_path, [0x89_u8, b'P', b'N', b'G']).unwrap();
    let wav_path = directory.path().join("clip.wav");
    std::fs::write(&wav_path, b"RIFFwavdata").unwrap();
    let mut message = ChatMessage::tool_result(
        "toolu-video",
        json!({
            "kind": "video_visual",
            "frames": [{"index": 0, "timestampSeconds": 1.6, "label": "00:01.600", "screenshot": {"id": frame_id}}]
        })
        .to_string(),
    );
    message.images.push(ChatImage {
        path: image_path.to_string_lossy().into(),
        mime_type: "image/png".into(),
        detail: crate::ImageDetail::High,
    });
    message.audios.push(crate::ChatAudio {
        path: wav_path.to_string_lossy().into(),
        mime_type: "audio/wav".into(),
        format: "wav".into(),
        label: Some("Audio samples [0, 24000) at 24000 Hz.".into()),
    });
    let body = provider().build_body(&request(vec![message]));
    let content = body["messages"][0]["content"][0]["content"]
        .as_array()
        .unwrap();
    assert_eq!(content[1]["text"], "Frame at 1.600 seconds (00:01.600).");
    assert_eq!(content[2]["type"], "image");
    assert!(content[3]["text"]
        .as_str()
        .unwrap()
        .contains("transcribe_audio"));
}

fn decode(decoder: &mut AnthropicDecoder, event: Value) -> DecodedEvent {
    decoder.decode(&format!("data: {event}"))
}

#[test]
fn decodes_text_tool_json_and_signed_thinking() {
    let mut decoder = AnthropicDecoder::default();
    decode(
        &mut decoder,
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
    );
    let thinking = decode(
        &mut decoder,
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"reason"}}),
    );
    assert!(matches!(&thinking.items[..], [Ok(ChatDelta::Reasoning(text))] if text == "reason"));
    let signature = decode(
        &mut decoder,
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"signed"}}),
    );
    assert!(signature.items.is_empty());
    decode(
        &mut decoder,
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"call-1","name":"file_read","input":{}}}),
    );
    decode(
        &mut decoder,
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}),
    );
    decode(
        &mut decoder,
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"README.md\"}"}}),
    );
    let tool = decode(&mut decoder, json!({"type":"content_block_stop","index":1}));
    assert!(
        matches!(&tool.items[0], Ok(ChatDelta::ToolCall(call)) if call.id == "call-1" && call.arguments["path"] == "README.md")
    );

    let done = decode(&mut decoder, json!({"type":"message_stop"}));
    assert!(
        matches!(&done.items[0], Ok(ChatDelta::Context(context)) if context.data[0]["signature"] == "signed")
    );
    assert!(matches!(done.items[1], Ok(ChatDelta::Finished)));
}

#[test]
fn surfaces_anthropic_errors_and_output_limits() {
    let error = decode(
        &mut AnthropicDecoder::default(),
        json!({"type":"error","error":{"type":"overloaded_error","message":"busy"}}),
    );
    assert!(
        matches!(&error.items[0], Err(ProviderError::Transient(detail)) if detail.contains("busy"))
    );

    let file_timeout = decode(
        &mut AnthropicDecoder::default(),
        json!({
            "type":"error",
            "error": {
                "type":"invalid_request_error",
                "message":"The request timed out while trying to download the file."
            }
        }),
    );
    assert!(matches!(
        &file_timeout.items[0],
        Err(ProviderError::Transient(detail))
            if detail.contains("timed out while trying to download the file")
    ));

    let limit = decode(
        &mut AnthropicDecoder::default(),
        json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"}}),
    );
    assert!(matches!(
        limit.items[1],
        Err(ProviderError::OutputLimitReached(_))
    ));

    let context_limit = decode(
        &mut AnthropicDecoder::default(),
        json!({"type":"message_delta","delta":{"stop_reason":"model_context_window_exceeded"}}),
    );
    assert!(matches!(
        context_limit.items[1],
        Err(ProviderError::ContextWindowExceeded)
    ));
}

#[test]
fn preserves_streamed_citations_in_provider_context() {
    let mut decoder = AnthropicDecoder::default();
    decode(
        &mut decoder,
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"source"}}),
    );
    decode(
        &mut decoder,
        json!({
            "type":"content_block_delta",
            "index":0,
            "delta":{
                "type":"citations_delta",
                "citation":{"type":"web_search_result_location","url":"https://example.test"}
            }
        }),
    );

    let done = decode(&mut decoder, json!({"type":"message_stop"}));

    assert!(matches!(
        &done.items[0],
        Ok(ChatDelta::Context(context))
            if context.data[0]["citations"][0]["url"] == "https://example.test"
    ));
}

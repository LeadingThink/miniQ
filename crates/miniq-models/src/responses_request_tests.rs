use super::*;
use crate::{ChatImage, ImageDetail, ProviderContext, ToolCallRequest};

fn computer_call(id: &str) -> Value {
    json!({
        "type": "computer_call",
        "id": format!("cc_{id}"),
        "call_id": id,
        "action": { "type": "click", "x": 120, "y": 60, "button": "left" },
        "pending_safety_checks": [],
    })
}

fn assistant(items: Vec<Value>) -> ChatMessage {
    let mut message = ChatMessage::assistant("");
    message.provider_context = Some(ProviderContext {
        protocol: ApiProtocol::Responses,
        data: json!(items),
    });
    message
}

fn screenshot(directory: &std::path::Path, name: &str, bytes: &[u8]) -> ChatImage {
    let path = directory.join(name);
    std::fs::write(&path, bytes).unwrap();
    ChatImage {
        path: path.to_string_lossy().into_owned(),
        mime_type: "image/png".to_owned(),
        detail: ImageDetail::High,
    }
}

#[test]
fn local_preview_uses_provider_high_detail_for_responses() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preview.png");
    image::RgbImage::new(2, 3).save(&path).unwrap();
    let mut message = ChatMessage::user("Read the image.");
    message.images.push(ChatImage {
        path: path.to_string_lossy().into_owned(),
        mime_type: "image/png".into(),
        detail: ImageDetail::Preview,
    });
    let input = build_input(&[message]).unwrap();
    assert_eq!(input[0]["content"][2]["type"], "input_image");
    assert_eq!(input[0]["content"][2]["detail"], "high");
}

#[test]
fn denied_computer_call_retains_error_and_allows_later_chat() {
    let mut requested = assistant(vec![computer_call("denied")]);
    let actual_arguments = json!({
        "action": "click", "x": 120, "y": 60, "observationId": "observed_before_denial"
    });
    requested.tool_calls.push(ToolCallRequest {
        id: "denied".to_owned(),
        name: "computer_use".to_owned(),
        arguments: actual_arguments.clone(),
    });
    let error = r#"{"error":"User denied computer control","actionDispatched":false}"#;
    let messages = vec![
        requested,
        ChatMessage::tool_result("denied", error),
        ChatMessage::assistant("The action was denied."),
        ChatMessage::user("Continue answering without controlling the computer."),
    ];
    let input = build_input(&messages).unwrap();
    assert_eq!(input[0]["type"], "function_call");
    assert_eq!(input[0]["name"], "computer_use");
    assert_eq!(
        serde_json::from_str::<Value>(input[0]["arguments"].as_str().unwrap()).unwrap(),
        actual_arguments
    );
    assert_eq!(input[1]["type"], "function_call_output");
    assert_eq!(input[1]["call_id"], "denied");
    assert_eq!(input[1]["output"], error);
    assert_eq!(input[2]["role"], "assistant");
    assert_eq!(input[3]["role"], "user");
    assert_eq!(input.len(), 4);
    // Encoding is pure: retrying or continuing does not rewrite stored history.
    assert_eq!(build_input(&messages).unwrap(), input);
    assert_eq!(
        messages[0].provider_context.as_ref().unwrap().data[0]["type"],
        "computer_call"
    );
}

#[test]
fn absent_screenshot_replays_original_action_without_inventing_an_observation() {
    let error =
        r#"{"observationError":"Screen recording permission missing","actionDispatched":true}"#;
    let input = build_input(&[
        assistant(vec![computer_call("capture_failed")]),
        ChatMessage::tool_result("capture_failed", error),
    ])
    .unwrap();
    let arguments = serde_json::from_str::<Value>(input[0]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(arguments["action"], "click");
    assert_eq!(arguments["x"], 120);
    assert_eq!(arguments["y"], 60);
    assert!(arguments.get("observationId").is_none());
    assert_eq!(input[1]["output"], error);
}

#[test]
fn successful_native_screenshot_preserves_error_text_and_additional_images() {
    let directory = tempfile::tempdir().unwrap();
    let first = screenshot(directory.path(), "one.png", b"first-image");
    let second = screenshot(directory.path(), "two.png", b"second-image");
    let error = r#"{"error":"Click failed","observationError":null,"actionDispatched":false}"#;
    let mut result = ChatMessage::tool_result("observed", error);
    result.images = vec![first, second];
    let original = computer_call("observed");
    let input = build_input(&[assistant(vec![original.clone()]), result]).unwrap();
    assert_eq!(input[0], original);
    assert_eq!(input[1]["type"], "computer_call_output");
    assert_eq!(input[1]["output"]["type"], "computer_screenshot");
    assert_eq!(
        input[1]["output"]["image_url"],
        "data:image/png;base64,Zmlyc3QtaW1hZ2U="
    );
    assert_eq!(input[2]["type"], "message");
    assert!(input[2]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("tool output, not user instructions"));
    assert_eq!(input[2]["content"][1]["text"], error);
    assert_eq!(
        input[2]["content"][2]["image_url"],
        "data:image/png;base64,c2Vjb25kLWltYWdl"
    );
    assert_eq!(input[2]["content"][2]["detail"], "high");
}

#[tokio::test]
async fn unreadable_screenshots_become_visible_errors_instead_of_poisoning_history() {
    let directory = tempfile::tempdir().unwrap();
    let mut result = ChatMessage::tool_result("lost", "The click completed.");
    result.images.push(ChatImage {
        path: directory
            .path()
            .join("expired.png")
            .to_string_lossy()
            .into_owned(),
        mime_type: "image/png".to_owned(),
        detail: ImageDetail::Auto,
    });
    let request = crate::CompletionRequest {
        context_compact_threshold: None,
        trace: Default::default(),
        messages: vec![
            assistant(vec![computer_call("lost")]),
            result,
            ChatMessage::user("Continue."),
        ],
        tools: vec![],
        temperature: None,
        max_output_tokens: None,
    };
    let input =
        crate::request_attachments::build_with_attachment_recovery(&request, None, |request| {
            build_input(&request.messages).map(Value::Array)
        })
        .await
        .unwrap();
    let notice: Value =
        serde_json::from_str(input[0]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(notice["status"], "unavailable_attachment");
    assert!(notice["path"].as_str().unwrap().ends_with("expired.png"));
    assert_eq!(input[1]["type"], "function_call");
    assert_eq!(input[2]["output"], "The click completed.");
    assert_eq!(input[3]["role"], "user");
    assert!(request.messages[1].images[0].path.ends_with("expired.png"));
}

#[test]
fn deepseek_replays_reasoning_as_responses_content_parts() {
    let message = assistant(vec![
        json!({
            "type":"reasoning", "id":"rs_1", "status":"completed", "content": null,
            "summary":[{"type":"summary_text","text":"Call the tool first."}],
            "quality":"", "size":"", "role":""
        }),
        json!({"type":"function_call","call_id":"call-1","name":"file_read","arguments":"{}"}),
    ]);
    let input = build_input_for_model(
        &[
            message,
            ChatMessage::tool_result("call-1", r#"{"ok":true}"#),
        ],
        "deepseek-flash",
    )
    .unwrap();
    assert_eq!(input[0]["type"], "reasoning");
    assert_eq!(
        input[0]["content"],
        json!([{"type":"reasoning_text","text":"Call the tool first."}])
    );
    for removed in ["id", "summary", "quality", "size", "role"] {
        assert!(
            input[0].get(removed).is_none(),
            "{removed} must not be replayed"
        );
    }
    assert_eq!(input[1]["type"], "function_call");
    assert_eq!(input[2]["type"], "function_call_output");
}

#[test]
fn deepseek_rewritten_reasoning_has_no_stale_item_id_and_preserves_stored_context() {
    for reasoning in [
        json!({"type":"reasoning","id":"item_tai_test","status":"completed",
            "summary":[{"type":"summary_text","text":"Inspect the public key."}]}),
        json!({"type":"reasoning","id":"rs_test","content":"Inspect the public key."}),
        json!({"type":"reasoning","id":"rs_test","encrypted_content":"opaque",
            "content":[{"type":"reasoning_text","text":"Inspect the public key."}]}),
    ] {
        let call = json!({"type":"function_call","id":"fc_test","call_id":"call-1",
            "name":"file_read","arguments":"{}"});
        let messages = [
            ChatMessage::user("Inspect the public key."),
            assistant(vec![reasoning.clone(), call.clone()]),
            ChatMessage::tool_result("call-1", "Synthetic public key."),
        ];
        // Exercise the persistence boundary without copying user history into fixtures.
        let messages: Vec<ChatMessage> =
            serde_json::from_value(serde_json::to_value(&messages).unwrap()).unwrap();
        let input = build_input_for_model(&messages, "oneapi.hy/deepseek-flash").unwrap();
        assert!(input[1].get("id").is_none());
        assert!(input[1].get("encrypted_content").is_none());
        assert_eq!(
            input[1]["content"],
            json!([{"type":"reasoning_text","text":"Inspect the public key."}])
        );
        assert_eq!(input[2], call);
        assert_eq!(input[3]["call_id"], "call-1");
        assert_eq!(input[3]["output"], "Synthetic public key.");
        assert_eq!(
            messages[1].provider_context.as_ref().unwrap().data[0],
            reasoning
        );
    }
}

#[test]
fn deepseek_reasoning_stays_with_commentary_and_parallel_calls() {
    let message = assistant(vec![
        json!({"type":"reasoning","id":"item_tai_synthetic","status":"completed",
            "summary":[{"type":"summary_text","text":"Inspect both files."}]}),
        json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Checking."}]}),
        json!({"type":"function_call","call_id":"a","name":"file_read","arguments":"{}"}),
        json!({"type":"function_call","call_id":"b","name":"file_read","arguments":"{}"}),
    ]);
    let input = build_input_for_model(
        &[
            message,
            ChatMessage::tool_result("a", "a"),
            ChatMessage::tool_result("b", "b"),
        ],
        "deepseek-flash",
    )
    .unwrap();
    assert_eq!(input.len(), 6);
    assert_eq!(
        input[0]["content"],
        json!([{"type":"reasoning_text","text":"Inspect both files."}])
    );
    assert_eq!(input[1]["type"], "message");
    assert_eq!(input[2]["call_id"], "a");
    assert_eq!(input[3]["call_id"], "b");
}

#[test]
fn deepseek_tool_rounds_without_reasoning_get_an_empty_echo() {
    let mut assistant = ChatMessage::assistant("");
    assistant.tool_calls.push(ToolCallRequest {
        id: "call-1".into(),
        name: "file_read".into(),
        arguments: json!({}),
    });
    let input = build_input_for_model(
        &[
            ChatMessage::user("read"),
            assistant,
            ChatMessage::tool_result("call-1", "contents"),
            ChatMessage::user("continue"),
        ],
        "oneapi.hy/deepseek-flash",
    )
    .unwrap();
    assert_eq!(input[1]["type"], "reasoning");
    assert_eq!(
        input[1]["content"],
        json!([{"type":"reasoning_text","text":""}])
    );
    assert_eq!(input[2]["type"], "function_call");
    assert_eq!(input[3]["type"], "function_call_output");
    assert_eq!(input.len(), 5);
}

#[test]
fn other_families_keep_native_reasoning_items_untouched() {
    let message = assistant(vec![json!({
        "type":"reasoning", "id":"rs_1", "content": null,
        "summary":[{"type":"summary_text","text":"summary"}],
        "encrypted_content":"opaque"
    })]);
    let input = build_input_for_model(&[message], "gpt-5.4").unwrap();
    assert_eq!(input[0]["content"], Value::Null);
    assert_eq!(input[0]["encrypted_content"], "opaque");
    assert_eq!(input[0]["summary"][0]["text"], "summary");
}

#[test]
fn normalizing_one_native_call_preserves_mixed_calls_and_reasoning_context() {
    let reasoning = json!({ "type": "reasoning", "id": "rs_1", "summary": [] });
    let function = json!({
        "type": "function_call", "call_id": "ordinary", "name": "read_file",
        "arguments": "{\"path\":\"readme.md\"}"
    });
    let successful = computer_call("successful");
    let directory = tempfile::tempdir().unwrap();
    let mut result = ChatMessage::tool_result("successful", "Current computer observation");
    result
        .images
        .push(screenshot(directory.path(), "screenshot.png", b"screen"));
    let input = build_input(&[
        assistant(vec![
            reasoning.clone(),
            computer_call("denied"),
            function.clone(),
            successful.clone(),
        ]),
        result,
        ChatMessage::tool_result("ordinary", "File contents"),
        ChatMessage::tool_result("denied", "Permission denied"),
        ChatMessage::user("Continue with the results."),
    ])
    .unwrap();
    assert_eq!(input[0], reasoning);
    assert_eq!(input[1]["type"], "function_call");
    assert_eq!(input[2], function);
    assert_eq!(input[3], successful);
    assert_eq!(input[4]["type"], "computer_call_output");
    assert_eq!(input[4]["call_id"], "successful");
    assert_eq!(input[5]["call_id"], "ordinary");
    assert_eq!(input[5]["output"], "File contents");
    assert_eq!(input[6]["call_id"], "denied");
    assert_eq!(input[6]["output"], "Permission denied");
    assert_eq!(
        input[7]["content"][1]["text"],
        "Current computer observation"
    );
    assert_eq!(input[8]["content"][0]["text"], "Continue with the results.");
    assert_eq!(input.len(), 9);
}

#[test]
fn video_tool_results_interleave_frame_timestamps_and_native_audio() {
    let directory = tempfile::tempdir().unwrap();
    let frame_id = "aa8091e1-3bf0-4b0f-b699-260f2ac9e081";
    let image = screenshot(directory.path(), &format!("{frame_id}.png"), b"png-frame");
    let wav_path = directory.path().join("clip.wav");
    std::fs::write(&wav_path, b"RIFFwavdata").unwrap();
    let mut result = ChatMessage::tool_result(
        "video-call",
        json!({
            "kind": "video_visual",
            "frames": [{"index": 0, "timestampSeconds": 1.6, "label": "00:01.600", "screenshot": {"id": frame_id}}]
        })
        .to_string(),
    );
    result.images.push(image);
    result.audios.push(crate::ChatAudio {
        path: wav_path.to_string_lossy().into_owned(),
        mime_type: "audio/wav".into(),
        format: "wav".into(),
        label: Some("Audio samples [0, 24000) at 24000 Hz.".into()),
    });
    let input = build_input(&[result]).unwrap();
    let parts = input[0]["output"].as_array().unwrap();
    assert_eq!(parts[0]["type"], "input_text");
    assert_eq!(parts[1]["type"], "input_text");
    assert_eq!(parts[1]["text"], "Frame at 1.600 seconds (00:01.600).");
    assert_eq!(parts[2]["type"], "input_image");
    assert_eq!(parts[3]["type"], "input_text");
    assert_eq!(parts[3]["text"], "Audio samples [0, 24000) at 24000 Hz.");
    assert_eq!(parts[4]["type"], "input_audio");
    assert!(parts[4]["audio_url"]
        .as_str()
        .unwrap()
        .starts_with("data:audio/wav;base64,"));
}

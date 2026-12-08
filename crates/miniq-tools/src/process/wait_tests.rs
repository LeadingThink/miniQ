use crate::{ProcessInputTool, ProcessOutputTool, Tool};
use serde_json::json;

#[test]
fn only_blocking_pending_process_reads_bypass_the_loop_guard() {
    let running = json!({"shellId":"shell_1","status":"running","ok":true});
    for input in [
        json!({"id":"shell_1","block":true}),
        json!({"id":"shell_1","yieldTimeMs":1}),
    ] {
        assert!(ProcessOutputTool.is_pending_wait(&input, &running));
        for output in [
            json!({"shellId":"shell_1","status":"completed","ok":true}),
            json!({"shellId":"shell_1","status":"failed","ok":false}),
            json!({"shellId":"shell_1","status":"running","ok":false}),
            json!({"shellId":"shell_2","status":"running","ok":true}),
            json!({"error":"not owned"}),
        ] {
            assert!(!ProcessOutputTool.is_pending_wait(&input, &output));
        }
    }
    for input in [
        json!({"id":"shell_1"}),
        json!({"id":"shell_1","block":false,"timeoutSecs":60}),
        json!({"id":"shell_1","block":true,"yieldTimeMs":0}),
        json!({"id":"shell_1","block":true,"timeoutSecs":0}),
        json!({"id":"shell_1","block":true,"timeoutSecs":601}),
        json!({"id":"shell_1","timeoutSecs":1,"yieldTimeMs":1}),
        json!({"id":"shell_1","block":true,"unknown":true}),
        json!({"id":"agent_1","block":true}),
    ] {
        assert!(!ProcessOutputTool.is_pending_wait(&input, &running));
    }
}

#[test]
fn stdin_writes_and_eof_never_bypass_the_loop_guard() {
    let running = json!({"shellId":"shell_1","status":"running","ok":true});
    for input in [
        json!({"id":"shell_1"}),
        json!({"id":"shell_1","chars":"","yieldTimeMs":1}),
    ] {
        assert!(ProcessInputTool.is_pending_wait(&input, &running));
        assert!(!ProcessInputTool.is_pending_wait(
            &input,
            &json!({"shellId":"shell_1","status":"completed","ok":true}),
        ));
    }
    for input in [
        json!({"id":"shell_1","chars":"echo repeat\n"}),
        json!({"id":"shell_1","chars":"\u{0003}"}),
        json!({"id":"shell_1","eof":true}),
        json!({"id":"shell_1","yieldTimeMs":0}),
        json!({"id":"shell_1","yieldTimeMs":600001}),
        json!({"id":"shell_1","maxOutputTokens":0}),
        json!({"id":"shell_1","unknown":true}),
    ] {
        assert!(!ProcessInputTool.is_pending_wait(&input, &running));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn real_running_process_can_keep_waiting_without_new_output() {
    use crate::{ProcessKillTool, ShellRunTool, ToolContext};

    let directory = tempfile::tempdir().unwrap();
    let ctx = ToolContext::new(directory.path().into());
    let started = ShellRunTool
        .execute(
            &ctx,
            json!({"command":"read answer","interactive":true,"yieldTimeMs":1}),
        )
        .await
        .unwrap();
    let id = started["session_id"].as_str().unwrap();
    let input = json!({"id":id,"yieldTimeMs":1});
    for _ in 0..8 {
        let output = ProcessOutputTool
            .execute(&ctx, input.clone())
            .await
            .unwrap();
        assert!(
            ProcessOutputTool.is_pending_wait(&input, &output),
            "{output}"
        );
        let output = ProcessInputTool.execute(&ctx, input.clone()).await.unwrap();
        assert!(
            ProcessInputTool.is_pending_wait(&input, &output),
            "{output}"
        );
    }
    let output = ProcessKillTool
        .execute(&ctx, json!({"id":id}))
        .await
        .unwrap();
    assert!(!ProcessOutputTool.is_pending_wait(&input, &output));
}

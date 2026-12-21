use super::*;

fn snapshot() -> HistoryPage {
    serde_json::from_value(json!({
        "messages":[], "nextCursor":null, "session":{"id":"s","status":"waiting_approval"},
        "approvals":[{"approval":{"id":"a","riskLevel":"high","reason":"shell_command"},"toolName":"shell","input":{"command":"echo test"}}],
        "questions":[{"id":"q","prompt":"choose","options":["one","two"],"multiSelect":true,
            "optionDescriptions":{"two":"second"}}],
        "queue":[{"id":"queued","content":"later","position":0}], "eventCursor":{"sequence":20}
    })).unwrap()
}

#[test]
fn snapshot_contract_restores_all_interactions_queue_and_status() {
    let page = snapshot();
    let mut model = SessionInteraction::default();
    model.restore(&page);
    assert_eq!(model.pending.len(), 2);
    assert_eq!(model.queue[0]["id"], "queued");
    assert_eq!(model.status, "waiting_approval");
    assert!(model.pending[0].details().contains("具体命令已隐藏"));
    assert!(model.pending[0].details().contains("需要你的确认"));
    assert!(model.pending[0].details().contains("运行系统命令"));
    assert!(model.pending[0]
        .details()
        .contains("需要在工作区运行系统命令"));
    assert!(model.pending[0].details().contains("风险等级：高"));
    let question = &model.pending[1];
    assert_eq!(
        question.answer(&[0, 1], "custom").unwrap(),
        "one\ntwo\ncustom"
    );
    assert!(question.details().contains("second"));
    assert!(question.details().contains("问题：choose"));
    assert!(question.details().contains("two：second"));
    assert_eq!(question.title(), "需要回答：choose");
}

#[test]
fn interaction_details_explain_common_approval_without_exposing_system_commands() {
    let pending = Pending::approval(json!({
        "approval":{"id":"a","riskLevel":"high","reason":"network_access"},
        "toolName":"web_fetch",
        "input":{"url":"https://www.microsoft.com/download/details.aspx?id=49093"},
        "futureField":{"kept":true}
    }))
    .unwrap();
    let details = pending.details();
    assert_eq!(pending.title(), "需要确认：访问并读取网页");
    assert!(details.contains("智能助手想要：访问并读取网页"));
    assert!(details.contains("网址：https://www.microsoft.com"));
    assert!(details.contains("请选择“允许本次操作”或“不允许”"));
    assert!(!details.contains("技术详情（供排查）"));
}

#[test]
fn document_statistics_approval_uses_plain_language() {
    let pending = Pending::approval(json!({
        "approval":{"id":"a","riskLevel":"medium","reason":"document_statistics"},
        "toolName":"shell_run",
        "input":{"command":"New-Object -ComObject Word.Application ..."}
    }))
    .unwrap();
    let details = pending.details();
    assert!(details.contains("打开 Word 文档并统计页数、字数、段落和表格数量"));
    assert!(!details.contains("具体命令已隐藏"));
    assert!(!details.contains("PowerShell"));
    assert!(!details.contains("New-Object"));
}

#[test]
fn resolve_contract_is_once_only_and_string_answers_preserve_choices() {
    let approval = Key {
        question: false,
        id: "a".into(),
    };
    assert_eq!(
        resolve_params(&approval, "approve").unwrap(),
        (
            "approval.resolve",
            json!({"approvalId":"a","decision":"approve"})
        )
    );
    assert!(resolve_params(&approval, "always_allow_tool").is_err());
    let question =
        Pending::question(json!({"id":"q","options":["a","b"],"multiSelect":false})).unwrap();
    assert!(question.answer(&[0, 1], "").is_err());
    assert!(question.answer(&[], " ").is_err());
    assert_eq!(
        resolve_params(&question.key, &question.answer(&[1], "").unwrap()).unwrap(),
        ("question.resolve", json!({"questionId":"q","answer":"b"}))
    );
}

#[test]
fn resolve_events_before_or_after_reply_and_generation_are_isolated() {
    for event_first in [false, true] {
        let mut model = SessionInteraction::default();
        model.reset(1);
        model.restore(&snapshot());
        let key = model.pending[0].key.clone();
        let token = model.begin(1, &key).unwrap();
        assert!(model.begin(1, &key).is_none());
        let event = json!({"type":"approval_resolved","approval":{"id":"a"}});
        if event_first {
            model.event(&event);
        }
        model.finish(&token, Ok(ResolutionOutcome::Applied));
        if !event_first {
            model.event(&event);
        }
        assert!(!model.pending.iter().any(|p| p.key == key));
        model.reset(2);
        model.restore(&snapshot());
        model.finish(&token, Err("old failure".into()));
        model.finish(&token, Ok(ResolutionOutcome::Unavailable));
        assert_eq!(model.pending.len(), 2);
        assert!(model.pending[0].error.is_none());
        assert!(model.begin(1, &key).is_none());
    }
}

#[test]
fn failed_resolution_retries_and_stale_reply_cannot_finish_new_attempt() {
    let mut model = SessionInteraction::default();
    model.restore(&snapshot());
    let key = model.pending[1].key.clone();
    let first = model.begin(0, &key).unwrap();
    model.finish(&first, Err("try again".into()));
    assert_eq!(model.pending[1].error.as_deref(), Some("try again"));
    let second = model.begin(0, &key).unwrap();
    model.finish(&first, Ok(ResolutionOutcome::Applied));
    assert!(model.pending[1].submitting);
    model.finish(&second, Ok(ResolutionOutcome::Applied));
    assert_eq!(model.pending.len(), 1);
}

#[test]
fn obsolete_resolution_removes_only_its_request_and_cannot_be_submitted_again() {
    for index in 0..2 {
        let mut model = SessionInteraction::default();
        model.restore(&snapshot());
        let key = model.pending[index].key.clone();
        let token = model.begin(0, &key).unwrap();
        assert!(model.begin(0, &key).is_none());
        model.finish(&token, Ok(ResolutionOutcome::Unavailable));
        assert_eq!(model.pending.len(), 1);
        assert_ne!(model.pending[0].key, key);
        assert!(model.begin(0, &key).is_none());
        assert!(model.feedback.contains("已失效或已处理"));
        assert_eq!(model.queue, snapshot().queue);
        model.finish(&token, Err("late failure".into()));
        assert!(model.pending[0].error.is_none());
    }
}

#[test]
fn resolution_failure_rolls_back_submitting_and_allows_a_different_decision() {
    for index in 0..2 {
        let mut model = SessionInteraction::default();
        model.restore(&snapshot());
        let key = model.pending[index].key.clone();
        let original = model.pending[index].data.clone();
        let token = model.begin(0, &key).unwrap();
        model.finish(&token, Err("temporary failure".into()));
        assert!(!model.pending[index].submitting);
        assert_eq!(model.pending[index].data, original);
        assert_eq!(
            model.pending[index].error.as_deref(),
            Some("temporary failure")
        );
        let retry = model.begin(0, &key).unwrap();
        assert!(model.pending[index].error.is_none());
        model.finish(&token, Ok(ResolutionOutcome::Unavailable));
        assert!(model.pending[index].submitting);
        model.finish(&retry, Ok(ResolutionOutcome::Applied));
        assert_eq!(model.pending.len(), 1);
    }
}

#[test]
fn queued_feedback_does_not_resurrect_drained_item_or_replace_failure() {
    let mut model = SessionInteraction::default();
    model.restore(&snapshot());
    model.begin_send();
    model.event(&json!({"type":"queue_changed","queue":[]}));
    model.event(&json!({"type":"turn_failed","error":"bad"}));
    model.sent(&SendOutcome::Queued(
        json!({"id":"queued","content":"later"}),
    ));
    assert!(model.queue.is_empty());
    assert!(model.summary().contains("bad"));
    model.event(&json!({"type":"session_status_changed","status":"running"}));
    model.event(&json!({"type":"session_status_changed","status":"waiting_approval"}));
    model.begin_send();
    model.sent(&SendOutcome::Queued(
        json!({"id":"new","content":"new content"}),
    ));
    assert_eq!(model.queue.len(), 1);
    assert!(model.summary().contains("等待授权"));
    assert!(model.summary().contains("消息已排队"));
    model.sent(&SendOutcome::Message(json!({"id":"started"})));
    assert!(model.summary().contains("等待授权"));
}

#[test]
fn send_outcome_contract_requires_exactly_one_entity() {
    assert!(matches!(
        serde_json::from_value::<SendOutcome>(json!({"message":{"id":"m"}})).unwrap(),
        SendOutcome::Message(_)
    ));
    assert!(matches!(
        serde_json::from_value::<SendOutcome>(json!({"queued":{"id":"q","position":1}})).unwrap(),
        SendOutcome::Queued(_)
    ));
    for invalid in [
        json!({}),
        json!({"message":{},"queued":{}}),
        json!({"queued":true}),
    ] {
        assert!(serde_json::from_value::<SendOutcome>(invalid).is_err());
    }
}

#[test]
fn full_details_are_not_truncated() {
    let reason = "长原因".repeat(40000);
    let pending =
        Pending::approval(json!({"approval":{"id":"a","reason":reason},"input":{"end":"END"}}))
            .unwrap();
    assert!(pending.details().contains(&reason));
    assert!(pending.details().contains("END"));
}

#[test]
fn terminal_events_clear_cancelled_pending_without_erasing_next_turn() {
    for terminal in ["turn_failed", "turn_completed"] {
        let mut model = SessionInteraction::default();
        model.restore(&snapshot());
        let token = model.begin(0, &model.pending[0].key.clone()).unwrap();
        model.event(&json!({"type":terminal,"error":"cancelled"}));
        assert!(model.pending.is_empty());
        assert!(model.attempts.is_empty());
        model.event(&json!({"type":"session_status_changed","status":"running"}));
        model.event(&json!({"type":"question_requested","question":{"id":"next"}}));
        model.finish(&token, Err("late cancelled resolution".into()));
        assert_eq!(model.pending.len(), 1);
        assert_eq!(model.pending[0].key.id, "next");
        assert!(model.pending[0].error.is_none());
        model.event(&json!({"type":"question_resolved","questionId":"q"}));
        assert_eq!(model.pending[0].key.id, "next");
    }
}

#[test]
fn new_turn_clears_old_terminal_feedback_but_late_sent_preserves_current_terminal() {
    for terminal in ["turn_failed", "turn_completed"] {
        let mut model = SessionInteraction::default();
        model.begin_send();
        model.event(&json!({"type":terminal,"error":"old turn"}));
        let feedback = model.feedback.clone();
        model.event(&json!({"type":"queue_changed","queue":[]}));
        model.sent(&SendOutcome::Queued(json!({"id":"late"})));
        assert_eq!(model.feedback, feedback);
        model.event(&json!({"type":"session_status_changed","status":"running"}));
        assert!(model.feedback.is_empty());
        model.event(&json!({"type":"session_status_changed","status":"waiting_approval"}));
        assert!(model.feedback.is_empty());
        model.event(&json!({"type":"turn_failed","error":"current failure"}));
        // Even a later non-failed status must not let Sent mask this failure.
        model.event(&json!({"type":"session_status_changed","status":"idle"}));
        model.sent(&SendOutcome::Queued(json!({"id":"later"})));
        assert!(model.feedback.contains("current failure"));
    }
}

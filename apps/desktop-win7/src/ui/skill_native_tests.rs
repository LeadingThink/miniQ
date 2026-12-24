use super::*;
use crate::connection::LocalDaemonEndpoint;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_tungstenite::tungstenite::Message;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, IsWindowEnabled};

fn content(name: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: 复用文档工作流\n---\n\n{}最后一行🦀",
        "完整步骤。\n".repeat(5000)
    )
}
struct Fixture {
    window: SkillWindow,
    server: JoinHandle<()>,
    _data: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}
fn fixture(deny_save: bool) -> Fixture {
    fixture_with_skill_name(deny_save, "existing-skill", 0)
}
fn fixture_with_extra_skills(deny_save: bool, extra_skills: usize) -> Fixture {
    fixture_with_skill_name(deny_save, "existing-skill", extra_skills)
}
fn fixture_with_skill_name(deny_save: bool, first_name: &str, extra_skills: usize) -> Fixture {
    let data = tempfile::tempdir().unwrap();
    let store = Arc::new(miniq_skills::SkillStore::new(data.path(), vec![]));
    store.save(&content(first_name)).unwrap();
    for index in 0..extra_skills {
        store
            .save(&content(&format!("extra-skill-{index:02}")))
            .unwrap();
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (client, server) = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = LocalDaemonEndpoint { port: listener.local_addr().unwrap().port(), token: "test".into() };
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                let p = &request["params"];
                let mut response = json!({"jsonrpc":"2.0","id":request["id"]});
                let result = match request["method"].as_str().unwrap() {
                    "skill.list" => json!({"skills":store.discover(None)}),
                    "skill.read" => serde_json::to_value(store.read(None, p["name"].as_str().unwrap()).unwrap()).unwrap(),
                    "skill.distill" => json!({"id":"job","sessionId":p["sessionId"],"state":"running"}),
                    "skill.job.get" => json!({"id":"job","sessionId":p["sessionId"],"state":"completed","result":{"skipped":false,"content":content("summarized-skill")}}),
                    "skill.save" if deny_save => {
                        response["error"] = json!({"code":-32603,"message":"save denied"});
                        Value::Null
                    }
                    "skill.save" => {
                        let meta = store.save(p["content"].as_str().unwrap()).unwrap();
                        json!({"name":meta.name,"path":store.user_root().join(&meta.name).join("SKILL.md"),"scope":"user"})
                    }
                    "skill.import" => {
                        let imported = store
                            .import_directory(std::path::Path::new(p["path"].as_str().unwrap()))
                            .unwrap();
                        json!({"imported":imported,"skills":store.discover(None)})
                    }
                    "skill.setEnabled" => {
                        store
                            .set_enabled(
                                p["name"].as_str().unwrap(),
                                p["enabled"].as_bool().unwrap(),
                            )
                            .unwrap();
                        p.clone()
                    }
                    method => panic!("unexpected {method}"),
                };
                if response.get("error").is_none() { response["result"] = result; }
                socket.send(Message::Text(response.to_string().into())).await.unwrap();
            }
        });
        (RpcClient::connect(&endpoint).await.unwrap(), server)
    });
    let window = SkillWindow::new(null_mut(), client, runtime.handle().clone()).unwrap();
    let mut fixture = Fixture {
        window,
        server,
        _data: data,
        _runtime: runtime,
    };
    wait(&mut fixture.window);
    fixture
}
fn wait(window: &mut SkillWindow) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while window.state.pending.is_some() {
        assert!(Instant::now() < deadline, "skill RPC did not finish");
        window.sync(Some("original-session".into()), true);
        std::thread::yield_now();
    }
}
fn click(window: &SkillWindow, id: usize) {
    unsafe {
        SendMessageW(window.state.control(id), BM_CLICK, 0, 0);
    }
}
fn select_first(window: &SkillWindow) {
    unsafe {
        SendMessageW(window.state.control(LIST), LB_SETCURSEL, 0, 0);
        SendMessageW(
            window.hwnd,
            WM_COMMAND,
            LIST | ((LBN_SELCHANGE as usize) << 16),
            0,
        );
    }
}
#[test]
fn skill_native_failed_save_keeps_full_draft_and_use_captures_current_session() {
    let mut f = fixture(true);
    select_first(&f.window);
    wait(&mut f.window);
    let text = read(f.window.state.control(EDIT));
    assert!(text.ends_with("最后一行🦀"));
    click(&f.window, ENABLE);
    wait(&mut f.window);
    unsafe {
        crate::ui::text_edit::assert_select_all(f.window.state.control(EDIT));
        SetWindowTextW(
            f.window.state.control(EDIT),
            wide(&format!("{text}\r\n新增内容")).as_ptr(),
        );
    }
    let draft = read(f.window.state.control(EDIT));
    click(&f.window, SAVE);
    wait(&mut f.window);
    assert_eq!(read(f.window.state.control(EDIT)), draft);
    assert!(read(f.window.state.control(STATUS)).contains("save denied"));
    f.window.sync(Some("another-session".into()), true);
    click(&f.window, USE);
    let action = f.window.actions.try_recv().unwrap();
    assert_eq!(action.session, "another-session");
    assert_eq!(action.prompt, "使用技能「existing-skill」：");
    f.window.sync(None, false);
    click(&f.window, SAVE);
    assert!(f.window.state.pending.is_none());
    assert_eq!(read(f.window.state.control(EDIT)), draft);
    assert_eq!(
        unsafe {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                f.window.state.control(USE),
            )
        },
        0
    );
}
#[test]
fn skill_native_distilled_draft_requires_save_then_is_selectable_and_invocable() {
    let mut f = fixture(false);
    f.window.sync(Some("original-session".into()), true);
    click(&f.window, DISTILL);
    wait(&mut f.window);
    assert!(f.window.state.selected.is_none());
    assert_eq!(
        f.window.state.skills.len(),
        1,
        "summarizing must not install"
    );
    let draft = read(f.window.state.control(EDIT));
    assert_eq!(draft.replace("\r\n", "\n"), content("summarized-skill"));
    click(&f.window, USE);
    assert!(f.window.actions.try_recv().is_err());
    click(&f.window, SAVE);
    wait(&mut f.window);
    assert_eq!(f.window.state.selected.as_deref(), Some("summarized-skill"));
    assert!(read(f.window.state.control(INFO)).contains("SKILL.md"));
    click(&f.window, USE);
    assert!(f.window.actions.try_recv().is_err());
    click(&f.window, ENABLE);
    wait(&mut f.window);
    click(&f.window, USE);
    assert_eq!(
        f.window.actions.try_recv().unwrap().prompt,
        "使用技能「summarized-skill」："
    );
    assert_eq!(read(f.window.state.control(EDIT)), draft);
}

#[test]
fn skill_native_import_is_immediately_visible_selected_and_invocable() {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("SKILL.md"),
        format!("```markdown\n{}\n```", content("imported-skill")),
    )
    .unwrap();
    let mut f = fixture(false);
    f.window.sync(Some("original-session".into()), true);

    f.window.state.start(Operation::Import(
        source.path().to_string_lossy().into_owned(),
    ));
    wait(&mut f.window);

    assert_eq!(f.window.state.selected.as_deref(), Some("imported-skill"));
    assert!(f
        .window
        .state
        .skills
        .iter()
        .any(|skill| skill.meta.name == "imported-skill"));
    assert!(f
        .window
        .state
        .skills
        .iter()
        .find(|skill| skill.meta.name == "imported-skill")
        .is_some_and(|skill| !skill.enabled));
    assert_eq!(
        unsafe { SendMessageW(f.window.state.control(LIST), LB_GETCURSEL, 0, 0) },
        1
    );
    assert!(read(f.window.state.control(STATUS)).contains("已导入并在列表中选中"));
    click(&f.window, USE);
    assert!(f.window.actions.try_recv().is_err());
    click(&f.window, ENABLE);
    wait(&mut f.window);
    click(&f.window, USE);
    assert_eq!(
        f.window.actions.try_recv().unwrap().prompt,
        "使用技能「imported-skill」："
    );
}

#[test]
fn skill_native_splitter_resizes_panes_and_enable_disable_are_separate() {
    let mut f = fixture(false);
    f.window.sync(Some("original-session".into()), true);
    select_first(&f.window);
    wait(&mut f.window);

    let mut list_before = unsafe { std::mem::zeroed() };
    let mut edit_before = unsafe { std::mem::zeroed() };
    unsafe {
        GetWindowRect(f.window.state.control(LIST), &mut list_before);
        GetWindowRect(f.window.state.control(EDIT), &mut edit_before);
    }
    let splitter = f.window.state.control(SPLITTER);
    let mut cursor_before = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut cursor_before);
        SendMessageW(splitter, WM_LBUTTONDOWN, 0, 0);
        assert_eq!(GetCapture(), splitter);
        SetCursorPos(cursor_before.x + 100, cursor_before.y);
        SendMessageW(splitter, WM_MOUSEMOVE, 0, 0);
        SendMessageW(splitter, WM_LBUTTONUP, 0, 0);
        assert!(GetCapture().is_null());
        SetCursorPos(cursor_before.x, cursor_before.y);
    }
    let mut list_after = unsafe { std::mem::zeroed() };
    let mut edit_after = unsafe { std::mem::zeroed() };
    unsafe {
        GetWindowRect(f.window.state.control(LIST), &mut list_after);
        GetWindowRect(f.window.state.control(EDIT), &mut edit_after);
    }
    assert_eq!(
        list_after.right - list_after.left,
        list_before.right - list_before.left + 100
    );
    assert_eq!(edit_after.left, edit_before.left + 100);
    assert_ne!(
        unsafe { IsWindowEnabled(f.window.state.control(ENABLE)) },
        0
    );
    assert_eq!(
        unsafe { IsWindowEnabled(f.window.state.control(DISABLE)) },
        0
    );

    click(&f.window, ENABLE);
    wait(&mut f.window);
    assert_eq!(
        unsafe { IsWindowEnabled(f.window.state.control(ENABLE)) },
        0
    );
    assert_ne!(
        unsafe { IsWindowEnabled(f.window.state.control(DISABLE)) },
        0
    );
    assert!(f
        .window
        .state
        .skills
        .iter()
        .any(|skill| { skill.meta.name == "existing-skill" && skill.enabled }));

    click(&f.window, DISABLE);
    wait(&mut f.window);
    assert!(f
        .window
        .state
        .skills
        .iter()
        .any(|skill| { skill.meta.name == "existing-skill" && !skill.enabled }));
}

#[test]
fn skill_native_selection_keeps_the_scrolled_list_viewport() {
    let mut f = fixture_with_extra_skills(false, 30);
    let list = f.window.state.control(LIST);
    let selected_index = 15;
    let selected_name = f.window.state.skills[selected_index].meta.name.clone();
    unsafe {
        SendMessageW(list, LB_SETTOPINDEX, 12, 0);
        SendMessageW(list, LB_SETCURSEL, selected_index, 0);
    }
    let top_index = unsafe { SendMessageW(list, LB_GETTOPINDEX, 0, 0) };
    assert!(top_index > 0);
    unsafe {
        SendMessageW(
            f.window.hwnd,
            WM_COMMAND,
            LIST | ((LBN_SELCHANGE as usize) << 16),
            0,
        );
    }
    wait(&mut f.window);

    assert_eq!(
        f.window.state.selected.as_deref(),
        Some(selected_name.as_str())
    );
    assert_eq!(
        unsafe { SendMessageW(list, LB_GETCURSEL, 0, 0) },
        selected_index as isize
    );
    assert_eq!(
        unsafe { SendMessageW(list, LB_GETTOPINDEX, 0, 0) },
        top_index
    );
}

#[test]
fn skill_native_search_filters_the_list_and_preserves_selection_mapping() {
    let mut f = fixture_with_extra_skills(false, 2);
    let search = f.window.state.control(SEARCH);
    unsafe {
        SetWindowTextW(search, wide("extra-skill-01").as_ptr());
        SendMessageW(
            f.window.hwnd,
            WM_COMMAND,
            SEARCH | ((EN_CHANGE as usize) << 16),
            0,
        );
    }
    let list = f.window.state.control(LIST);
    assert_eq!(unsafe { SendMessageW(list, LB_GETCOUNT, 0, 0) }, 1);
    assert_eq!(f.window.state.visible_indices.len(), 1);
    assert_eq!(
        f.window.state.skills[f.window.state.visible_indices[0]]
            .meta
            .name,
        "extra-skill-01"
    );

    unsafe {
        SendMessageW(list, LB_SETCURSEL, 0, 0);
        SendMessageW(
            f.window.hwnd,
            WM_COMMAND,
            LIST | ((LBN_SELCHANGE as usize) << 16),
            0,
        );
    }
    wait(&mut f.window);
    assert_eq!(f.window.state.selected.as_deref(), Some("extra-skill-01"));
}

#[test]
fn skill_native_chinese_stable_name_can_be_loaded_and_invoked() {
    let mut f = fixture_with_skill_name(false, "中文文档整理", 0);
    select_first(&f.window);
    wait(&mut f.window);

    assert_eq!(f.window.state.selected.as_deref(), Some("中文文档整理"));
    assert!(read(f.window.state.control(EDIT)).contains("name: 中文文档整理"));
    click(&f.window, USE);
    assert!(f.window.actions.try_recv().is_err());
    click(&f.window, ENABLE);
    wait(&mut f.window);
    click(&f.window, USE);
    assert_eq!(
        f.window.actions.try_recv().unwrap().prompt,
        "使用技能「中文文档整理」："
    );
}

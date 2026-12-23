use super::*;
use miniq_protocol::share::{SHARE_API, SHARE_VIEW};

const ID: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn only_official_view_links_resolve_to_the_public_relay_on_the_approved_origin() {
    let url = validate_url(&format!("{SHARE_VIEW}{ID}")).unwrap();
    let share = ShareRequest::parse(&url, 1).unwrap().unwrap();
    assert_eq!(share.url(), format!("{SHARE_API}/{ID}?page=1"));
    assert_eq!(validate_url(&share.url()).unwrap().origin(), url.origin());
    for other in [
        "https://oneapi.zaiwenai.com.evil.example/miniq/",
        "https://oneapi.zaiwenai.com:444/miniq/",
        "http://oneapi.zaiwenai.com/miniq/",
        "https://oneapi.zaiwenai.com/other/",
    ] {
        let url = validate_url(&format!("{other}?share={ID}")).unwrap();
        assert!(ShareRequest::parse(&url, 0).unwrap().is_none());
    }
    for bad in ["../secret", "", "abc", &format!("{ID}&share={ID}")] {
        let url = validate_url(&format!("{SHARE_VIEW}{bad}")).unwrap();
        assert!(ShareRequest::parse(&url, 0).is_err());
    }
}

#[test]
fn reads_complete_share_messages_and_rejects_wrong_or_broken_pages() {
    let url = validate_url(&format!("{SHARE_VIEW}{ID}")).unwrap();
    let share = ShareRequest::parse(&url, 0).unwrap().unwrap();
    let mut page = json!({
        "id":ID,"published":true,"title":"构建","messageCount":51,"nextPage":1,
        "messages":[{"role":"assistant","content":"第一行\n第二行","createdAt":"2026-12-01","private":"hidden"}]
    });
    let decoded = share.decode(page.to_string().as_bytes()).unwrap();
    assert_eq!(decoded["nextPage"], 1);
    assert!(decoded["content"]
        .as_str()
        .unwrap()
        .contains("第一行\n第二行"));
    assert!(!decoded.to_string().contains("hidden"));
    for (field, invalid) in [
        ("id", json!("different")),
        ("published", json!(false)),
        ("nextPage", json!(0)),
        ("nextPage", Value::Null),
        ("messages", json!([{"role":"system","content":"hidden"}])),
    ] {
        let mut bad = page.clone();
        bad[field] = invalid;
        assert!(share.decode(bad.to_string().as_bytes()).is_err());
    }
    page.as_object_mut().unwrap().remove("nextPage");
    assert!(share.decode(page.to_string().as_bytes()).is_err());
    page["nextPage"] = Value::Null;
    page["messageCount"] = json!(1);
    assert!(share.decode(page.to_string().as_bytes()).unwrap()["nextPage"].is_null());
    assert!(share.decode(b"<html>app shell</html>").is_err());
}

#[tokio::test]
async fn share_fetch_preserves_the_url_and_never_treats_an_error_or_partial_page_as_text() {
    let url = format!("{SHARE_VIEW}{ID}");
    let adapted = crate::adapt_native_tool_call(&miniq_models::ToolCallRequest {
        id: "page".into(),
        name: "WebFetch".into(),
        arguments: json!({"url":url,"share_page":1}),
    })
    .unwrap()
    .unwrap();
    let mut input: WebFetchInput = parse_input(adapted.call.arguments).unwrap();
    let share =
        || ShareRequest::parse(&validate_url(&input.url).unwrap(), input.share_page).unwrap();
    let page = json!({
        "id":ID,"published":true,"title":"报告","messageCount":51,"nextPage":null,
        "messages":[{"role":"user","content":"第二页正文","createdAt":"2026-12-01"}]
    });
    let response = |status| {
        axum::http::Response::builder()
            .status(status)
            .header("Content-Type", "application/json")
            .body(page.to_string())
            .unwrap()
            .into()
    };
    let result = fetch_content(response(200), &input, share()).await.unwrap();
    assert_eq!(result["url"], url);
    assert_eq!(result["page"], 1);
    assert!(result["content"].as_str().unwrap().contains("第二页正文"));
    assert_eq!(result["truncated"], false);
    let expired = fetch_content(response(404), &input, share())
        .await
        .unwrap_err();
    assert!(expired.to_string().contains("已撤销"));
    input.max_bytes = Some(20);
    let partial = fetch_content(response(200), &input, share())
        .await
        .unwrap_err();
    assert!(partial.to_string().contains("maxBytes"));
}

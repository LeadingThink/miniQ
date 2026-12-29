use super::*;
use axum::body::to_bytes;
use axum::http::Request;
use tower::ServiceExt;

fn grant(root: &Path) -> Grant {
    Grant {
        id: "test-capability".into(),
        scope: Scope::Html {
            root: dunce::canonicalize(root).unwrap(),
            network: false,
        },
        origin: "http://127.0.0.1:19999".into(),
        cancelled: CancellationToken::new(),
    }
}

fn request(path: &str) -> axum::http::request::Builder {
    Request::builder()
        .uri(path)
        .header(header::HOST, "127.0.0.1:19999")
}

fn client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[tokio::test]
async fn opens_external_html_without_workspace_and_keeps_resource_isolation() {
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("外部报告.html");
    std::fs::write(&file, "<h1>complete external report</h1>").unwrap();
    std::fs::write(outside.path().join(".env"), "secret").unwrap();
    let previews = Previews::default();
    let handle = previews
        .open_html(file.to_str().unwrap(), "", false)
        .await
        .unwrap();
    let client = client();
    let response = client.get(&handle.url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap()
        .starts_with("sandbox allow-scripts;"));
    assert_eq!(
        response.text().await.unwrap(),
        "<h1>complete external report</h1>"
    );
    let secret = tauri::Url::parse(&handle.url)
        .unwrap()
        .join(".env")
        .unwrap();
    assert_eq!(
        client.get(secret).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    previews.close(&handle.id).unwrap();
    assert!(previews.listeners.lock().unwrap().is_empty());
}

#[tokio::test]
async fn serves_complete_relative_resources_with_an_opaque_sandbox_and_ranges() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("assets")).unwrap();
    std::fs::write(root.path().join("assets/data.json"), "{\"value\":12345}").unwrap();
    let app = router(grant(root.path()));
    let response = app
        .clone()
        .oneshot(
            request("/test-capability/assets/data.json?v=2")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "null"
    );
    let csp = response.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(csp.starts_with("sandbox allow-scripts;"));
    assert!(!csp.contains("allow-same-origin"));
    assert!(!csp.contains(" https:"));
    assert_eq!(
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .as_ref(),
        b"{\"value\":12345}"
    );
    let response = app
        .clone()
        .oneshot(
            request("/test-capability/assets/data.json")
                .header(header::RANGE, "bytes=9-11")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 9-11/15");
    assert_eq!(
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .as_ref(),
        b"123"
    );
    let response = app
        .clone()
        .oneshot(
            request("/test-capability/assets/data.json")
                .method(Method::HEAD)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "15");
    assert!(to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .is_empty());
    let response = app
        .oneshot(
            request("/test-capability/assets/data.json")
                .header(header::RANGE, "bytes=100-200")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */15");
}

#[tokio::test]
async fn rejects_mutation_missing_capabilities_traversal_secrets_and_revoked_grants() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("index.html"), "<h1>preview</h1>").unwrap();
    std::fs::write(root.path().join(".env"), "secret").unwrap();
    let grant = grant(root.path());
    let app = router(grant.clone());
    for path in [
        "/wrong/index.html",
        "/test-capability/../index.html",
        "/test-capability/%2e%2e/index.html",
        "/test-capability/.env",
        "/test-capability/",
    ] {
        let response = app
            .clone()
            .oneshot(request(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(response.status().is_client_error(), "{path}");
    }
    let response = app
        .clone()
        .oneshot(
            request("/test-capability/index.html")
                .method(Method::POST)
                .body(Body::from("overwrite"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/test-capability/index.html")
                .header(header::HOST, "attacker.example:19999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    grant.cancelled.cancel();
    let response = app
        .oneshot(
            request("/test-capability/index.html")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        std::fs::read_to_string(root.path().join("index.html")).unwrap(),
        "<h1>preview</h1>"
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_outside_the_document_directory() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.json"), "secret").unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret.json"),
        root.path().join("data.json"),
    )
    .unwrap();
    assert_eq!(
        html_resource_path(&dunce::canonicalize(root.path()).unwrap(), "data.json").unwrap_err(),
        StatusCode::FORBIDDEN
    );
}

#[test]
fn network_access_is_explicit_and_never_adds_app_permissions() {
    let root = tempfile::tempdir().unwrap();
    let mut grant = grant(root.path());
    assert!(!policy(&grant).contains(" https:"));
    grant.scope = Scope::Html {
        root: root.path().into(),
        network: true,
    };
    assert!(policy(&grant).contains(" https: http:"));
    assert!(!policy(&grant).contains("ipc:"));
    assert!(!policy(&grant).contains("allow-same-origin"));
}

#[tokio::test]
async fn large_media_is_streamed_and_revocation_stops_inflight_bodies() {
    let root = tempfile::tempdir().unwrap();
    let file = std::fs::File::create(root.path().join("large.mp4")).unwrap();
    file.set_len(128 * 1024 * 1024).unwrap();
    let grant = grant(root.path());
    let response = router(grant.clone())
        .oneshot(
            request("/test-capability/large.mp4")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "134217728");
    let mut stream = response.into_body().into_data_stream();
    let first = stream.next().await.unwrap().unwrap();
    assert!(first.len() <= 65536);
    grant.cancelled.cancel();
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn video_streams_independent_ranges_beyond_the_inline_limit_and_closes() {
    use std::io::{Seek, SeekFrom, Write};
    let root = tempfile::tempdir().unwrap();
    let name = "片段 #100%.MKV";
    let path = root.path().join(name);
    let size = miniq_local::files::MAX_PREVIEW_BYTES + 4;
    let mut file = File::create(&path).unwrap();
    file.write_all(b"head").unwrap();
    file.seek(SeekFrom::Start(size - 4)).unwrap();
    file.write_all(b"tail").unwrap();
    drop(file);

    let previews = Previews::default();
    let video = previews
        .open_video(name, root.path().to_str().unwrap())
        .await
        .unwrap();
    let PreviewHandle { id, url } = &video.handle;
    assert_eq!(
        serde_json::to_value(&video).unwrap(),
        serde_json::json!({
            "id": id, "url": url, "path": dunce::canonicalize(&path).unwrap(),
            "mimeType": "video/x-matroska", "size": size,
        })
    );
    assert!(url.starts_with("http://127.0.0.1:"));
    let client = client();
    let head = client.head(url).send().await.unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(head.headers()[header::CONTENT_TYPE], "video/x-matroska");
    assert_eq!(head.headers()[header::CONTENT_LENGTH], size.to_string());
    assert_eq!(head.headers()[header::ACCEPT_RANGES], "bytes");
    let (first, last) = tokio::join!(
        client.get(url).header(header::RANGE, "bytes=0-3").send(),
        client.get(url).header(header::RANGE, "bytes=-4").send(),
    );
    let last = last.unwrap();
    assert_eq!(last.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        last.headers()[header::CONTENT_RANGE],
        format!("bytes {}-{}/{size}", size - 4, size - 1)
    );
    assert_eq!(last.bytes().await.unwrap().as_ref(), b"tail");
    assert_eq!(first.unwrap().bytes().await.unwrap().as_ref(), b"head");
    previews.close(id).unwrap();
    previews.close(id).unwrap();
    if let Ok(response) = client.head(url).send().await {
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn close_is_per_id_and_reload_releases_only_that_pages_listeners() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().to_str().unwrap();
    std::fs::write(root.path().join("clip.mp4"), "video").unwrap();
    std::fs::write(root.path().join("index.html"), "html").unwrap();
    let html = Previews::default();
    let document = html.open_html("index.html", base, false).await.unwrap();
    let pages = VideoPages::default();
    let main = pages.page("main").unwrap();
    let other = pages.page("other").unwrap();
    let first = main.open_video("clip.mp4", base).await.unwrap().handle;
    let second = main.open_video("clip.mp4", base).await.unwrap().handle;
    let independent = other.open_video("clip.mp4", base).await.unwrap().handle;
    let client = client();
    main.close(&first.id).unwrap();
    main.close(&document.id).unwrap();
    other.close(&second.id).unwrap();
    assert_eq!(
        client.head(&second.url).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_listener_closed(&first.url).await;

    pages.unload("main");
    assert_listener_closed(&second.url).await;
    assert!(main.open_video("clip.mp4", base).await.is_err());
    let next = pages
        .page("main")
        .unwrap()
        .open_video("clip.mp4", base)
        .await
        .unwrap();
    for url in [&independent.url, &document.url, &next.handle.url] {
        assert_eq!(
            client.head(url).send().await.unwrap().status(),
            StatusCode::OK
        );
    }
}

async fn assert_listener_closed(url: &str) {
    let port = tauri::Url::parse(url).unwrap().port().unwrap();
    // OSes report a closed loopback listener as either refused or reset.
    // Keep the shutdown deadline separate from the OS reporting the refusal.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)),
        )
        .await
        .expect("loopback connection probe timed out");
        match result {
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::ConnectionReset
                ) => return,
            Err(error) => panic!("could not verify listener shutdown: {error}"),
            Ok(_) => assert!(
                tokio::time::Instant::now() < deadline,
                "revoked preview still accepts connections"
            ),
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn video_only_grants_one_name_and_does_not_expand_html_extensions() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().to_str().unwrap();
    let previews = Previews::default();
    for name in [
        "clip.m4v",
        "other.mp4",
        "index.html",
        "sound.wav",
        ".env.mp4",
    ] {
        std::fs::write(root.path().join(name), name).unwrap();
    }
    for name in ["index.html", "sound.wav", ".env.mp4", "."] {
        assert!(previews.open_video(name, base).await.is_err(), "{name}");
    }
    let video = previews.open_video("clip.m4v", base).await.unwrap();
    let url = tauri::Url::parse(&video.handle.url).unwrap();
    let client = client();
    for name in ["other.mp4", "index.html", "sub%2Fclip.m4v", "..%2Fclip.m4v"] {
        let response = client.get(url.join(name).unwrap()).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{name}");
    }
    let html = previews.open_html("index.html", base, false).await.unwrap();
    let url = tauri::Url::parse(&html.url).unwrap();
    let response = client
        .get(url.join("clip.m4v").unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[cfg(unix)]
#[tokio::test]
async fn video_checks_canonical_format_and_never_follows_replacements() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let base = root.path().to_str().unwrap();
    let clip = root.path().join("clip.mp4");
    let secret = root.path().join("secret.txt");
    std::fs::write(&clip, "original").unwrap();
    std::fs::write(&secret, "secret").unwrap();
    symlink(&secret, root.path().join("fake.mp4")).unwrap();
    symlink(&clip, root.path().join("alias.mp4")).unwrap();
    let previews = Previews::default();
    assert!(previews.open_video("fake.mp4", base).await.is_err());
    let video = previews.open_video("alias.mp4", base).await.unwrap();
    assert_eq!(Path::new(&video.path), dunce::canonicalize(&clip).unwrap());
    let url = tauri::Url::parse(&video.handle.url).unwrap();
    let client = client();
    let alias = client
        .get(url.join("alias.mp4").unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(alias.status(), StatusCode::FORBIDDEN);
    std::fs::remove_file(&clip).unwrap();
    symlink(&secret, &clip).unwrap();
    let response = client.get(url.clone()).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    std::fs::remove_file(&clip).unwrap();
    std::fs::hard_link(&secret, &clip).unwrap();
    let response = client.get(url).send().await.unwrap();
    assert_eq!(response.text().await.unwrap(), "original");
}

#[tokio::test]
async fn empty_videos_and_invalid_ranges_never_produce_empty_partial_content() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("empty.webm");
    File::create(&path).unwrap();
    let previews = Previews::default();
    let video = previews
        .open_video(path.to_str().unwrap(), "")
        .await
        .unwrap();
    let url = &video.handle.url;
    let client = client();
    let response = client.get(url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "0");
    for range in ["bytes=-1", "bytes=0-", "bytes=0-0"] {
        let response = client
            .get(url)
            .header(header::RANGE, range)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */0");
    }
    std::fs::write(&path, "abc").unwrap();
    for range in ["bytes=-0", "bytes=1-0", "bytes=0-0,9-", "bad"] {
        let response = client
            .get(url)
            .header(header::RANGE, range)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */3");
    }
}

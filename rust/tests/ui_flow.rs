// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use aliastry::pages::identity_app;
use aliastry::{Clock, IdentityBroker};
use axum::body::{to_bytes, Body};
use axum::http::Request;
use serde_json::json;
use tower::ServiceExt;

async fn boot() -> (
    axum::Router,
    aliastry::broker::IdentityBroker,
    std::path::PathBuf,
    String,
) {
    let dir = std::env::temp_dir().join(format!("ibui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let broker = IdentityBroker::open(
        dir.join("ib.sqlite3"),
        Some(b"parity-key-parity-key-parity-key!".to_vec()),
        Clock::fixed("2026-01-15T12:00:00+00:00"),
    )
    .await
    .unwrap();
    let token = broker.create_token("read-clerk", "read").await.unwrap();
    broker
        .add_person(
            &json!({"first_name":"<script>alert(1)</script>","last_name":"Quill","birth_year":"1970"}),
            "seed",
            None,
            None,
        )
        .await
        .unwrap();
    broker
        .add_person(
            &json!({"first_name":"Other","last_name":"Quill","birth_year":"1970"}),
            "seed",
            None,
            None,
        )
        .await
        .unwrap();
    let app = identity_app(broker.clone()).router();
    (app, broker, dir, token)
}

async fn req(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    form: Option<&str>,
) -> (u16, String, Option<String>) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let req = if let Some(form) = form {
        builder
            .header("content-type", "application/x-www-form-urlencoded")
            .header("content-length", form.len())
            .body(Body::from(form.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let set_cookie = res
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = to_bytes(res.into_body(), 2_000_000).await.unwrap();
    (
        status,
        String::from_utf8_lossy(&bytes).into_owned(),
        set_cookie,
    )
}

#[tokio::test]
async fn login_escapes_and_read_only() {
    let (app, _broker, dir, token) = boot().await;
    let (status, _, cookie) = req(
        &app,
        "POST",
        "/login",
        None,
        Some(&format!("token={token}")),
    )
    .await;
    assert_eq!(status, 303, "login");
    let cookie = cookie.unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let (status, html, _) = req(&app, "GET", "/queue/1", Some(&cookie), None).await;
    assert_eq!(status, 200, "{html}");
    assert!(!html.contains("<script>alert(1)</script>"), "{html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(html.contains("read-only"));
    assert!(!html.contains("/decision"));
    let _ = std::fs::remove_dir_all(dir);
}

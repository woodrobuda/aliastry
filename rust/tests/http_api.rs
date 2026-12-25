// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::path::PathBuf;

use aliastry::httpapi::router;
use aliastry::{Clock, IdentityBroker};
use axum::body::{to_bytes, Body};
use axum::http::Request;
use serde_json::{json, Value};
use tower::ServiceExt;

fn key() -> Vec<u8> {
    b"parity-key-parity-key-parity-key!".to_vec()
}

async fn app() -> (axum::Router, IdentityBroker, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ibhttp-{}-{}", std::process::id(), line!()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ib.sqlite3");
    let broker = IdentityBroker::open(
        &path,
        Some(key()),
        Clock::fixed("2026-01-15T12:00:00+00:00"),
    )
    .await
    .unwrap();
    let app = router(broker.clone(), false);
    (app, broker, dir)
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (u16, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let req = if let Some(body) = body {
        let raw = body.to_string();
        builder
            .header("content-type", "application/json")
            .header("content-length", raw.len())
            .body(Body::from(raw))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 2_000_000).await.unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into()))
    };
    (status, value)
}

#[tokio::test]
async fn auth_roles_and_ssn_not_echoed() {
    let (app, broker, dir) = app().await;
    let read = broker.create_token("read-user", "read").await.unwrap();
    let write = broker.create_token("write-user", "write").await.unwrap();
    let admin = broker.create_token("admin-user", "admin").await.unwrap();
    assert_eq!(call(&app, "GET", "/health", None, None).await.0, 200);
    assert_eq!(
        call(
            &app,
            "POST",
            "/search",
            None,
            Some(json!({"demographics":{"last_name":"X"}}))
        )
        .await
        .0,
        401
    );
    assert_eq!(
        call(
            &app,
            "POST",
            "/people",
            Some(&read),
            Some(json!({"first_name":"A","last_name":"B"}))
        )
        .await
        .0,
        403
    );
    let (status, person) = call(
        &app,
        "POST",
        "/people",
        Some(&write),
        Some(json!({"demographics":{"first_name":"A","last_name":"B"}})),
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(
        call(
            &app,
            "POST",
            "/merge",
            Some(&write),
            Some(json!({"source_cpid":1,"target_cpid":1}))
        )
        .await
        .0,
        403
    );
    assert_eq!(call(&app, "GET", "/audit", Some(&write), None).await.0, 403);
    assert_eq!(call(&app, "GET", "/audit", Some(&admin), None).await.0, 200);
    let ssn = "219-09-9999";
    let (status, created) = call(
        &app,
        "POST",
        "/people",
        Some(&write),
        Some(json!({"demographics":{"first_name":"Avery","last_name":"Example","ssn":ssn},"system_id":"reg","record_id":"R-9"})),
    )
    .await;
    assert_eq!(status, 201);
    let rendered = created.to_string();
    assert!(!rendered.contains(ssn) && created["ssn_present"].as_bool().unwrap());
    assert_eq!(created["ssn_masked"], "***-**-9999");
    let actors: Vec<_> = broker
        .audit_events(Some("person"), Some(&person["cpid"].to_string()), 20)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e["actor"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(actors, vec!["write-user"]);
    let _ = std::fs::remove_dir_all(dir);
}

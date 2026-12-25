// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;
use std::time::Duration;

use aliastry::ai::{self, BackendConfig, Principal, Tool};
use aliastry::{Clock, IdentityBroker};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn env_off() -> HashMap<String, String> {
    HashMap::new()
}

#[test]
fn kill_switch_is_off_by_default_and_disable_wins() {
    assert!(!ai::ai_enabled(&env_off()));
    let mut on = HashMap::new();
    on.insert("REPO_AI_ENABLED".into(), "1".into());
    assert!(ai::ai_enabled(&on));
    on.insert("REPO_AI_DISABLED".into(), "1".into());
    on.insert(
        "REPO_AI_BASE_URL".into(),
        "https://api.example.org/v1".into(),
    );
    on.insert("REPO_AI_MODEL".into(), "configured".into());
    on.insert("REPO_AI_API_KEY".into(), "sk-configured-not-real".into());
    assert!(!ai::ai_enabled(&on));
    assert!(ai::endpoint_allowed("http://api.example.org/v1", true).is_err());
    assert!(ai::endpoint_allowed("https://api.example.org/v1", false).is_err());
    assert!(ai::endpoint_allowed("http://127.0.0.1:9/v1", false).is_ok());
}

#[test]
fn write_tools_cannot_be_registered() {
    for name in [
        "merge_records",
        "unmerge_pair",
        "create_person",
        "send_note",
        "execute_sql",
    ] {
        let err = Tool::new(
            name,
            "no",
            "viewer",
            json!({"type":"object","properties":{}}),
            |_, _| Ok(json!({})),
        );
        assert!(err.is_err(), "{name}");
    }
}

#[tokio::test]
async fn disabled_backend_does_not_connect() {
    let config = BackendConfig::from_env(&env_off()).unwrap();
    assert!(!config.enabled);
    let started = std::time::Instant::now();
    let err = ai::complete(
        &config,
        &[json!({"role":"user","content":"219-09-9999"})],
        &[],
    )
    .await;
    assert!(err.unwrap_err().contains("disabled"));
    assert!(started.elapsed() < Duration::from_millis(200));
}

#[tokio::test]
async fn mock_backend_sees_redacted_ssn_and_tools_do_not_write() {
    let dir = std::env::temp_dir().join(format!("ibai-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let broker = IdentityBroker::open(
        dir.join("ib.sqlite3"),
        Some(b"parity-key-parity-key-parity-key!".to_vec()),
        Clock::fixed("2026-01-15T12:00:00+00:00"),
    )
    .await
    .unwrap();
    let ssn = "219-09-9999";
    let a = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","ssn":ssn,"birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    let b = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Exampel","birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    let before = broker.merge_history().await.unwrap().len();
    let mut env = HashMap::new();
    env.insert("REPO_AI_ENABLED".into(), "1".into());
    let runtime = ai::build_runtime(&broker, &env).unwrap();
    let analyst = Principal {
        id: "analyst".into(),
        role: "analyst".into(),
        channel: "test".into(),
    };
    let explained = runtime
        .registry
        .call(
            &analyst,
            "explain_match",
            &json!({"cpid_a": a["cpid"], "cpid_b": b["cpid"]}),
        )
        .unwrap();
    let text = explained.to_string();
    assert!(!text.contains(ssn) && !text.contains("219099999"));
    assert!(!text.contains("Avery"));
    assert!(
        text.contains("advisory") || text.contains("Advisory") || explained["note"].is_string()
    );
    let draft = runtime
        .registry
        .call(
            &analyst,
            "draft_review_note",
            &json!({"cpid_a": a["cpid"], "cpid_b": b["cpid"]}),
        )
        .unwrap();
    assert_eq!(draft["written"], false);
    assert_eq!(draft["status"], "proposed_not_applied");
    let hints = runtime
        .registry
        .call(
            &analyst,
            "duplicate_cluster_hints",
            &json!({"cpid": a["cpid"], "min_confidence": 0.0}),
        )
        .unwrap();
    assert_eq!(hints["merged"], false);
    let _ = runtime
        .registry
        .call(&analyst, "summarize_audit", &json!({"cpid": a["cpid"]}))
        .unwrap();
    assert_eq!(broker.merge_history().await.unwrap().len(), before);
    let viewer = Principal {
        id: "viewer".into(),
        role: "viewer".into(),
        channel: "test".into(),
    };
    assert!(runtime
        .registry
        .call(&viewer, "explain_match", &json!({"cpid_a":1,"cpid_b":2}))
        .is_err());

    let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let seen2 = seen.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 64 * 1024];
        let n = sock.read(&mut buf).await.unwrap_or(0);
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into();
        let body = br#"{"choices":[{"message":{"role":"assistant","content":"noted"}}]}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        let _ = sock.write_all(body).await;
    });
    let mut on = HashMap::new();
    on.insert("REPO_AI_ENABLED".into(), "1".into());
    on.insert(
        "REPO_AI_BASE_URL".into(),
        format!("http://127.0.0.1:{port}/v1"),
    );
    on.insert("REPO_AI_MODEL".into(), "mock".into());
    let config = BackendConfig::from_env(&on).unwrap();
    let reply = ai::complete(
        &config,
        &[json!({"role":"user","content": format!("why match ssn {ssn}")})],
        &[],
    )
    .await
    .unwrap();
    assert_eq!(reply["content"], "noted");
    let captured = seen.lock().unwrap().clone();
    assert!(captured.contains("[SSN]"), "{captured}");
    assert!(!captured.contains(ssn));
    let _ = std::fs::remove_dir_all(dir);
}

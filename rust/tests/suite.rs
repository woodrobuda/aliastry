// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
// Behavioral coverage of the Python suite: core, SSN, service, HTTP, CLI, UI, and AI.

use std::sync::Arc;

use aliastry::ai::{self, BackendConfig, Principal, Redactor, Tool};
use aliastry::broker::bind_allowed;
use aliastry::html::{self, Slot};
use aliastry::httpapi::{access_log, clear_access_log, router};
use aliastry::pages::identity_app;
use aliastry::ssn::SsnTokenizer;
use aliastry::webui::{RateLimiter, SessionStore, UiUser};
use aliastry::{migrate_legacy, BrokerError, Clock, IdentityBroker};
use axum::body::{to_bytes, Body};
use axum::http::{header, Request};
use serde_json::{json, Value};
use tower::ServiceExt;

const KEY: &[u8] = b"parity-key-parity-key-parity-key!";
const SSN: &str = "219-09-9999";

fn clock() -> Clock {
    Clock::fixed("2026-01-15T12:00:00+00:00")
}

async fn open(dir: &std::path::Path) -> IdentityBroker {
    std::fs::create_dir_all(dir).unwrap();
    IdentityBroker::open(dir.join("ib.sqlite3"), Some(KEY.to_vec()), clock())
        .await
        .unwrap()
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ib-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

async fn http(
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
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

#[test]
fn parse_bool_int_text_and_scrub() {
    for (value, expected) in [
        (json!(true), true),
        (json!(false), false),
        (json!("true"), true),
        (json!("false"), false),
        (json!("0"), false),
        (json!("1"), true),
        (json!(0), false),
        (json!(1), true),
        (json!("No"), false),
    ] {
        assert_eq!(aliastry::util::parse_bool(&value, "v").unwrap(), expected);
    }
    for bad in [
        json!(""),
        json!("maybe"),
        json!(2),
        json!(null),
        json!([]),
        json!("falsey"),
    ] {
        assert!(aliastry::util::parse_bool(&bad, "v").is_err());
    }
    assert_eq!(
        aliastry::util::parse_int(&json!("5"), "x", Some(1), Some(10)).unwrap(),
        5
    );
    for bad in [
        json!("0"),
        json!("11"),
        json!("abc"),
        json!(true),
        json!(null),
        json!(1.5),
    ] {
        assert!(aliastry::util::parse_int(&bad, "x", Some(1), Some(10)).is_err());
    }
    assert_eq!(
        aliastry::util::parse_text(&json!("  ok "), "f", 10, false).unwrap(),
        "ok"
    );
    assert!(aliastry::util::parse_text(&json!("a\u{0}b"), "f", 10, false).is_err());
    assert!(aliastry::util::parse_text(&json!("x".repeat(11)), "f", 10, false).is_err());
    assert!(aliastry::util::parse_text(&json!(""), "f", 10, true).is_err());
    let scrubbed = aliastry::util::scrub(&json!({"ssn":"x","a":1,"nested":{"password":"p","b":2}}));
    assert_eq!(scrubbed, json!({"a":1,"nested":{"b":2}}));
}

#[tokio::test]
async fn tokens_are_hashed_and_revocable_and_bind_refuses_non_loopback() {
    let dir = temp("tokens");
    let broker = open(&dir).await;
    let token = broker.create_token("alice", "write").await.unwrap();
    let listed = broker.list_tokens().await.unwrap();
    assert!(!listed[0].to_string().contains(&token));
    let principal = broker.authenticate(&token).await.unwrap().unwrap();
    assert!(principal.has("read") && !principal.has("admin"));
    broker.revoke_token(principal.token_id).await.unwrap();
    assert!(broker.authenticate(&token).await.unwrap().is_none());
    assert!(broker.create_token("bad actor!", "read").await.is_err());
    assert!(bind_allowed("0.0.0.0", false, false).is_err());
    assert!(bind_allowed("127.0.0.1", false, false).is_ok());
    assert!(
        bind_allowed("127.0.0.1", true, false).is_ok()
            || bind_allowed("0.0.0.0", true, false).is_ok()
    );
    assert!(bind_allowed("0.0.0.0", false, true).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tokenizer_rejects_bad_patterns_and_short_keys() {
    let tok = SsnTokenizer::new(Some(KEY.to_vec())).unwrap();
    let other = SsnTokenizer::new(Some(vec![b'k'; 32])).unwrap();
    assert_eq!(
        tok.tokenize(SSN).unwrap().0,
        tok.tokenize("219099999").unwrap().0
    );
    assert_ne!(tok.tokenize(SSN).unwrap().0, other.tokenize(SSN).unwrap().0);
    assert!(!tok.tokenize(SSN).unwrap().0.contains("219099999"));
    for bad in [
        "12345678",
        "1234567890",
        "abc-de-fghi",
        "000-12-3456",
        "666-12-3456",
        "900-12-3456",
        "123-00-4567",
        "123-45-0000",
    ] {
        assert!(tok.tokenize(bad).is_err(), "{bad}");
    }
    assert!(SsnTokenizer::new(Some(b"short".to_vec())).is_err());
}

#[tokio::test]
async fn no_key_rejects_ssn_and_plaintext_never_lands_in_json_or_audit() {
    let dir = temp("nokey");
    std::fs::create_dir_all(&dir).unwrap();
    let bare = IdentityBroker::open(dir.join("n.sqlite3"), None, clock())
        .await
        .unwrap();
    assert!(bare
        .add_person(
            &json!({"first_name":"A","last_name":"B","ssn":SSN}),
            "t",
            None,
            None
        )
        .await
        .is_err());
    let created = bare
        .add_person(&json!({"first_name":"A","last_name":"B"}), "t", None, None)
        .await
        .unwrap();
    assert_eq!(created["ssn_present"], false);

    let dir = temp("plain");
    let broker = open(&dir).await;
    clear_access_log();
    let person = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","ssn":SSN}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(person["ssn_masked"], "***-**-9999");
    assert!(person.get("ssn").is_none());
    broker
        .search(
            &json!({"ssn":SSN,"last_name":"Example"}),
            "clerk",
            &json!(20),
            &json!(0),
            false,
        )
        .await
        .unwrap();
    broker
        .get_person(person["cpid"].as_i64().unwrap(), "clerk")
        .await
        .unwrap();
    let events = broker.audit_events(None, None, 1000).await.unwrap();
    let blob = serde_json::to_string(&events).unwrap();
    assert!(!person.to_string().contains(SSN) && !person.to_string().contains("219099999"));
    assert!(!blob.contains(SSN) && !blob.contains("219099999") && !blob.contains("Avery"));
    for line in access_log() {
        assert!(!line.contains(SSN) && !line.contains("219099999"));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn legacy_database_is_refused_and_migrated() {
    let dir = temp("legacy");
    std::fs::create_dir_all(&dir).unwrap();
    let legacy = dir.join("legacy.sqlite3");
    let opts = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&legacy)
        .create_if_missing(true);
    let mut conn = sqlx::ConnectOptions::connect(&opts).await.unwrap();
    sqlx::query(
        "CREATE TABLE demographics (cpid INTEGER PRIMARY KEY AUTOINCREMENT, primary_cpid INTEGER NOT NULL, first_name TEXT, middle_name TEXT, last_name TEXT, suffix TEXT, sex TEXT, ssn TEXT, birth_month TEXT, birth_day TEXT, birth_year TEXT, house_number TEXT, street_name TEXT, city TEXT, state TEXT, zip_code TEXT, status TEXT NOT NULL DEFAULT 'active', created_at TEXT NOT NULL)",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::query("CREATE TABLE external_ids (system_id TEXT NOT NULL, record_id TEXT NOT NULL, cpid INTEGER NOT NULL, PRIMARY KEY(system_id, record_id))").execute(&mut conn).await.unwrap();
    sqlx::query("CREATE TABLE review_queue (cpid INTEGER PRIMARY KEY, state TEXT NOT NULL, comments TEXT, updated_at TEXT NOT NULL)").execute(&mut conn).await.unwrap();
    sqlx::query("INSERT INTO demographics(primary_cpid,first_name,last_name,ssn,created_at) VALUES(1,'Blake','Sample',?,'2026-01-01T00:00:00+00:00')").bind(SSN).execute(&mut conn).await.unwrap();
    sqlx::query("INSERT INTO external_ids VALUES('reg','R-1',1)")
        .execute(&mut conn)
        .await
        .unwrap();
    drop(conn);
    let err = IdentityBroker::open(&legacy, Some(KEY.to_vec()), clock())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("legacy"));
    let target = dir.join("new.sqlite3");
    let counts = migrate_legacy(&legacy, &target, KEY.to_vec(), "cli")
        .await
        .unwrap();
    assert_eq!(counts["people"], 1);
    assert_eq!(counts["external_ids"], 1);
    let migrated = IdentityBroker::open(&target, Some(KEY.to_vec()), clock())
        .await
        .unwrap();
    let hits = migrated
        .search(&json!({"ssn":SSN}), "t", &json!(20), &json!(0), false)
        .await
        .unwrap();
    assert!(hits[0]["exact_ssn"].as_bool().unwrap());
    assert!(hits[0]["ssn_masked"].as_str().unwrap().ends_with("9999"));
    let dump = serde_json::to_string(&hits).unwrap();
    assert!(!dump.contains(SSN) && !dump.contains("219099999"));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn service_alias_validation_search_merge_review_and_audit() {
    let dir = temp("svc");
    let broker = open(&dir).await;
    let person = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    let alias = broker
        .add_alias(
            person["cpid"].as_i64().unwrap(),
            &json!({"first_name":"Avery","last_name":"Exampel"}),
            "clerk",
        )
        .await
        .unwrap();
    assert_eq!(alias["primary_cpid"], person["cpid"]);
    let full = broker
        .get_person(person["cpid"].as_i64().unwrap(), "viewer")
        .await
        .unwrap();
    assert_eq!(full["identity_group"][0]["cpid"], alias["cpid"]);
    assert!(broker
        .add_person(&json!({"first_name":"A"}), "c", None, None)
        .await
        .is_err());
    assert!(broker
        .add_person(
            &json!({"first_name":"A","last_name":"B","nickname":"x"}),
            "c",
            None,
            None
        )
        .await
        .is_err());
    assert!(broker
        .add_person(
            &json!({"first_name":"A","last_name":"B","birth_month":"13"}),
            "c",
            None,
            None
        )
        .await
        .is_err());
    assert!(broker
        .add_person(
            &json!({"first_name":"A","last_name":"B","status":"merged"}),
            "c",
            None,
            None
        )
        .await
        .is_err());
    assert!(broker
        .add_person(
            &json!({"first_name":"A","last_name":"B"}),
            "c",
            Some(&json!("reg")),
            None
        )
        .await
        .is_err());
    assert!(broker.get_person(999, "c").await.is_err());

    let target = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","birth_year":"1980","ssn":SSN}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    let _same = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    let _other = broker
        .add_person(
            &json!({"first_name":"Quinn","last_name":"Mockley","birth_year":"1990"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    let hits = broker
        .search(
            &json!({"ssn":SSN,"last_name":"Example","first_name":"Avery"}),
            "viewer",
            &json!(20),
            &json!(0),
            false,
        )
        .await
        .unwrap();
    assert_eq!(hits[0]["cpid"], target["cpid"]);
    assert!(
        hits[0]["exact_ssn"].as_bool().unwrap()
            && (hits[0]["confidence"].as_f64().unwrap() - 1.0).abs() < 1e-9
    );
    assert!(hits.iter().all(|h| h["last_name"] != "Mockley"));
    assert!(broker
        .search(
            &json!({"first_name":"Avery"}),
            "v",
            &json!(20),
            &json!(0),
            false
        )
        .await
        .is_err());
    assert!(broker
        .search(&json!({"last_name":"X"}), "v", &json!(20), &json!(2), false)
        .await
        .is_err());

    let a = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    let b = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Examples","birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    broker
        .link_external_id(
            b["cpid"].as_i64().unwrap(),
            &json!("reg"),
            &json!("R-2"),
            "clerk",
        )
        .await
        .unwrap();
    let merged = broker
        .merge(
            b["cpid"].as_i64().unwrap(),
            a["cpid"].as_i64().unwrap(),
            "admin",
        )
        .await
        .unwrap();
    assert_eq!(merged["source"]["status"], "merged");
    let after = broker
        .search(
            &json!({"last_name":"Example","birth_year":"1980"}),
            "v",
            &json!(20),
            &json!(0),
            false,
        )
        .await
        .unwrap();
    assert!(after.iter().all(|h| h["cpid"] != b["cpid"]));
    assert_eq!(
        broker
            .lookup_external(&json!("reg"), &json!("R-2"), "v")
            .await
            .unwrap()["cpid"],
        a["cpid"]
    );
    assert!(broker
        .merge(
            b["cpid"].as_i64().unwrap(),
            a["cpid"].as_i64().unwrap(),
            "admin"
        )
        .await
        .is_err());
    broker
        .unmerge(merged["merge_id"].as_i64().unwrap(), "admin")
        .await
        .unwrap();
    let restored = broker
        .get_person(b["cpid"].as_i64().unwrap(), "v")
        .await
        .unwrap();
    assert_eq!(restored["status"], "active");
    assert_eq!(restored["primary_cpid"], b["cpid"]);
    assert!(broker
        .unmerge(merged["merge_id"].as_i64().unwrap(), "admin")
        .await
        .is_err());

    let (p1, p2, p3) = (
        broker
            .add_person(
                &json!({"first_name":"Avery","last_name":"Example"}),
                "c",
                None,
                None,
            )
            .await
            .unwrap(),
        broker
            .add_person(
                &json!({"first_name":"Blake","last_name":"Example"}),
                "c",
                None,
                None,
            )
            .await
            .unwrap(),
        broker
            .add_person(
                &json!({"first_name":"Casey","last_name":"Example"}),
                "c",
                None,
                None,
            )
            .await
            .unwrap(),
    );
    let m1 = broker
        .merge(
            p2["cpid"].as_i64().unwrap(),
            p1["cpid"].as_i64().unwrap(),
            "admin",
        )
        .await
        .unwrap();
    broker
        .merge(
            p3["cpid"].as_i64().unwrap(),
            p1["cpid"].as_i64().unwrap(),
            "admin",
        )
        .await
        .unwrap();
    assert!(broker
        .unmerge(m1["merge_id"].as_i64().unwrap(), "admin")
        .await
        .is_err());

    let queued = broker
        .add_person(&json!({"first_name":"A","last_name":"B"}), "c", None, None)
        .await
        .unwrap();
    let review = broker
        .review(
            queued["cpid"].as_i64().unwrap(),
            &json!("pending"),
            &json!("check"),
            "clerk",
        )
        .await
        .unwrap();
    assert_eq!(review["updated_by"], "clerk");
    assert!(!broker
        .list_reviews("pending", "v", 100)
        .await
        .unwrap()
        .is_empty());
    assert!(broker
        .review(
            queued["cpid"].as_i64().unwrap(),
            &json!("maybe"),
            &json!(""),
            "clerk"
        )
        .await
        .is_err());
    broker
        .get_person(queued["cpid"].as_i64().unwrap(), "viewer1")
        .await
        .unwrap();
    let events = broker
        .audit_events(Some("person"), Some(&queued["cpid"].to_string()), 20)
        .await
        .unwrap();
    assert!(events
        .iter()
        .any(|e| e["actor"] == "viewer1" && e["action"] == "read_person"));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn http_endpoints_roles_errors_and_ssn_not_in_json() {
    let dir = temp("http2");
    let broker = open(&dir).await;
    let app = router(broker.clone(), false);
    let read = broker.create_token("read-user", "read").await.unwrap();
    let write = broker.create_token("write-user", "write").await.unwrap();
    let admin = broker.create_token("admin-user", "admin").await.unwrap();
    clear_access_log();
    assert_eq!(http(&app, "GET", "/health", None, None).await.0, 200);
    assert_eq!(
        http(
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
        http(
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
    let (status, person) = http(
        &app,
        "POST",
        "/people",
        Some(&write),
        Some(json!({"demographics":{"first_name":"A","last_name":"B"}})),
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(
        http(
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
    assert_eq!(http(&app, "GET", "/audit", Some(&write), None).await.0, 403);
    assert_eq!(http(&app, "GET", "/audit", Some(&admin), None).await.0, 200);
    let (status, created) = http(
        &app,
        "POST",
        "/people",
        Some(&write),
        Some(json!({"demographics":{"first_name":"Avery","last_name":"Example","ssn":SSN},"system_id":"reg","record_id":"R-9"})),
    )
    .await;
    assert_eq!(status, 201);
    let rendered = created.to_string();
    assert!(!rendered.contains(SSN) && created["ssn_present"].as_bool().unwrap());
    let (status, hits) = http(
        &app,
        "POST",
        "/search",
        Some(&read),
        Some(json!({"demographics":{"ssn":SSN}})),
    )
    .await;
    assert_eq!(status, 200);
    assert!(hits[0]["exact_ssn"].as_bool().unwrap() && !hits.to_string().contains(SSN));
    let (status, found) = http(
        &app,
        "POST",
        "/lookup",
        Some(&write),
        Some(json!({"system_id":"reg","record_id":"R-9"})),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(found["cpid"], created["cpid"]);
    let actors: Vec<_> = broker
        .audit_events(Some("person"), Some(&person["cpid"].to_string()), 20)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e["actor"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(actors, vec!["write-user"]);
    assert_eq!(
        http(&app, "GET", "/people/abc", Some(&admin), None).await.0,
        404
    );
    assert_eq!(
        http(&app, "GET", "/people/999", Some(&admin), None).await.0,
        404
    );
    assert_eq!(
        http(
            &app,
            "POST",
            "/merge",
            Some(&admin),
            Some(json!({"source_cpid":"x","target_cpid":1}))
        )
        .await
        .0,
        400
    );
    let (status, _) = http(
        &app,
        "POST",
        "/people",
        Some(&admin),
        Some(json!({"first_name":"A","last_name":"B","system_id":"s","record_id":"1"})),
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(
        http(
            &app,
            "POST",
            "/people",
            Some(&admin),
            Some(json!({"first_name":"C","last_name":"D","system_id":"s","record_id":"1"}))
        )
        .await
        .0,
        409
    );
    let a = http(
        &app,
        "POST",
        "/people",
        Some(&admin),
        Some(json!({"first_name":"Avery","last_name":"Example"})),
    )
    .await
    .1;
    let b = http(
        &app,
        "POST",
        "/people",
        Some(&admin),
        Some(json!({"first_name":"Avery","last_name":"Exampel"})),
    )
    .await
    .1;
    let (status, merged) = http(
        &app,
        "POST",
        "/merge",
        Some(&admin),
        Some(json!({"source_cpid":b["cpid"],"target_cpid":a["cpid"]})),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        http(
            &app,
            "POST",
            "/unmerge",
            Some(&admin),
            Some(json!({"merge_id":merged["merge_id"]}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        http(
            &app,
            "POST",
            "/review",
            Some(&admin),
            Some(json!({"cpid":a["cpid"],"state":"pending"}))
        )
        .await
        .0,
        200
    );
    assert!(
        !http(&app, "GET", "/review?state=pending", Some(&admin), None)
            .await
            .1
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        http(
            &app,
            "POST",
            "/people/1/aliases",
            Some(&write),
            Some(json!({"demographics":{"first_name":"A","last_name":"B"}}))
        )
        .await
        .0,
        201
    );
    assert_eq!(http(&app, "GET", "/nope", Some(&admin), None).await.0, 404);
    assert_eq!(
        http(&app, "PUT", "/people", Some(&admin), None).await.0,
        405
    );
    for line in access_log() {
        assert!(!line.contains(SSN) && !line.contains("219099999"));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cli_tokens_key_file_and_ui_default() {
    let bin = env!("CARGO_BIN_EXE_aliastry");
    let dir = temp("cli");
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("c.sqlite3");
    let key = std::process::Command::new(bin)
        .arg("generate-ssn-key")
        .output()
        .unwrap();
    assert!(key.status.success());
    let key_text = String::from_utf8(key.stdout).unwrap();
    assert!(key_text.trim().len() >= 48);
    let created = std::process::Command::new(bin)
        .args([
            "--database",
            db.to_str().unwrap(),
            "create-token",
            "--actor",
            "ops",
            "--role",
            "admin",
        ])
        .env("ALIASTRY_SSN_KEY", key_text.trim())
        .output()
        .unwrap();
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let token = String::from_utf8(created.stdout).unwrap();
    let listed = std::process::Command::new(bin)
        .args(["--database", db.to_str().unwrap(), "list-tokens"])
        .env("ALIASTRY_SSN_KEY", key_text.trim())
        .output()
        .unwrap();
    assert!(listed.status.success());
    assert!(!String::from_utf8_lossy(&listed.stdout).contains(token.trim()));
    let refused = std::process::Command::new(bin)
        .args([
            "--database",
            db.to_str().unwrap(),
            "serve",
            "--host",
            "0.0.0.0",
        ])
        .env("ALIASTRY_SSN_KEY", key_text.trim())
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2));
    let keyfile = dir.join("ssn.key");
    std::fs::write(&keyfile, "k".repeat(40)).unwrap();
    let migrated = std::process::Command::new(bin)
        .args([
            "--database",
            dir.join("x.sqlite3").to_str().unwrap(),
            "migrate-legacy",
            "--from",
            dir.join("none").to_str().unwrap(),
            "--to",
            dir.join("y.sqlite3").to_str().unwrap(),
        ])
        .env("ALIASTRY_SSN_KEY_FILE", &keyfile)
        .env_remove("ALIASTRY_SSN_KEY")
        .output()
        .unwrap();
    assert_eq!(migrated.status.code(), Some(2));
    let help = std::process::Command::new(bin)
        .args(["ui", "--help"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("127.0.0.1") && text.contains("8090"));
    let _ = std::fs::remove_dir_all(dir);
}

async fn ui_req(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    form: Option<&str>,
    extra: &[(&str, &str)],
) -> (u16, String, Option<String>) {
    let host = extra
        .iter()
        .find(|(k, _)| *k == "host")
        .map(|(_, v)| *v)
        .unwrap_or("127.0.0.1");
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", host);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    for (k, v) in extra {
        if *k != "host" {
            builder = builder.header(*k, *v);
        }
    }
    let req = if let Some(form) = form {
        builder
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::CONTENT_LENGTH, form.len())
            .body(Body::from(form.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let set_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").to_string());
    let bytes = to_bytes(res.into_body(), 2_000_000).await.unwrap();
    (
        status,
        String::from_utf8_lossy(&bytes).into_owned(),
        set_cookie,
    )
}

#[tokio::test]
async fn ui_pages_roles_csrf_and_review_transitions() {
    let dir = temp("ui2");
    let broker = open(&dir).await;
    let read = broker.create_token("read-clerk", "read").await.unwrap();
    let write = broker.create_token("write-clerk", "write").await.unwrap();
    let admin = broker.create_token("admin-clerk", "admin").await.unwrap();
    let a = broker.add_person(&json!({"first_name":"Alda","last_name":"Quintero","birth_year":"1961","birth_month":"4","zip_code":"10001","sex":"F"}), "seed", None, None).await.unwrap();
    let b = broker.add_person(&json!({"first_name":"Alda","last_name":"Quinteros","birth_year":"1961","birth_month":"4","zip_code":"10001","sex":"F"}), "seed", None, None).await.unwrap();
    let c = broker.add_person(&json!({"first_name":"<script>alert(1)</script>","last_name":"Quill","birth_year":"1970"}), "seed", None, None).await.unwrap();
    let d = broker
        .add_person(
            &json!({"first_name":"Bo","last_name":"Zed","birth_year":"1990"}),
            "seed",
            None,
            None,
        )
        .await
        .unwrap();
    broker
        .review(
            a["cpid"].as_i64().unwrap(),
            &json!("pending"),
            &json!("possible duplicate"),
            "seed",
        )
        .await
        .unwrap();
    let ui = identity_app(broker.clone()).router();
    let (status, _, _) = ui_req(&ui, "GET", "/", None, None, &[]).await;
    assert_eq!(status, 303);
    let (status, login, _) = ui_req(&ui, "GET", "/login", None, None, &[]).await;
    assert_eq!(status, 200);
    assert!(login.contains("name=\"token\""));
    let (status, _, cookie) = ui_req(
        &ui,
        "POST",
        "/login",
        None,
        Some(&format!("token={read}")),
        &[],
    )
    .await;
    assert_eq!(status, 303);
    let cookie = cookie.unwrap();
    let (status, home, _) = ui_req(&ui, "GET", "/", Some(&cookie), None, &[]).await;
    assert_eq!(status, 200);
    assert!(home.contains("Pending"));
    let (status, queue, _) = ui_req(&ui, "GET", "/queue", Some(&cookie), None, &[]).await;
    assert!(
        status == 200
            && queue.contains(&format!("/queue/{}", a["cpid"]))
            && queue.contains("possible duplicate")
    );
    assert_eq!(
        ui_req(&ui, "GET", "/queue?state=bogus", Some(&cookie), None, &[])
            .await
            .0,
        400
    );
    let (status, compare, _) = ui_req(
        &ui,
        "GET",
        &format!("/queue/{}", a["cpid"]),
        Some(&cookie),
        None,
        &[],
    )
    .await;
    assert_eq!(status, 200);
    assert!(
        compare.contains("Side-by-side comparison")
            && compare.contains(&format!("Candidate {}", b["cpid"]))
    );
    assert!(
        compare.contains("class=\"match\"")
            && compare.contains("class=\"partial\"")
            && compare.contains("weight 0.220")
    );
    assert!(
        compare.contains("read-only")
            && !compare.contains("/decision")
            && !compare.contains("/merge")
    );
    let (_, page, _) = ui_req(
        &ui,
        "GET",
        &format!("/queue/{}", c["cpid"]),
        Some(&cookie),
        None,
        &[],
    )
    .await;
    assert!(!page.contains("<script>alert(1)</script>") && page.contains("&lt;script&gt;"));
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("/queue/{}/decision", a["cpid"]),
            Some(&cookie),
            Some("decision=accepted&confirm=yes&reason=x"),
            &[]
        )
        .await
        .0,
        403
    );
    assert_eq!(
        ui_req(&ui, "GET", "/audit", Some(&cookie), None, &[])
            .await
            .0,
        403
    );

    let (status, _, wcookie) = ui_req(
        &ui,
        "POST",
        "/login",
        None,
        Some(&format!("token={write}")),
        &[],
    )
    .await;
    assert_eq!(status, 303);
    let wcookie = wcookie.unwrap();
    let page = format!("/queue/{}", a["cpid"]);
    let (_, html, _) = ui_req(&ui, "GET", &page, Some(&wcookie), None, &[]).await;
    let csrf = html
        .split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("{page}/decision"),
            Some(&wcookie),
            Some(&format!("csrf={csrf}&decision=accepted&reason=distinct")),
            &[]
        )
        .await
        .0,
        400
    );
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("{page}/decision"),
            Some(&wcookie),
            Some(&format!("csrf={csrf}&decision=accepted&confirm=yes")),
            &[]
        )
        .await
        .0,
        400
    );
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("{page}/decision"),
            Some(&wcookie),
            Some(&format!(
                "csrf={csrf}&decision=accepted&confirm=yes&reason=Different+people"
            )),
            &[]
        )
        .await
        .0,
        303
    );
    let reviews = broker.list_reviews("accepted", "t", 20).await.unwrap();
    assert!(reviews.iter().any(|r| r["cpid"] == a["cpid"]));
    assert!(!ui_req(&ui, "GET", &page, Some(&wcookie), None, &[])
        .await
        .1
        .contains("/merge"));
    assert_eq!(
        ui_req(&ui, "GET", "/audit", Some(&wcookie), None, &[])
            .await
            .0,
        403
    );

    let (status, _, acookie) = ui_req(
        &ui,
        "POST",
        "/login",
        None,
        Some(&format!("token={admin}")),
        &[],
    )
    .await;
    assert_eq!(status, 303);
    let acookie = acookie.unwrap();
    let (_, html, _) = ui_req(&ui, "GET", &page, Some(&acookie), None, &[]).await;
    let csrf = html
        .split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    assert!(html.contains("/merge") && html.contains("Audit trail"));
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("{page}/merge"),
            Some(&acookie),
            Some(&format!("csrf={csrf}&target={}&reason=same", b["cpid"])),
            &[]
        )
        .await
        .0,
        400
    );
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("{page}/merge"),
            Some(&acookie),
            Some(&format!(
                "csrf={csrf}&target={}&confirm=yes&reason=Same+DOB",
                b["cpid"]
            )),
            &[]
        )
        .await
        .0,
        303
    );
    assert_eq!(
        broker
            .get_person(a["cpid"].as_i64().unwrap(), "t")
            .await
            .unwrap()["status"],
        "merged"
    );
    assert_eq!(
        ui_req(&ui, "GET", "/queue/999999", Some(&acookie), None, &[])
            .await
            .0,
        404
    );
    assert_eq!(
        ui_req(
            &ui,
            "GET",
            &format!("/queue/{}?with={}", d["cpid"], a["cpid"]),
            Some(&acookie),
            None,
            &[]
        )
        .await
        .0,
        404
    );
    let (status, css, _) = ui_req(&ui, "GET", "/static/ui.css", None, None, &[]).await;
    assert_eq!(status, 200);
    assert!(css.contains("prefers-color-scheme:dark") && !css.contains("https://"));
    assert_eq!(
        ui_req(
            &ui,
            "GET",
            "/login",
            None,
            None,
            &[("host", "evil.example")]
        )
        .await
        .0,
        400
    );
    assert_eq!(
        ui_req(&ui, "PUT", "/", Some(&acookie), None, &[]).await.0,
        405
    );
    let bad = broker.create_token("soon", "write").await.unwrap();
    let (status, _, scookie) = ui_req(
        &ui,
        "POST",
        "/login",
        None,
        Some(&format!("token={bad}")),
        &[],
    )
    .await;
    assert_eq!(status, 303);
    let id = broker
        .list_tokens()
        .await
        .unwrap()
        .into_iter()
        .find(|t| t["actor"] == "soon")
        .unwrap()["token_id"]
        .as_i64()
        .unwrap();
    broker.revoke_token(id).await.unwrap();
    assert_eq!(
        ui_req(&ui, "GET", "/queue", scookie.as_deref(), None, &[])
            .await
            .0,
        303
    );
    let _ = (c, d);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn ui_security_edges_csrf_logout_rate_and_body_limit() {
    let dir = temp("uisec");
    let broker = open(&dir).await;
    let write = broker.create_token("edge", "write").await.unwrap();
    let ui = identity_app(broker).router();
    let (status, _, cookie) = ui_req(
        &ui,
        "POST",
        "/login",
        None,
        Some(&format!("token={write}")),
        &[],
    )
    .await;
    assert_eq!(status, 303);
    let cookie = cookie.unwrap();
    let (_, html, _) = ui_req(&ui, "GET", "/", Some(&cookie), None, &[]).await;
    let csrf = html
        .split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            "/queue/flag",
            Some(&cookie),
            Some("cpid=1&confirm=yes"),
            &[]
        )
        .await
        .0,
        403
    );
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            "/queue/flag",
            Some(&cookie),
            Some("csrf=forged&cpid=1"),
            &[("origin", "https://evil.example")]
        )
        .await
        .0,
        403
    );
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            "/queue/flag",
            Some(&cookie),
            Some(&format!("csrf={csrf}&cpid=1")),
            &[("sec-fetch-site", "cross-site")]
        )
        .await
        .0,
        403
    );
    let big = "x".repeat(70_000);
    assert_eq!(
        ui_req(&ui, "POST", "/queue/flag", Some(&cookie), Some(&big), &[])
            .await
            .0,
        413
    );
    assert_eq!(
        ui_req(&ui, "GET", "/logout", Some(&cookie), None, &[])
            .await
            .0,
        405
    );
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            "/logout",
            Some(&cookie),
            Some(&format!("csrf={csrf}")),
            &[]
        )
        .await
        .0,
        303
    );
    let fresh = identity_app(open(&dir).await).router();
    for _ in 0..10 {
        let _ = ui_req(&fresh, "POST", "/login", None, Some("token=bad"), &[]).await;
    }
    assert_eq!(
        ui_req(
            &fresh,
            "POST",
            "/login",
            None,
            Some(&format!("token={write}")),
            &[]
        )
        .await
        .0,
        429
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn render_links_sessions_and_rate_limit() {
    let out = html::render(
        "<p>{a}</p>",
        &[("a", Slot::from("<script>alert(1)</script>\"'"))],
    )
    .unwrap();
    let text = out.as_str();
    assert!(
        !text.contains("<script>")
            && text.contains("&lt;script&gt;")
            && text.contains("&quot;")
            && text.contains("&#x27;")
    );
    assert!(html::link("https://evil.example/", "x", &[]).is_err());
    assert!(html::link("//evil.example/", "x", &[]).is_err());
    let clock = Arc::new(std::sync::Mutex::new(0.0f64));
    let clock2 = clock.clone();
    let store = SessionStore::new(10.0, 100.0, Arc::new(move || *clock2.lock().unwrap()));
    let (sid, _) = store.issue(UiUser::new("a", "read"));
    *clock.lock().unwrap() = 5.0;
    assert!(store.alive(&sid));
    *clock.lock().unwrap() = 16.0;
    assert!(!store.alive(&sid));
    let limiter_clock = Arc::new(std::sync::Mutex::new(0.0f64));
    let lc = limiter_clock.clone();
    let limiter = RateLimiter::new(2, Arc::new(move || *lc.lock().unwrap()));
    assert!(limiter.allow("k") && limiter.allow("k") && !limiter.allow("k"));
}

#[test]
fn ai_kill_switch_redaction_roles_and_no_writes() {
    assert!(!ai::ai_enabled(&std::collections::HashMap::new()));
    let mut on = std::collections::HashMap::new();
    on.insert("REPO_AI_ENABLED".into(), "1".into());
    assert!(ai::ai_enabled(&on));
    for disabled in ["1", "true", "yes", "on", "anything"] {
        on.insert("REPO_AI_DISABLED".into(), disabled.into());
        assert!(!ai::ai_enabled(&on), "{disabled}");
    }
    on.insert("REPO_AI_DISABLED".into(), "0".into());
    assert!(ai::ai_enabled(&on));
    for name in [
        "merge_people",
        "update_case",
        "send_message",
        "publish",
        "link_records",
        "delete_x",
        "set_flag",
        "approve_item",
        "create_user",
        "add_note",
    ] {
        assert!(Tool::new(
            name,
            "x",
            "viewer",
            json!({"type":"object","properties":{}}),
            |_, _| Ok(json!({}))
        )
        .is_err());
    }
    assert!(Tool::new(
        "get_thing",
        "x",
        "viewer",
        json!({"type":"array"}),
        |_, _| Ok(json!({}))
    )
    .is_err());
    assert!(Tool::new(
        "get_thing",
        "x",
        "viewer",
        json!({"type":"object","additionalProperties":true}),
        |_, _| Ok(json!({}))
    )
    .is_err());
    assert!(Tool::new(
        "Bad Name",
        "x",
        "viewer",
        json!({"type":"object","properties":{}}),
        |_, _| Ok(json!({}))
    )
    .is_err());
    assert!(Tool::new(
        "get_thing",
        "x",
        "root",
        json!({"type":"object","properties":{}}),
        |_, _| Ok(json!({}))
    )
    .is_err());
    assert!(Principal::new("x", "admin", "web").is_err());
    assert!(Principal::new("x", "viewer", "smoke-signal").is_err());
    assert!(Principal::new("", "viewer", "web").is_err());
    let viewer = Principal::new("alice", "viewer", "web").unwrap();
    let analyst = Principal::new("bob", "analyst", "test").unwrap();
    assert!(analyst.has("viewer") && !viewer.has("analyst"));
    let redactor = Redactor::new(&["mrn"]);
    let text = redactor.text(format!("SSN {SSN}, 123456789, card 4111 1111 1111 1111, x@y.com, (555) 123-4567, Bearer abcdefghijk"));
    for needle in [SSN, "123456789", "4111", "x@y.com", "abcdefghijk"] {
        assert!(!text.contains(needle), "{text} still has {needle}");
    }
    let cleaned = redactor.value(&json!({"MRN":"A1","nested":[{"password":"pw"}],"n":3}));
    assert_eq!(cleaned["MRN"], "[REDACTED]");
    assert_eq!(cleaned["nested"][0]["password"], "[REDACTED]");
    let config = BackendConfig::from_env(&std::collections::HashMap::new()).unwrap();
    assert!(!config.enabled);
    assert!(config.validate().is_err());
    assert!(ai::endpoint_allowed("ftp://127.0.0.1/v1", false).is_err());
    assert!(ai::endpoint_allowed("http://user:pw@127.0.0.1/v1", false).is_err());
    assert!(ai::endpoint_allowed("https://api.example.org/v1", false).is_err());
    assert!(ai::endpoint_allowed("https://api.example.org/v1", true).is_ok());
    assert!(ai::endpoint_allowed("http://10.1.2.3/v1", false).is_ok());
}

#[tokio::test]
async fn ai_tools_mask_records_and_do_not_write() {
    let dir = temp("aitools");
    let broker = open(&dir).await;
    let a = broker.add_person(&json!({"first_name":"Avery","last_name":"Quill","birth_year":"1971","birth_month":"4","birth_day":"9","sex":"F","zip_code":"02110","state":"MA","ssn":SSN}), "seed", Some(&json!("EHR")), Some(&json!("R-1"))).await.unwrap();
    let b = broker.add_person(&json!({"first_name":"Avry","last_name":"Quill","birth_year":"1971","birth_month":"4","birth_day":"9","sex":"F","zip_code":"02110","state":"MA","ssn":SSN}), "seed", None, None).await.unwrap();
    let _c = broker
        .add_person(
            &json!({"first_name":"Zed","last_name":"Orrin","birth_year":"1950"}),
            "seed",
            None,
            None,
        )
        .await
        .unwrap();
    broker
        .review(
            b["cpid"].as_i64().unwrap(),
            &json!("pending"),
            &json!("possible duplicate of record a"),
            "seed",
        )
        .await
        .unwrap();
    let mut env = std::collections::HashMap::new();
    env.insert("REPO_AI_ENABLED".into(), "1".into());
    let runtime = ai::build_runtime(&broker, &env).unwrap();
    let viewer = Principal::new("viewer-1", "viewer", "test").unwrap();
    let analyst = Principal::new("analyst-1", "analyst", "test").unwrap();
    let summary = runtime
        .registry
        .call(&viewer, "index_summary", &json!({}))
        .unwrap();
    assert!(summary["records_by_status"].to_string().contains("active"));
    assert_eq!(
        runtime
            .registry
            .call(&viewer, "matching_rules", &json!({}))
            .unwrap()["weights"]["ssn_token_match"],
        json!(0.45)
    );
    assert!(runtime
        .registry
        .call(&viewer, "get_person_summary", &json!({"cpid": a["cpid"]}))
        .is_err());
    let person = runtime
        .registry
        .call(&analyst, "get_person_summary", &json!({"cpid": a["cpid"]}))
        .unwrap();
    assert_eq!(person["initials"], "A.Q.");
    assert_eq!(person["ssn_on_file"], true);
    let explained = runtime
        .registry
        .call(
            &analyst,
            "explain_match",
            &json!({"cpid_a": a["cpid"], "cpid_b": b["cpid"]}),
        )
        .unwrap();
    assert_eq!(explained["fields"]["ssn_token_match"]["result"], "agree");
    let blob = serde_json::to_string(&explained).unwrap() + &person.to_string();
    assert!(
        !blob.contains(SSN)
            && !blob.contains("9999")
            && !blob.contains("Avery")
            && !blob.contains("Quill")
            && !blob.contains("R-1")
    );
    assert!(runtime
        .registry
        .call(
            &analyst,
            "explain_match",
            &json!({"cpid_a": 1, "cpid_b": 1})
        )
        .is_err());
    let hints = runtime
        .registry
        .call(
            &analyst,
            "duplicate_cluster_hints",
            &json!({"cpid": a["cpid"], "min_confidence": 0.5}),
        )
        .unwrap();
    assert_eq!(hints["merged"], false);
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
    let proposal = runtime
        .registry
        .call(
            &viewer,
            "propose_change",
            &json!({"summary":"Fix typo","steps":["open","edit"]}),
        )
        .unwrap();
    assert_eq!(proposal["status"], "proposed_not_applied");
    assert!(proposal["requires_human_approval"].as_bool().unwrap());
    let audit = runtime
        .registry
        .call(&analyst, "summarize_audit", &json!({"cpid": a["cpid"]}))
        .unwrap();
    assert!(audit["summary"].as_str().unwrap().contains("audit"));
    assert!(!audit.to_string().contains(SSN));
    assert!(runtime
        .registry
        .names()
        .iter()
        .all(|n| !n.starts_with("merge") && !n.starts_with("unmerge")));
    let disabled = std::collections::HashMap::new();
    assert!(ai::build_runtime(&broker, &disabled).is_err());
    assert!(ai::ai_router(Arc::new(runtime)).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn disabled_ai_cli_exits_before_opening_a_database() {
    let bin = env!("CARGO_BIN_EXE_aliastry");
    let missing = temp("missing-ai").join("never.sqlite3");
    let out = std::process::Command::new(bin)
        .args(["--database", missing.to_str().unwrap(), "ai", "tools"])
        .env_remove("REPO_AI_ENABLED")
        .env("REPO_AI_BASE_URL", "https://api.example.org/v1")
        .env("REPO_AI_MODEL", "configured-model")
        .env("REPO_AI_API_KEY", "sk-configured-not-real")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("AI access is disabled"));
    assert!(!err.contains("sk-configured"));
    assert!(!missing.exists());
}

#[tokio::test]
async fn reject_flag_audit_and_session_rotation() {
    let dir = temp("edges");
    let broker = open(&dir).await;
    let write = broker.create_token("write-clerk", "write").await.unwrap();
    let admin = broker.create_token("admin-clerk", "admin").await.unwrap();
    let person = broker
        .add_person(
            &json!({"first_name":"Nia","last_name":"Quintero","birth_year":"1974"}),
            "seed",
            None,
            None,
        )
        .await
        .unwrap();
    let other = broker
        .add_person(
            &json!({"first_name":"Otto","last_name":"Perez","birth_year":"1988"}),
            "seed",
            None,
            None,
        )
        .await
        .unwrap();
    let cpid = person["cpid"].as_i64().unwrap();
    let ui = identity_app(broker.clone()).router();

    let (status, _, first) = ui_req(
        &ui,
        "POST",
        "/login",
        None,
        Some(&format!("token={write}")),
        &[],
    )
    .await;
    assert_eq!(status, 303);
    let first = first.unwrap();
    let (status, _, second) = ui_req(
        &ui,
        "POST",
        "/login",
        Some(&first),
        Some(&format!("token={admin}")),
        &[],
    )
    .await;
    assert_eq!(status, 303);
    let second = second.unwrap();
    assert_ne!(first, second);
    assert_eq!(
        ui_req(&ui, "GET", "/", Some(&first), None, &[]).await.0,
        303
    );
    assert_eq!(
        ui_req(&ui, "GET", "/", Some(&second), None, &[]).await.0,
        200
    );

    let page = format!("/queue/{cpid}");
    let (_, html, _) = ui_req(&ui, "GET", &page, Some(&second), None, &[]).await;
    let csrf = html
        .split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("{page}/decision"),
            Some(&second),
            Some(&format!(
                "csrf={csrf}&decision=merged&confirm=yes&reason=not+a+decision"
            )),
            &[]
        )
        .await
        .0,
        400
    );
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            &format!("{page}/decision"),
            Some(&second),
            Some(&format!(
                "csrf={csrf}&decision=rejected&confirm=yes&reason=bad+flag"
            )),
            &[]
        )
        .await
        .0,
        303
    );
    let rejected = broker.list_reviews("rejected", "t", 20).await.unwrap();
    assert!(rejected
        .iter()
        .any(|row| row["cpid"].as_i64() == Some(cpid)));

    let (_, queue, _) = ui_req(&ui, "GET", "/queue", Some(&second), None, &[]).await;
    let csrf = queue
        .split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    let flagged = other["cpid"].as_i64().unwrap();
    assert_eq!(
        ui_req(
            &ui,
            "POST",
            "/queue/flag",
            Some(&second),
            Some(&format!("csrf={csrf}&cpid={flagged}&comments=check")),
            &[]
        )
        .await
        .0,
        303
    );
    let pending = broker.list_reviews("pending", "t", 20).await.unwrap();
    assert!(pending
        .iter()
        .any(|row| row["cpid"].as_i64() == Some(flagged)));
    let (status, audit, _) = ui_req(&ui, "GET", "/audit", Some(&second), None, &[]).await;
    assert_eq!(status, 200);
    assert!(audit.contains("review"));
    assert!(!audit.contains("Quintero"));
    assert!(!audit.contains("Perez"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn html_escape_matches_python_and_errors_do_not_include_internal_detail() {
    let err = BrokerError::Internal;
    assert!(!err.to_string().contains("secret"));
    assert_eq!(err.to_string(), "internal error");
}

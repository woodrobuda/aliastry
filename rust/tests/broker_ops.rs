// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use aliastry::{Clock, IdentityBroker};
use serde_json::json;

fn key() -> Vec<u8> {
    b"parity-key-parity-key-parity-key!".to_vec()
}

async fn broker(dir: &std::path::Path) -> IdentityBroker {
    IdentityBroker::open(
        dir.join("ib.sqlite3"),
        Some(key()),
        Clock::fixed("2026-01-15T12:00:00+00:00"),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn merge_unmerge_and_masked_ssn() {
    let dir = std::env::temp_dir().join(format!("ib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let b = broker(&dir).await;
    let ssn = "219-09-9999";
    let a = b
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","birth_year":"1980","ssn":ssn}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    assert!(a["ssn_present"].as_bool().unwrap());
    assert_eq!(a["ssn_masked"], "***-**-9999");
    assert!(!a.to_string().contains("219099999") && !a.to_string().contains(ssn));
    let other = b
        .add_person(
            &json!({"first_name":"Avery","last_name":"Examples","birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .unwrap();
    b.link_external_id(
        other["cpid"].as_i64().unwrap(),
        &json!("reg"),
        &json!("R-2"),
        "clerk",
    )
    .await
    .unwrap();
    let hits = b
        .search(
            &json!({"ssn":ssn,"last_name":"Example","first_name":"Avery"}),
            "viewer",
            &json!(20),
            &json!(0),
            false,
        )
        .await
        .unwrap();
    assert_eq!(hits[0]["cpid"], a["cpid"]);
    assert!(hits[0]["exact_ssn"].as_bool().unwrap());
    assert!((hits[0]["confidence"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    let merged = b
        .merge(
            other["cpid"].as_i64().unwrap(),
            a["cpid"].as_i64().unwrap(),
            "admin",
        )
        .await
        .unwrap();
    assert_eq!(merged["source"]["status"], "merged");
    let looked = b
        .lookup_external(&json!("reg"), &json!("R-2"), "v")
        .await
        .unwrap();
    assert_eq!(looked["cpid"], a["cpid"]);
    b.unmerge(merged["merge_id"].as_i64().unwrap(), "admin")
        .await
        .unwrap();
    let restored = b
        .get_person(other["cpid"].as_i64().unwrap(), "v")
        .await
        .unwrap();
    assert_eq!(restored["status"], "active");
    assert_eq!(restored["primary_cpid"], other["cpid"]);
    let events = b
        .audit_events(Some("person"), Some(&a["cpid"].to_string()), 100)
        .await
        .unwrap();
    let blob = serde_json::to_string(&events).unwrap();
    assert!(!blob.contains(ssn) && !blob.contains("219099999") && !blob.contains("Avery"));
    let _ = std::fs::remove_dir_all(&dir);
}

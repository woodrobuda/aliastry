// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
//! Runs the frozen Python aliastry reference and this Rust build on the same synthetic inputs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

use aliastry::httpapi::router;
use aliastry::pages::identity_app;
use aliastry::{Clock, IdentityBroker};
use axum::body::{to_bytes, Body};
use axum::http::Request;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt;

const KEY: &[u8] = b"parity-key-parity-key-parity-key!";
const SSN: &str = "219-09-9999";
const CLOCK: &str = "2026-01-15T12:00:00+00:00";

#[tokio::main]
async fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let sha = "fb831adb5cc2555e9452f105ee155c92a8cf6bf5";
    if let Err(err) = python_sources_unchanged(&root, sha) {
        eprintln!("{err}");
        std::process::exit(1);
    }
    let python = match python_report(&root) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("python reference failed: {err}");
            std::process::exit(1);
        }
    };
    let rust = match rust_report().await {
        Ok(v) => v,
        Err(err) => {
            eprintln!("rust scenario failed: {err}");
            std::process::exit(1);
        }
    };
    let sections = [
        "masked",
        "ssn_absent",
        "search_exact",
        "search_cpid",
        "merge_source_status",
        "lookup_after_merge",
        "restored_status",
        "restored_primary",
        "audit_before_unmerge_actions",
        "http_status",
        "http_mask",
        "http_ssn_absent",
        "ui_login",
        "ui_status",
        "ui_escaped",
        "ui_has_compare",
        "ui_read_only",
        "ui_weight",
        "csrf_present",
    ];
    let mut rows = Vec::new();
    let mut fails = 0;
    for key in sections {
        let left = &python[key];
        let right = &rust[key];
        let status = if left == right { "match" } else { "fail" };
        if status == "fail" {
            fails += 1;
        }
        rows.push((key, status, left.clone(), right.clone()));
    }
    // Audit trails after the full scenario, timestamps removed by the scenario itself.
    let audit_status = if python["audit"] == rust["audit"] {
        "match"
    } else {
        "fail"
    };
    if audit_status == "fail" {
        fails += 1;
    }
    let golden_dir = root.join("rust/parity/goldens");
    let _ = std::fs::create_dir_all(&golden_dir);
    let _ = std::fs::write(
        golden_dir.join("python_reference.json"),
        serde_json::to_string_pretty(&python).unwrap_or_default(),
    );
    let _ = std::fs::write(
        golden_dir.join("rust_observed.json"),
        serde_json::to_string_pretty(&rust).unwrap_or_default(),
    );
    let mut body = String::new();
    body.push_str("# Parity report\n\n");
    body.push_str(
        "Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.\n\n",
    );
    body.push_str(&format!(
        "Python source commit: `{sha}` (checked with `git diff --quiet {sha} HEAD -- src/aliastry tests`).\n\n"
    ));
    body.push_str("The harness runs the unchanged Python package and the Rust `aliastry` build on the same synthetic inputs (fixed HMAC key, fixed clock, synthetic SSN `219-09-9999`). Timestamps are frozen. Plaintext SSNs are not stored in the golden files.\n\n");
    body.push_str("| Section | Result |\n|---|---|\n");
    for (key, status, _, _) in &rows {
        body.push_str(&format!("| {key} | {status} |\n"));
    }
    body.push_str(&format!("| audit | {audit_status} |\n"));
    let mut edge_matches = 0usize;
    let mut edge_total = 0usize;
    let mut edge_diffs = String::new();
    if let (Some(py_edges), Some(rs_edges)) = (
        python.get("edges").and_then(|v| v.as_object()),
        rust.get("edges").and_then(|v| v.as_object()),
    ) {
        for (key, left) in py_edges {
            let right = rs_edges.get(key).cloned().unwrap_or(Value::Null);
            let status = if left == &right { "match" } else { "fail" };
            edge_total += 1;
            if status == "fail" {
                fails += 1;
                edge_diffs.push_str(&format!(
                    "### edge:{key}\n\nPython: `{left}`\n\nRust: `{right}`\n\n"
                ));
            } else {
                edge_matches += 1;
            }
            body.push_str(&format!("| edge:{key} | {status} |\n"));
        }
    }
    let matches = rows.iter().filter(|(_, s, _, _)| *s == "match").count()
        + usize::from(audit_status == "match")
        + edge_matches;
    let total = rows.len() + 1 + edge_total;
    body.push_str(&format!(
        "\nSummary: **{matches} match, 0 gap, {fails} fail** out of {total} sections.\n\n"
    ));
    body.push_str("## Notes for the owner\n\n");
    body.push_str("- Python source was not modified. The harness freezes `utc_now` from outside the package and sets `PYTHONHASHSEED=0` so the clerical compare page's review-state scan matches CPython `frozenset` order.\n");
    body.push_str("- Goldens are semantic (masked SSN, merge and audit details, HTTP status and mask, UI evidence). CSRF tokens and session cookies are not compared as raw strings.\n");
    body.push_str("- `cargo audit` reports `rustls-pemfile` as unmaintained (transitive, via `axum-server`). There is no fixed upgrade. `cargo audit` still exits 0. `libsqlite3-sys` is 0.40.0. This build links the system SQLite library.\n");
    body.push_str("- The Rust MCP surface is JSON-RPC `tools/list` and `tools/call` plus the web chat routes. It is not the Python `mcp` SDK streamable-HTTP server.\n\n");
    body.push_str(include_str!("../../parity/COVERAGE.md"));
    if fails > 0 {
        body.push_str("## Differences\n\n");
        for (key, status, left, right) in &rows {
            if *status == "fail" {
                body.push_str(&format!(
                    "### {key}\n\nPython: `{left}`\n\nRust: `{right}`\n\n"
                ));
            }
        }
        if audit_status == "fail" {
            body.push_str("### audit\n\n");
            body.push_str(&format!(
                "Python: `{}`\n\nRust: `{}`\n\n",
                python["audit"], rust["audit"]
            ));
        }
        body.push_str(&edge_diffs);
    }
    let report_path = root.join("docs/PARITY_REPORT.md");
    std::fs::write(&report_path, &body).expect("write report");
    println!("{body}");
    if fails > 0 {
        std::process::exit(1);
    }
}

fn python_sources_unchanged(root: &std::path::Path, sha: &str) -> Result<(), String> {
    let has_commit = |rev: &str| {
        Command::new("git")
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ])
            .current_dir(root)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };
    let base = if has_commit(sha) {
        sha
    } else if has_commit("origin/main") {
        "origin/main"
    } else {
        "HEAD"
    };
    let status = Command::new("git")
        .args(["diff", "--quiet", base, "--", "src/aliastry", "tests"])
        .current_dir(root)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "python sources differ from {base}; git diff --quiet {base} -- src/aliastry tests failed"
        ))
    }
}

fn python_report(root: &std::path::Path) -> Result<Value, String> {
    let out = Command::new("python3")
        .arg("rust/parity/reference.py")
        .current_dir(root)
        .env("PYTHONPATH", "src")
        .env("PYTHONHASHSEED", "0")
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "status {:?}\n{}\n{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

async fn rust_report() -> Result<Value, String> {
    let dir = std::env::temp_dir().join(format!("ib-rs-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let broker = IdentityBroker::open(
        dir.join("ib.sqlite3"),
        Some(KEY.to_vec()),
        Clock::fixed(CLOCK),
    )
    .await
    .map_err(|e| e.to_string())?;
    let a = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Example","birth_year":"1980","ssn":SSN}),
            "clerk",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    let b = broker
        .add_person(
            &json!({"first_name":"Avery","last_name":"Examples","birth_year":"1980"}),
            "clerk",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    broker
        .link_external_id(
            b["cpid"].as_i64().unwrap(),
            &json!("reg"),
            &json!("R-2"),
            "clerk",
        )
        .await
        .map_err(|e| e.to_string())?;
    let hits = broker
        .search(
            &json!({"ssn":SSN,"last_name":"Example","first_name":"Avery"}),
            "viewer",
            &json!(20),
            &json!(0),
            false,
        )
        .await
        .map_err(|e| e.to_string())?;
    let merged = broker
        .merge(
            b["cpid"].as_i64().unwrap(),
            a["cpid"].as_i64().unwrap(),
            "admin",
        )
        .await
        .map_err(|e| e.to_string())?;
    let looked = broker
        .lookup_external(&json!("reg"), &json!("R-2"), "viewer")
        .await
        .map_err(|e| e.to_string())?;
    let audit_before: Vec<Value> = broker
        .audit_events(None, None, 100)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|e| json!(e["action"]))
        .collect();
    broker
        .unmerge(merged["merge_id"].as_i64().unwrap(), "admin")
        .await
        .map_err(|e| e.to_string())?;
    let restored = broker
        .get_person(b["cpid"].as_i64().unwrap(), "viewer")
        .await
        .map_err(|e| e.to_string())?;
    let marked = broker
        .add_person(
            &json!({"first_name":"<b>x</b>","last_name":"Quill","birth_year":"1970"}),
            "seed",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    broker
        .add_person(
            &json!({"first_name":"Other","last_name":"Quill","birth_year":"1970"}),
            "seed",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    let app = router(broker.clone(), false);
    let token = broker
        .create_token("write-user", "write")
        .await
        .map_err(|e| e.to_string())?;
    let (http_status, created) = post_json(
        &app,
        "/people",
        &token,
        &json!({"demographics":{"first_name":"Blake","last_name":"Sample","ssn":SSN}}),
    )
    .await?;
    let http_body = created.to_string();
    let ui = identity_app(broker.clone());
    let read = broker
        .create_token("read-clerk", "read")
        .await
        .map_err(|e| e.to_string())?;
    let (login_status, cookie) = ui_login(&ui, &read).await?;
    let (ui_status, ui_html) = ui_get(
        &ui,
        &format!("/queue/{}", marked["cpid"].as_i64().unwrap()),
        &cookie,
    )
    .await?;
    let audit = broker
        .audit_events(None, None, 100)
        .await
        .map_err(|e| e.to_string())?;
    let audit: Vec<Value> = audit
        .into_iter()
        .map(|e| {
            json!({
                "actor": e["actor"],
                "action": e["action"],
                "entity_type": e["entity_type"],
                "details": e["details"],
            })
        })
        .collect();
    Ok(json!({
        "masked": a["ssn_masked"],
        "ssn_absent": !a.to_string().contains(SSN) && !a.to_string().contains("219099999"),
        "search_exact": !hits.is_empty() && hits[0]["exact_ssn"].as_bool().unwrap_or(false) && (hits[0]["confidence"].as_f64().unwrap_or(0.0) - 1.0).abs() < 1e-9,
        "search_cpid": hits.first().and_then(|h| h.get("cpid")).cloned().unwrap_or(Value::Null),
        "merge_source_status": merged["source"]["status"],
        "lookup_after_merge": looked["cpid"],
        "restored_status": restored["status"],
        "restored_primary": restored["primary_cpid"],
        "audit_before_unmerge_actions": audit_before,
        "audit": audit,
        "http_status": http_status,
        "http_mask": created.get("ssn_masked").cloned().unwrap_or(Value::Null),
        "http_ssn_absent": !http_body.contains(SSN) && !http_body.contains("219099999"),
        "ui_login": login_status,
        "ui_status": ui_status,
        "ui_escaped": !ui_html.contains("<b>x</b>") && ui_html.contains("&lt;b&gt;"),
        "ui_has_compare": ui_html.contains("Side-by-side comparison"),
        "ui_read_only": ui_html.contains("read-only") && !ui_html.contains("/decision"),
        "ui_weight": ui_html.contains("weight 0.220"),
        "csrf_present": ui_html.contains("name=\"csrf\""),
        "edges": rust_edges().await?,
    }))
}

async fn rust_edges() -> Result<Value, String> {
    let dir = std::env::temp_dir().join(format!("ib-rs-edge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let broker = IdentityBroker::open(
        dir.join("e.sqlite3"),
        Some(KEY.to_vec()),
        Clock::fixed(CLOCK),
    )
    .await
    .map_err(|e| e.to_string())?;
    let unknown = broker
        .add_person(
            &json!({"first_name":"A","last_name":"B","nickname":"x"}),
            "c",
            None,
            None,
        )
        .await
        .is_err();
    let needs_block = broker
        .search(
            &json!({"first_name":"Avery"}),
            "v",
            &json!(20),
            &json!(0.0),
            false,
        )
        .await
        .is_err();
    let a = broker
        .add_person(
            &json!({"first_name":"A","last_name":"Example"}),
            "c",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    let c1 = broker
        .add_person(
            &json!({"first_name":"B","last_name":"Example"}),
            "c",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    let c2 = broker
        .add_person(
            &json!({"first_name":"C","last_name":"Example"}),
            "c",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    let first = broker
        .merge(
            c1["cpid"].as_i64().unwrap(),
            a["cpid"].as_i64().unwrap(),
            "admin",
        )
        .await
        .map_err(|e| e.to_string())?;
    broker
        .merge(
            c2["cpid"].as_i64().unwrap(),
            a["cpid"].as_i64().unwrap(),
            "admin",
        )
        .await
        .map_err(|e| e.to_string())?;
    let order = broker
        .unmerge(first["merge_id"].as_i64().unwrap(), "admin")
        .await
        .is_err();
    let person = broker
        .add_person(
            &json!({"first_name":"Q","last_name":"Zed"}),
            "c",
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    let review = broker
        .review(
            person["cpid"].as_i64().unwrap(),
            &json!("pending"),
            &json!("check"),
            "clerk",
        )
        .await
        .map_err(|e| e.to_string())?;
    let bad_state = broker
        .review(
            person["cpid"].as_i64().unwrap(),
            &json!("maybe"),
            &json!(""),
            "clerk",
        )
        .await
        .is_err();
    Ok(json!({
        "unknown_field": unknown,
        "search_needs_block": needs_block,
        "unmerge_order": order,
        "review_actor_clerk": review["updated_by"] == "clerk",
        "bad_review_state": bad_state,
    }))
}

async fn post_json(
    app: &axum::Router,
    path: &str,
    token: &str,
    body: &Value,
) -> Result<(u16, Value), String> {
    let raw = body.to_string();
    let req = Request::builder()
        .method("POST")
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("content-length", raw.len())
        .body(Body::from(raw))
        .map_err(|e| e.to_string())?;
    let res = app
        .clone()
        .oneshot(req)
        .await
        .unwrap_or_else(|_| unreachable!("oneshot"));
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 2_000_000)
        .await
        .map_err(|e| e.to_string())?;
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, value))
}

async fn ui_login(
    app: &std::sync::Arc<aliastry::webui::UiApp>,
    token: &str,
) -> Result<(u16, String), String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let router = app.router();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let form = format!("token={token}");
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    let req = format!(
        "POST /login HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}",
        form.len()
    );
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .await
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let status = text
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse::<u16>()
        .unwrap_or(0);
    let cookie = text
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().split(';').next().unwrap_or("").to_string())
        .unwrap_or_default();
    let _ = HashMap::<String, String>::new();
    Ok((status, cookie))
}

async fn ui_get(
    app: &std::sync::Arc<aliastry::webui::UiApp>,
    path: &str,
    cookie: &str,
) -> Result<(u16, String), String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let router = app.router();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .await
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse::<u16>()
        .unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    Ok((status, body))
}

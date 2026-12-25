// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
//
// Advisory, read-only AI. Adapted from this repo's Python MCP layer and the
// shared design used by the riaguard Rust port: one kill switch (off by default),
// pluggable OpenAI-compatible backend, local loopback by default, redaction,
// bearer roles, and an AI audit log. No tool can write, send, or execute.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use hmac::{Hmac, Mac};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Column, ConnectOptions, Connection, Row, SqliteConnection};

use crate::broker::{IdentityBroker, DEMOGRAPHIC_FIELDS, REVIEW_STATES, WEIGHTS};
use crate::error::BrokerError;
use crate::util::{self, norm};

type HmacSha256 = Hmac<Sha256>;

const DISABLED: &str = "AI access is disabled. Set REPO_AI_ENABLED=1 (and leave REPO_AI_DISABLED unset) to enable it; REPO_AI_DISABLED=1 always keeps it off. Nothing was started and no model was contacted.";

pub fn ai_enabled(env: &HashMap<String, String>) -> bool {
    let disabled = env
        .get("REPO_AI_DISABLED")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(disabled.as_str(), "" | "0" | "false" | "no" | "off") {
        return false;
    }
    let enabled = env
        .get("REPO_AI_ENABLED")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(enabled.as_str(), "1" | "true" | "yes" | "on")
}

pub fn disabled_message() -> &'static str {
    DISABLED
}

#[derive(Clone, Debug)]
pub struct Principal {
    pub id: String,
    pub role: String,
    pub channel: String,
}

impl Principal {
    pub fn new(id: impl Into<String>, role: &str, channel: &str) -> Result<Self, String> {
        let id = id.into();
        if id.is_empty() || id.len() > 128 {
            return Err("principal id must be 1-128 characters".into());
        }
        if role != "viewer" && role != "analyst" {
            return Err("role must be viewer or analyst".into());
        }
        if !matches!(channel, "mcp" | "web" | "cli" | "test") {
            return Err("unknown channel".into());
        }
        Ok(Self {
            id,
            role: role.into(),
            channel: channel.into(),
        })
    }

    pub fn has(&self, role: &str) -> bool {
        let order = ["viewer", "analyst"];
        let have = order.iter().position(|r| *r == self.role).unwrap_or(0);
        let need = order.iter().position(|r| *r == role).unwrap_or(usize::MAX);
        have >= need
    }
}

const WRITE_VERBS: &[&str] = &[
    "add",
    "apply",
    "approve",
    "assign",
    "book",
    "cancel",
    "commit",
    "create",
    "decide",
    "delete",
    "discharge",
    "drop",
    "exec",
    "execute",
    "grant",
    "import",
    "insert",
    "link",
    "merge",
    "migrate",
    "post",
    "publish",
    "put",
    "reject",
    "remove",
    "resolve",
    "revoke",
    "rotate",
    "send",
    "set",
    "submit",
    "unlink",
    "unmerge",
    "update",
    "upsert",
    "write",
];

pub struct Tool {
    pub name: String,
    pub description: String,
    pub min_role: String,
    pub parameters: Value,
    handler: Arc<dyn Fn(Value, Principal) -> Result<Value, String> + Send + Sync>,
}

impl Tool {
    pub fn new(
        name: &str,
        description: &str,
        min_role: &str,
        parameters: Value,
        handler: impl Fn(Value, Principal) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if !regex_ok(name) {
            return Err("tool names must match ^[a-z][a-z0-9_]{1,63}$".into());
        }
        if looks_writable(name) {
            return Err(format!(
                "tool name {name:?} looks like a write operation; the AI layer is read-only"
            ));
        }
        if min_role != "viewer" && min_role != "analyst" {
            return Err("min_role must be a known role".into());
        }
        if parameters.get("type").and_then(|v| v.as_str()) != Some("object") {
            return Err("tool parameters must be a JSON-schema object".into());
        }
        if parameters
            .get("additionalProperties")
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            return Err("tool parameters must set additionalProperties to false".into());
        }
        Ok(Self {
            name: name.into(),
            description: description.into(),
            min_role: min_role.into(),
            parameters,
            handler: Arc::new(handler),
        })
    }
}

fn regex_ok(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    (2..=64).contains(&chars.len())
        && chars[0].is_ascii_lowercase()
        && chars
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
}

fn looks_writable(name: &str) -> bool {
    let parts: Vec<&str> = name.split('_').collect();
    parts.iter().any(|p| WRITE_VERBS.contains(p))
}

pub struct Redactor {
    keys: Vec<String>,
}

impl Redactor {
    pub fn new(extra: &[&str]) -> Self {
        let mut keys = vec![
            "password",
            "passwd",
            "password_hash",
            "secret",
            "token",
            "access_token",
            "api_key",
            "authorization",
            "cookie",
            "ssn",
            "social_security_number",
            "ssn_plain",
            "ssn_token",
            "ssn_last4",
            "ssn_masked",
            "token_sha256",
            "record_id",
            "comments",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
        keys.extend(extra.iter().map(|s| (*s).to_string()));
        Self {
            keys: keys.into_iter().map(|k| k.to_ascii_lowercase()).collect(),
        }
    }

    pub fn value(&self, value: &Value) -> Value {
        match value {
            Value::Object(map) => {
                let mut out = Map::new();
                for (k, v) in map {
                    if self.keys.iter().any(|s| k.eq_ignore_ascii_case(s)) {
                        out.insert(k.clone(), json!("[REDACTED]"));
                    } else {
                        out.insert(k.clone(), self.value(v));
                    }
                }
                Value::Object(out)
            }
            Value::Array(items) => Value::Array(items.iter().map(|v| self.value(v)).collect()),
            Value::String(s) => Value::String(self.text(s.clone())),
            other => other.clone(),
        }
    }

    pub fn text(&self, mut value: String) -> String {
        value = replace_ssn(&value);
        value = replace_card(&value);
        value = replace_id9(&value);
        value = replace_email(&value);
        value = replace_phone(&value);
        value = replace_bearer(&value);
        value
    }
}

fn replace_card(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            let mut digits = 0;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || chars[i] == ' ' || chars[i] == '-')
            {
                if chars[i].is_ascii_digit() {
                    digits += 1;
                }
                i += 1;
            }
            if (13..=16).contains(&digits) {
                out.push_str("[CARD]");
            } else {
                out.extend(chars[start..i].iter());
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_email(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_alphanumeric() || matches!(chars[i], '.' | '_' | '%' | '+' | '-') {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric()
                    || matches!(chars[i], '.' | '_' | '%' | '+' | '-' | '@'))
            {
                i += 1;
            }
            let slice: String = chars[start..i].iter().collect();
            if slice.contains('@') && slice.split('@').nth(1).is_some_and(|d| d.contains('.')) {
                out.push_str("[EMAIL]");
            } else {
                out.push_str(&slice);
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_phone(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '(' || chars[i].is_ascii_digit() {
            let start = i;
            let mut digits = 0;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || matches!(chars[i], '(' | ')' | '-' | '.' | ' '))
            {
                if chars[i].is_ascii_digit() {
                    digits += 1;
                }
                i += 1;
                if digits > 10 {
                    break;
                }
            }
            if digits == 10 {
                out.push_str("[PHONE]");
            } else {
                out.extend(chars[start..i].iter());
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_ssn(value: &str) -> String {
    let mut out = String::new();
    let b = value.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if i + 11 <= b.len()
            && b[i].is_ascii_digit()
            && b[i + 3] == b'-'
            && b[i + 6] == b'-'
            && b[i + 1].is_ascii_digit()
            && b[i + 2].is_ascii_digit()
            && b[i + 4].is_ascii_digit()
            && b[i + 5].is_ascii_digit()
            && (i + 7..i + 11).all(|j| b[j].is_ascii_digit())
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
        {
            out.push_str("[SSN]");
            i += 11;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

fn replace_id9(value: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + 9 <= chars.len()
            && chars[i..i + 9].iter().all(|c| c.is_ascii_digit())
            && (i == 0 || !chars[i - 1].is_ascii_digit() && chars[i - 1] != '-')
            && (i + 9 == chars.len() || !chars[i + 9].is_ascii_digit() && chars[i + 9] != '-')
        {
            out.push_str("[ID9]");
            i += 9;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_bearer(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    if let Some(idx) = lower.find("bearer ") {
        let rest = idx + "bearer ".len();
        if value.len() >= rest + 8 {
            return format!("{}bearer [REDACTED]", &value[..idx]);
        }
    }
    value.to_string()
}

pub struct AuditLog {
    path: Option<std::path::PathBuf>,
    key: Vec<u8>,
    prev: Mutex<String>,
    recent: Mutex<Vec<Value>>,
}

impl AuditLog {
    pub fn new(path: Option<&Path>) -> Self {
        let mut key = vec![0u8; 32];
        getrandom::getrandom(&mut key).ok();
        Self {
            path: path.map(|p| p.to_path_buf()),
            key,
            prev: Mutex::new("0".repeat(64)),
            recent: Mutex::new(Vec::new()),
        }
    }

    pub fn record(
        &self,
        principal: &Principal,
        tool: &str,
        arguments: &Value,
        outcome: &str,
    ) -> Value {
        let keys: Vec<String> = arguments
            .as_object()
            .map(|m| {
                let mut k: Vec<_> = m.keys().cloned().collect();
                k.sort();
                k.truncate(20);
                k
            })
            .unwrap_or_default();
        let digest = self.args_digest(arguments);
        let mut entry = json!({
            "event": "tool_call",
            "actor": principal.id,
            "role": principal.role,
            "channel": principal.channel,
            "tool": tool,
            "arg_keys": keys,
            "args_hmac": digest,
            "outcome": outcome,
        });
        let mut prev = self.prev.lock().expect("audit");
        entry["prev"] = json!(prev.clone());
        let hash = hex::encode(Sha256::digest(
            format!("{prev}{}", util::py_dumps(&entry)).as_bytes(),
        ));
        entry["hash"] = json!(hash.clone());
        *prev = hash;
        if let Some(path) = &self.path {
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                use std::io::Write;
                let _ = writeln!(file, "{}", util::py_dumps(&entry));
            }
        }
        self.recent.lock().expect("recent").push(entry.clone());
        // Never log argument values or tool results.
        eprintln!(
            "ai tool_call actor={} tool={tool} outcome={outcome}",
            principal.id
        );
        entry
    }

    fn args_digest(&self, arguments: &Value) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("hmac");
        mac.update(util::py_dumps(arguments).as_bytes());
        hex::encode(mac.finalize().into_bytes())[..32].to_string()
    }

    pub fn recent(&self) -> Vec<Value> {
        self.recent.lock().expect("recent").clone()
    }
}

pub struct ToolRegistry {
    tools: Vec<Tool>,
    pub audit: AuditLog,
    pub redactor: Redactor,
}

impl ToolRegistry {
    pub fn call(
        &self,
        principal: &Principal,
        name: &str,
        arguments: &Value,
    ) -> Result<Value, String> {
        let started = Instant::now();
        let tool_name = if regex_ok(name) { name } else { "<invalid>" };
        let mut outcome = "error";
        let result = (|| {
            let Some(tool) = self.tools.iter().find(|t| t.name == name) else {
                return Err("unknown tool".into());
            };
            if !principal.has(&tool.min_role) {
                outcome = "denied";
                return Err(format!(
                    "the '{}' AI role is required for '{}'",
                    tool.min_role, tool.name
                ));
            }
            let raw = (tool.handler)(arguments.clone(), principal.clone())?;
            outcome = "ok";
            Ok(self.redactor.value(&raw))
        })();
        let _ = started;
        self.audit.record(principal, tool_name, arguments, outcome);
        result
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.tools.iter().map(|t| t.name.clone()).collect();
        names.sort();
        names
    }

    pub fn available(&self, principal: &Principal) -> Vec<&Tool> {
        self.tools
            .iter()
            .filter(|t| principal.has(&t.min_role))
            .collect()
    }
}

#[derive(Clone)]
pub struct BackendConfig {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    api_key: String,
    pub allow_remote: bool,
}

impl std::fmt::Debug for BackendConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendConfig")
            .field("enabled", &self.enabled)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field(
                "api_key",
                &if self.api_key.is_empty() {
                    "none"
                } else {
                    "[REDACTED]"
                },
            )
            .field("allow_remote", &self.allow_remote)
            .finish()
    }
}

impl BackendConfig {
    pub fn from_env(env: &HashMap<String, String>) -> Result<Self, String> {
        let allow_remote = matches!(
            env.get("REPO_AI_ALLOW_REMOTE_BACKEND")
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("1") | Some("true") | Some("yes") | Some("on")
        );
        let key_var = env
            .get("REPO_AI_API_KEY_ENV")
            .map(|s| s.as_str())
            .unwrap_or("REPO_AI_API_KEY");
        Ok(Self {
            enabled: ai_enabled(env),
            base_url: env.get("REPO_AI_BASE_URL").cloned().unwrap_or_default(),
            model: env.get("REPO_AI_MODEL").cloned().unwrap_or_default(),
            api_key: env.get(key_var).cloned().unwrap_or_default(),
            allow_remote,
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Err(
                "AI access is disabled (kill switch: REPO_AI_ENABLED/REPO_AI_DISABLED)".into(),
            );
        }
        if self.base_url.is_empty() || self.model.is_empty() {
            return Err("REPO_AI_BASE_URL and REPO_AI_MODEL must both be set".into());
        }
        endpoint_allowed(&self.base_url, self.allow_remote)
    }
}

pub fn endpoint_allowed(url: &str, allow_remote: bool) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .map(|r| ("https", r))
        .or_else(|| url.strip_prefix("http://").map(|r| ("http", r)))
        .ok_or_else(|| "REPO_AI_BASE_URL must be an http(s) URL".to_string())?;
    if url.contains('@') || url.contains('?') || url.contains('#') {
        return Err("REPO_AI_BASE_URL must not contain credentials, a query or a fragment".into());
    }
    let host = rest
        .1
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    let local = is_local(host);
    if !local && !allow_remote {
        return Err(
            "refusing a non-local model endpoint; set REPO_AI_ALLOW_REMOTE_BACKEND=1 after confirming the provider may receive this data"
                .into(),
        );
    }
    if !local && rest.0 != "https" {
        return Err("remote model endpoints must use https".into());
    }
    Ok(())
}

fn is_local(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1") {
        return true;
    }
    if let Some((a, rest)) = host.split_once('.') {
        if let (Ok(a), Some((b, _))) = (a.parse::<u8>(), rest.split_once('.')) {
            let b: u8 = b.parse().unwrap_or(255);
            return a == 10 || (a == 192 && b == 168) || (a == 172 && (16..=31).contains(&b));
        }
    }
    false
}

pub struct Runtime {
    pub registry: ToolRegistry,
    pub config: BackendConfig,
    pub ai_enabled: bool,
}

pub fn build_runtime(
    broker: &IdentityBroker,
    env: &HashMap<String, String>,
) -> Result<Runtime, String> {
    if !ai_enabled(env) {
        return Err(DISABLED.into());
    }
    let config = BackendConfig::from_env(env)?;
    if !config.base_url.is_empty() || !config.model.is_empty() {
        config.validate()?;
    }
    let registry = registry_for(broker, env.get("REPO_AI_AUDIT_LOG").map(Path::new))?;
    Ok(Runtime {
        registry,
        config,
        ai_enabled: true,
    })
}

fn registry_for(
    broker: &IdentityBroker,
    audit_path: Option<&Path>,
) -> Result<ToolRegistry, String> {
    let path = broker.path().to_path_buf();
    let tools = identity_tools(path)?;
    Ok(ToolRegistry {
        tools,
        audit: AuditLog::new(audit_path),
        redactor: Redactor::new(&[]),
    })
}

fn identity_tools(path: std::path::PathBuf) -> Result<Vec<Tool>, String> {
    let p = path.clone();
    let explain = Tool::new(
        "explain_match",
        "Explain why two records received their weighted score. Contributing fields are cited with identifiers masked. Advisory only.",
        "analyst",
        json!({"type":"object","properties":{"cpid_a":{"type":"integer"},"cpid_b":{"type":"integer"}},"required":["cpid_a","cpid_b"],"additionalProperties":false}),
        move |args, _| explain_match(&p, &args),
    )?;
    let p = path.clone();
    let draft = Tool::new(
        "draft_review_note",
        "Draft a clerical-review note for a human. Nothing is written to the review queue.",
        "analyst",
        json!({"type":"object","properties":{"cpid_a":{"type":"integer"},"cpid_b":{"type":"integer"}},"required":["cpid_a","cpid_b"],"additionalProperties":false}),
        move |args, _| draft_note(&p, &args),
    )?;
    let p = path.clone();
    let clusters = Tool::new(
        "duplicate_cluster_hints",
        "Hint at duplicate clusters for human review. This never merges records.",
        "analyst",
        json!({"type":"object","properties":{"cpid":{"type":"integer"},"min_confidence":{"type":"number"}},"required":["cpid"],"additionalProperties":false}),
        move |args, _| cluster_hints(&p, &args),
    )?;
    let p = path.clone();
    let summary = Tool::new(
        "summarize_audit",
        "Summarize the audit history of one identity. Field values are not included.",
        "analyst",
        json!({"type":"object","properties":{"cpid":{"type":"integer"}},"required":["cpid"],"additionalProperties":false}),
        move |args, _| summarize_audit(&p, &args),
    )?;
    let p = path.clone();
    let index = Tool::new(
        "index_summary",
        "Counts of records by status, identity groups, review queue and merges.",
        "viewer",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        move |_args, _| index_summary(&p),
    )?;
    let rules = Tool::new(
        "matching_rules",
        "How candidate matching works: weights, normalisation, blocking. No record values.",
        "viewer",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        |_args, _| Ok(matching_rules()),
    )?;
    let p = path.clone();
    let person = Tool::new(
        "get_person_summary",
        "Masked summary of one record. No SSN material and no full names.",
        "analyst",
        json!({"type":"object","properties":{"cpid":{"type":"integer"}},"required":["cpid"],"additionalProperties":false}),
        move |args, _| person_summary(&p, &args),
    )?;
    let p = path;
    let propose = Tool::new(
        "propose_change",
        "Draft a change for a human to review. Nothing is applied, stored or sent.",
        "viewer",
        json!({"type":"object","properties":{"summary":{"type":"string"},"target":{"type":"string"},"steps":{"type":"array"}},"required":["summary"],"additionalProperties":false}),
        move |args, _| {
            let _ = &p;
            Ok(json!({
                "status": "proposed_not_applied",
                "requires_human_approval": true,
                "summary": args.get("summary").and_then(|v| v.as_str()).unwrap_or(""),
                "target": args.get("target").and_then(|v| v.as_str()).unwrap_or(""),
                "steps": args.get("steps").cloned().unwrap_or(json!([])),
                "how_to_apply": "A reviewer applies it through the aliastry API after checking the source records. Nothing was changed by the AI.",
            }))
        },
    )?;
    Ok(vec![
        explain, draft, clusters, summary, index, rules, person, propose,
    ])
}

fn explain_match(path: &Path, args: &Value) -> Result<Value, String> {
    let a = need_i64(args, "cpid_a")?;
    let b = need_i64(args, "cpid_b")?;
    if a == b {
        return Err("choose two different CPIDs".into());
    }
    let left = read_person(path, a)?;
    let right = read_person(path, b)?;
    let compared = compare_masked(&left, &right);
    Ok(json!({
        "advisory": true,
        "same_identity_group": left["primary_cpid"] == right["primary_cpid"],
        "records": [masked(&left), masked(&right)],
        "confidence": compared["confidence"].clone(),
        "fields": compared["fields"].clone(),
        "note": "Advisory comparison only; any merge must be made by a reviewer.",
    }))
}

fn draft_note(path: &Path, args: &Value) -> Result<Value, String> {
    let explained = explain_match(path, args)?;
    let note = format!(
        "Draft clerical note (not saved): records {} and {} have confidence {}. A reviewer must decide and perform any merge or rejection.",
        explained["records"][0]["initials"].as_str().unwrap_or(""),
        explained["records"][1]["initials"].as_str().unwrap_or(""),
        explained["confidence"],
    );
    Ok(json!({
        "status": "proposed_not_applied",
        "requires_human_approval": true,
        "written": false,
        "draft": note,
    }))
}

fn cluster_hints(path: &Path, args: &Value) -> Result<Value, String> {
    let cpid = need_i64(args, "cpid")?;
    let min = args
        .get("min_confidence")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.6);
    let anchor = read_person(path, cpid)?;
    let rows = read_only(
        path,
        "SELECT cpid FROM demographics WHERE status IN ('active','inactive') LIMIT 200",
        &[],
    )?;
    let mut high = Vec::new();
    let mut review = Vec::new();
    for row in rows {
        let other = row["cpid"].as_i64().unwrap_or(0);
        if other == cpid {
            continue;
        }
        let person = read_person(path, other)?;
        if person["primary_cpid"] == anchor["primary_cpid"] {
            continue;
        }
        let score = compare_masked(&anchor, &person)["confidence"]
            .as_f64()
            .unwrap_or(0.0);
        if score < min {
            continue;
        }
        let item =
            json!({"cpid": other, "initials": masked(&person)["initials"], "confidence": score});
        if score >= 0.9 {
            high.push(item);
        } else {
            review.push(item);
        }
    }
    Ok(json!({
        "anchor": masked(&anchor),
        "merged": false,
        "high_confidence": high,
        "needs_review": review,
        "note": "Duplicate-cluster hints for human review. Nothing was merged.",
    }))
}

fn summarize_audit(path: &Path, args: &Value) -> Result<Value, String> {
    let cpid = need_i64(args, "cpid")?;
    let _ = read_person(path, cpid)?;
    let rows = read_only(
        path,
        "SELECT action, actor FROM audit_log WHERE entity_type='person' AND entity_id=? ORDER BY event_id",
        &[cpid.to_string()],
    )?;
    let mut counts = Map::new();
    let mut actors = Vec::new();
    for row in &rows {
        let action = row["action"].as_str().unwrap_or("").to_string();
        let n = counts.get(&action).and_then(|v| v.as_i64()).unwrap_or(0) + 1;
        counts.insert(action, json!(n));
        let actor = row["actor"].as_str().unwrap_or("").to_string();
        if !actors.contains(&actor) {
            actors.push(actor);
        }
    }
    Ok(json!({
        "cpid": cpid,
        "events": rows.len(),
        "actions": counts,
        "actors": actors,
        "summary": format!("{} audit events for identity {cpid}. Values are not included.", rows.len()),
        "advisory": true,
    }))
}

fn index_summary(path: &Path) -> Result<Value, String> {
    let by_status = read_only(
        path,
        "SELECT status, COUNT(*) AS n FROM demographics GROUP BY status",
        &[],
    )?;
    let groups = read_only(
        path,
        "SELECT COUNT(DISTINCT primary_cpid) AS n FROM demographics",
        &[],
    )?;
    let merges = read_only(path, "SELECT COUNT(*) AS n FROM merge_history", &[])?;
    Ok(json!({
        "records_by_status": by_status,
        "identity_groups": groups.first().and_then(|r| r.get("n")).cloned().unwrap_or(json!(0)),
        "merges": merges.first().and_then(|r| r.get("n")).cloned().unwrap_or(json!(0)),
        "review_states": REVIEW_STATES,
    }))
}

fn matching_rules() -> Value {
    let mut weights = Map::new();
    for (k, w) in WEIGHTS {
        let name = if *k == "ssn" { "ssn_token_match" } else { *k };
        weights.insert(name.into(), json!(w));
    }
    json!({
        "weights": weights,
        "normalisation": "accents stripped, upper-cased, non-alphanumerics removed",
        "blocking": "only rows sharing the SSN token, last-name initial or birth year are scored",
        "decisions": "the broker never merges automatically; merges and unmerges are human actions",
        "fields": DEMOGRAPHIC_FIELDS,
    })
}

fn person_summary(path: &Path, args: &Value) -> Result<Value, String> {
    let row = read_person(path, need_i64(args, "cpid")?)?;
    Ok(masked(&row))
}

fn masked(row: &Value) -> Value {
    json!({
        "cpid": row["cpid"],
        "primary_cpid": row["primary_cpid"],
        "initials": format!("{}{}", initial(row.get("first_name")), initial(row.get("last_name"))),
        "birth_year": row.get("birth_year").and_then(|v| v.as_str()).unwrap_or(""),
        "status": row.get("status").and_then(|v| v.as_str()).unwrap_or(""),
        "ssn_on_file": row.get("ssn_token").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty()),
    })
}

fn initial(value: Option<&Value>) -> String {
    let text = value.and_then(|v| v.as_str()).unwrap_or("").trim();
    if text.is_empty() {
        String::new()
    } else {
        let ch = text.chars().next().unwrap_or('?');
        format!("{}.", ch.to_ascii_uppercase())
    }
}

fn compare_masked(a: &Value, b: &Value) -> Value {
    let mut fields = Map::new();
    let mut score = 0.0;
    let mut total = 0.0;
    for (key, weight) in WEIGHTS {
        if *key == "ssn" {
            let left = a.get("ssn_token").and_then(|v| v.as_str()).unwrap_or("");
            let right = b.get("ssn_token").and_then(|v| v.as_str()).unwrap_or("");
            if left.is_empty() || right.is_empty() {
                fields.insert(
                    "ssn_token_match".into(),
                    json!({"result": "missing", "weight": weight}),
                );
                continue;
            }
            total += weight;
            let same = util::ct_eq(left, right);
            if same {
                score += weight;
            }
            fields.insert(
                "ssn_token_match".into(),
                json!({"result": if same { "agree" } else { "disagree" }, "weight": weight}),
            );
            continue;
        }
        let left = norm(a.get(*key).and_then(|v| v.as_str()).unwrap_or(""));
        let right = norm(b.get(*key).and_then(|v| v.as_str()).unwrap_or(""));
        if left.is_empty() || right.is_empty() {
            fields.insert(
                (*key).into(),
                json!({"result": "missing", "weight": weight}),
            );
            continue;
        }
        let ratio = if left == right {
            1.0
        } else {
            util::sequence_ratio(&left, &right)
        };
        total += weight;
        score += weight * ratio;
        let label = if ratio == 1.0 {
            "agree"
        } else if ratio >= 0.8 {
            "similar"
        } else {
            "disagree"
        };
        fields.insert((*key).into(), json!({"result": label, "weight": weight}));
    }
    let confidence = if total == 0.0 {
        0.0
    } else {
        util::python_round(score / total, 4)
    };
    json!({"confidence": confidence, "fields": fields})
}

fn need_i64(args: &Value, key: &str) -> Result<i64, String> {
    args.get(key)
        .and_then(|v| v.as_i64())
        .ok_or_else(|| format!("missing argument {key}"))
}

fn read_person(path: &Path, cpid: i64) -> Result<Value, String> {
    let rows = read_only(
        path,
        "SELECT * FROM demographics WHERE cpid=?",
        &[cpid.to_string()],
    )?;
    rows.into_iter().next().ok_or_else(|| "unknown CPID".into())
}

fn read_only(path: &Path, sql: &str, params: &[String]) -> Result<Vec<Value>, String> {
    let trimmed = sql.trim_start().to_ascii_lowercase();
    if !trimmed.starts_with("select") {
        return Err("AI tools are read-only".into());
    }
    let path = path.to_path_buf();
    let sql = sql.to_string();
    let params = params.to_vec();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "database query failed".to_string())?;
        rt.block_on(async move {
            let mut opts = SqliteConnectOptions::new().filename(&path).read_only(true);
            opts = opts.disable_statement_logging();
            let mut conn = SqliteConnection::connect_with(&opts)
                .await
                .map_err(|_| "database query failed".to_string())?;
            sqlx::query("PRAGMA query_only=ON")
                .execute(&mut conn)
                .await
                .map_err(|_| "database query failed".to_string())?;
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            for param in &params {
                query = query.bind(param);
            }
            let rows = query
                .fetch_all(&mut conn)
                .await
                .map_err(|_| "database query failed".to_string())?;
            let mut out = Vec::new();
            for row in rows {
                let mut obj = Map::new();
                for col in row.columns() {
                    let name = col.name().to_string();
                    let value = if let Ok(v) = row.try_get::<i64, _>(name.as_str()) {
                        json!(v)
                    } else if let Ok(v) = row.try_get::<Option<String>, _>(name.as_str()) {
                        match v {
                            Some(s) => Value::String(s),
                            None => Value::Null,
                        }
                    } else {
                        Value::Null
                    };
                    obj.insert(name, value);
                }
                out.push(Value::Object(obj));
            }
            Ok(out)
        })
    })
    .join()
    .map_err(|_| "database query failed".to_string())?
}

/// Sends one chat completion. Refuses to open a connection when AI is off.
pub async fn complete(
    config: &BackendConfig,
    messages: &[Value],
    tools: &[Value],
) -> Result<Value, String> {
    if !config.enabled {
        return Err("AI access is disabled (kill switch: REPO_AI_ENABLED/REPO_AI_DISABLED)".into());
    }
    config.validate()?;
    let redactor = Redactor::new(&[]);
    let messages: Vec<Value> = messages
        .iter()
        .map(|m| {
            let mut copy = m.clone();
            if let Some(text) = copy.get("content").and_then(|v| v.as_str()) {
                copy["content"] = json!(redactor.text(text.to_string()));
            }
            copy
        })
        .collect();
    let mut payload = json!({
        "model": config.model,
        "messages": messages,
        "temperature": 0.1,
        "stream": false,
    });
    if !tools.is_empty() {
        payload["tools"] = json!(tools);
        payload["tool_choice"] = json!("auto");
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|_| "model backend unreachable".to_string())?;
    let mut req = client
        .post(format!(
            "{}/chat/completions",
            config.base_url.trim_end_matches('/')
        ))
        .json(&payload);
    if !config.api_key.is_empty() {
        req = req.bearer_auth(&config.api_key);
    }
    let response = req
        .send()
        .await
        .map_err(|_| "model backend unreachable".to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "model backend returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let body: Value = response
        .json()
        .await
        .map_err(|_| "model backend returned an unexpected response".to_string())?;
    body["choices"][0]["message"]
        .as_object()
        .map(|_| body["choices"][0]["message"].clone())
        .ok_or_else(|| "model backend returned an unexpected response".into())
}

pub async fn chat(
    runtime: &Runtime,
    principal: &Principal,
    message: &str,
) -> Result<Value, String> {
    if !runtime.ai_enabled || !runtime.config.enabled {
        return Err("no model backend configured (set REPO_AI_BASE_URL and REPO_AI_MODEL)".into());
    }
    let redacted = runtime.registry.redactor.text(message.to_string());
    let specs: Vec<Value> = runtime
        .registry
        .available(principal)
        .iter()
        .map(|t| {
            json!({"type":"function","function":{"name": t.name, "description": t.description, "parameters": t.parameters}})
        })
        .collect();
    let reply = complete(
        &runtime.config,
        &[json!({"role": "system", "content": "You are a read-only advisory assistant. You cannot merge, unmerge, or change records."}), json!({"role": "user", "content": redacted})],
        &specs,
    )
    .await?;
    let calls = reply
        .get("tool_calls")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut tools_used = Vec::new();
    let mut proposals = Vec::new();
    for call in calls {
        let name = call["function"]["name"].as_str().unwrap_or("");
        let raw_args = call["function"]["arguments"].as_str().unwrap_or("{}");
        let args: Value = serde_json::from_str(raw_args).unwrap_or(json!({}));
        if let Ok(output) = runtime.registry.call(principal, name, &args) {
            tools_used.push(name.to_string());
            if name == "propose_change" || name == "draft_review_note" {
                proposals.push(output);
            }
        }
    }
    let content = runtime.registry.redactor.text(
        reply
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    );
    Ok(json!({
        "reply": content,
        "tools_used": tools_used,
        "proposals": proposals,
        "advisory": true,
        "notice": "Advisory only. Nothing was changed; proposals must be applied by a human.",
    }))
}

pub fn ai_router(runtime: Arc<Runtime>) -> Result<axum::Router, String> {
    if !runtime.ai_enabled {
        return Err(DISABLED.into());
    }
    use axum::extract::{Path, State};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    let app = Router::new()
        .route(
            "/healthz",
            get(|| async { Json(json!({"status": "ok", "advisory": true})) }),
        )
        .route("/api/tools", get(list_tools))
        .route("/api/tools/:name", post(call_tool))
        .route("/api/chat", post(chat_route))
        .with_state(runtime);
    async fn list_tools(
        State(rt): State<Arc<Runtime>>,
        headers: axum::http::HeaderMap,
    ) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
        let principal = auth(&rt, &headers)?;
        let tools: Vec<Value> = rt
            .registry
            .available(&principal)
            .iter()
            .map(|t| json!({"name": t.name, "min_role": t.min_role, "description": t.description}))
            .collect();
        Ok(Json(
            json!({"principal": principal.id, "role": principal.role, "tools": tools}),
        ))
    }
    async fn call_tool(
        State(rt): State<Arc<Runtime>>,
        headers: axum::http::HeaderMap,
        Path(name): Path<String>,
        Json(body): Json<Value>,
    ) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
        let principal = auth(&rt, &headers)?;
        match rt.registry.call(&principal, &name, &body) {
            Ok(result) => Ok(Json(json!({"result": result, "advisory": true}))),
            Err(err) => Err((
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!({"error": err})),
            )),
        }
    }
    async fn chat_route(
        State(rt): State<Arc<Runtime>>,
        headers: axum::http::HeaderMap,
        Json(body): Json<Value>,
    ) -> Result<Json<Value>, (axum::http::StatusCode, Json<Value>)> {
        let principal = auth(&rt, &headers)?;
        let message = body.get("message").and_then(|v| v.as_str()).unwrap_or("");
        match chat(&rt, &principal, message).await {
            Ok(v) => Ok(Json(v)),
            Err(err) => Err((
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!({"error": err})),
            )),
        }
    }
    fn auth(
        rt: &Runtime,
        headers: &axum::http::HeaderMap,
    ) -> Result<Principal, (axum::http::StatusCode, Json<Value>)> {
        let _ = rt;
        let header = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let Some(token) = header.strip_prefix("Bearer ") else {
            return Err((
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error": "authentication required"})),
            ));
        };
        // Tokens are resolved by the caller-supplied map stored in the audit actor channel "web".
        // The HTTP layer accepts REPO_AI_TOKENS entries of principal:role:sha256.
        let spec = std::env::var("REPO_AI_TOKENS").unwrap_or_default();
        let digest = util::sha256_hex(token.trim().as_bytes());
        for item in spec.split(',') {
            let mut parts = item.trim().split(':');
            let id = parts.next().unwrap_or("");
            let role = parts.next().unwrap_or("");
            let known = parts.next().unwrap_or("");
            if !id.is_empty()
                && (role == "viewer" || role == "analyst")
                && util::ct_eq(known, &digest)
            {
                return Ok(Principal {
                    id: id.into(),
                    role: role.into(),
                    channel: "web".into(),
                });
            }
        }
        Err((
            axum::http::StatusCode::UNAUTHORIZED,
            Json(json!({"error": "authentication required"})),
        ))
    }
    let _ = app;
    Ok(app)
}

/// Map an application bearer token onto an AI role. read -> viewer, write/admin -> analyst.
pub async fn principal_from_app_token(
    broker: &IdentityBroker,
    token: &str,
) -> Result<Option<Principal>, BrokerError> {
    let Some(p) = broker.authenticate(token).await? else {
        return Ok(None);
    };
    let role = if p.role == "read" {
        "viewer"
    } else {
        "analyst"
    };
    Ok(Some(Principal {
        id: format!("app:{}", p.actor),
        role: role.into(),
        channel: "web".into(),
    }))
}

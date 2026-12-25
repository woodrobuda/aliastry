// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteRow};
use sqlx::{ConnectOptions, Connection, Row, SqliteConnection};

use crate::error::{db_err, BrokerError};
use crate::ssn::{mask, token_eq, SsnTokenizer};
use crate::util::{self, norm, object, Clock};

pub const DEMOGRAPHIC_FIELDS: &[&str] = &[
    "first_name",
    "middle_name",
    "last_name",
    "suffix",
    "sex",
    "birth_month",
    "birth_day",
    "birth_year",
    "house_number",
    "street_name",
    "city",
    "state",
    "zip_code",
];

const INPUT_EXTRA: &[&str] = &["ssn", "status"];
const STATUSES: &[&str] = &["active", "inactive", "deleted"];
pub const REVIEW_STATES: &[&str] = &["pending", "accepted", "rejected", "resolved"];
pub const WEIGHTS: &[(&str, f64)] = &[
    ("ssn", 0.45),
    ("last_name", 0.22),
    ("first_name", 0.15),
    ("birth_year", 0.08),
    ("birth_month", 0.025),
    ("birth_day", 0.025),
    ("zip_code", 0.025),
    ("sex", 0.025),
];
const SEARCH_EXTRA: &[&str] = &[
    "middle_name",
    "suffix",
    "house_number",
    "street_name",
    "city",
    "state",
];

const CORE_SQL: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS api_tokens (
        token_id INTEGER PRIMARY KEY AUTOINCREMENT,
        actor TEXT NOT NULL,
        role TEXT NOT NULL CHECK(role IN ('read','write','admin')),
        token_sha256 TEXT NOT NULL UNIQUE,
        created_at TEXT NOT NULL,
        revoked_at TEXT)",
    "CREATE TABLE IF NOT EXISTS audit_log (
        event_id INTEGER PRIMARY KEY AUTOINCREMENT,
        actor TEXT NOT NULL,
        action TEXT NOT NULL,
        entity_type TEXT NOT NULL,
        entity_id TEXT,
        details TEXT NOT NULL DEFAULT '{}',
        created_at TEXT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS ix_audit_entity ON audit_log(entity_type, entity_id)",
];

const APP_SQL: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS demographics (
        cpid INTEGER PRIMARY KEY AUTOINCREMENT,
        primary_cpid INTEGER NOT NULL,
        first_name TEXT, middle_name TEXT, last_name TEXT, suffix TEXT, sex TEXT,
        birth_month TEXT, birth_day TEXT, birth_year TEXT,
        house_number TEXT, street_name TEXT, city TEXT, state TEXT, zip_code TEXT,
        ssn_token TEXT, ssn_last4 TEXT, last_initial TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'active', created_at TEXT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS ix_demo_name ON demographics(last_name, first_name)",
    "CREATE INDEX IF NOT EXISTS ix_demo_ssn_token ON demographics(ssn_token)",
    "CREATE INDEX IF NOT EXISTS ix_demo_block ON demographics(last_initial, birth_year)",
    "CREATE INDEX IF NOT EXISTS ix_demo_primary ON demographics(primary_cpid)",
    "CREATE TABLE IF NOT EXISTS external_ids (
        system_id TEXT NOT NULL, record_id TEXT NOT NULL,
        cpid INTEGER NOT NULL REFERENCES demographics(cpid), PRIMARY KEY(system_id, record_id))",
    "CREATE TABLE IF NOT EXISTS review_queue (
        cpid INTEGER PRIMARY KEY REFERENCES demographics(cpid), state TEXT NOT NULL,
        comments TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL, updated_by TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS merge_history (
        merge_id INTEGER PRIMARY KEY AUTOINCREMENT,
        source_cpid INTEGER NOT NULL, target_root INTEGER NOT NULL,
        moved TEXT NOT NULL, moved_external TEXT NOT NULL, source_status TEXT NOT NULL,
        merged_by TEXT NOT NULL, merged_at TEXT NOT NULL, undone_by TEXT, undone_at TEXT)",
];

pub const ROLES: &[&str] = &["read", "write", "admin"];

#[derive(Clone, Debug)]
pub struct Principal {
    pub actor: String,
    pub role: String,
    pub token_id: i64,
}

impl Principal {
    pub fn has(&self, role: &str) -> bool {
        let have = ROLES.iter().position(|r| *r == self.role).unwrap_or(0);
        let need = ROLES.iter().position(|r| *r == role).unwrap_or(usize::MAX);
        have >= need
    }

    pub fn require(&self, role: &str) -> Result<(), BrokerError> {
        if self.has(role) {
            Ok(())
        } else {
            Err(BrokerError::forbid(format!("role '{role}' required")))
        }
    }
}

#[derive(Clone)]
struct Person {
    cpid: i64,
    primary_cpid: i64,
    fields: Vec<Option<String>>,
    ssn_token: Option<String>,
    ssn_last4: Option<String>,
    #[allow(dead_code)]
    last_initial: String,
    status: String,
    created_at: String,
}

impl Person {
    fn field(&self, name: &str) -> Option<&str> {
        DEMOGRAPHIC_FIELDS
            .iter()
            .position(|f| *f == name)
            .and_then(|i| self.fields[i].as_deref())
    }
}

#[derive(Clone)]
pub struct IdentityBroker {
    path: PathBuf,
    ssn: SsnTokenizer,
    clock: Clock,
}

impl std::fmt::Debug for IdentityBroker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdentityBroker")
            .field("path", &self.path)
            .field("ssn", &self.ssn)
            .finish()
    }
}

impl IdentityBroker {
    pub async fn open(
        database: impl AsRef<Path>,
        ssn_key: Option<Vec<u8>>,
        clock: Clock,
    ) -> Result<Self, BrokerError> {
        let path = database.as_ref().to_path_buf();
        let ssn = SsnTokenizer::new(ssn_key)?;
        if path.exists() && is_legacy(&path).await? {
            return Err(BrokerError::bad(
                "legacy plaintext-SSN database detected; run `aliastry migrate-legacy` to create a tokenized copy",
            ));
        }
        let broker = Self { path, ssn, clock };
        let mut conn = broker.connect(true).await?;
        for sql in CORE_SQL.iter().chain(APP_SQL.iter()) {
            sqlx::query(*sql).execute(&mut conn).await.map_err(db_err)?;
        }
        Ok(broker)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    async fn connect(&self, create: bool) -> Result<SqliteConnection, BrokerError> {
        let mut opts = SqliteConnectOptions::new()
            .filename(&self.path)
            .create_if_missing(create)
            .foreign_keys(true)
            .busy_timeout(std::time::Duration::from_secs(20));
        opts = opts.disable_statement_logging();
        SqliteConnection::connect_with(&opts)
            .await
            .map_err(|_| BrokerError::Msg("unable to open database".into()))
    }

    fn now(&self) -> String {
        self.clock.now()
    }

    pub async fn create_token(&self, actor: &str, role: &str) -> Result<String, BrokerError> {
        if !actor_ok(actor) {
            return Err(BrokerError::bad(
                "actor must be 1-64 characters of A-Z a-z 0-9 . _ @ -",
            ));
        }
        if !ROLES.contains(&role) {
            return Err(BrokerError::bad(format!(
                "role must be one of {}",
                ROLES.join(", ")
            )));
        }
        let token = util::token_urlsafe(32);
        let digest = util::sha256_hex(token.as_bytes());
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let res = sqlx::query(
            "INSERT INTO api_tokens(actor,role,token_sha256,created_at) VALUES(?,?,?,?)",
        )
        .bind(actor)
        .bind(role)
        .bind(&digest)
        .bind(self.now())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let id = res.last_insert_rowid();
        self.audit(
            &mut tx,
            "cli",
            "create_token",
            "api_token",
            Some(id.to_string()),
            json!({"actor": actor, "role": role}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(token)
    }

    pub async fn revoke_token(&self, token_id: i64) -> Result<(), BrokerError> {
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let res = sqlx::query(
            "UPDATE api_tokens SET revoked_at=? WHERE token_id=? AND revoked_at IS NULL",
        )
        .bind(self.now())
        .bind(token_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Err(BrokerError::missing(format!("no active token {token_id}")));
        }
        self.audit(
            &mut tx,
            "cli",
            "revoke_token",
            "api_token",
            Some(token_id.to_string()),
            json!({}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn list_tokens(&self) -> Result<Vec<Value>, BrokerError> {
        let mut conn = self.connect(true).await?;
        let rows = sqlx::query(
            "SELECT token_id,actor,role,created_at,revoked_at FROM api_tokens ORDER BY token_id",
        )
        .fetch_all(&mut conn)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| {
                json!({
                    "token_id": r.get::<i64, _>("token_id"),
                    "actor": r.get::<String, _>("actor"),
                    "role": r.get::<String, _>("role"),
                    "created_at": r.get::<String, _>("created_at"),
                    "revoked_at": r.get::<Option<String>, _>("revoked_at"),
                })
            })
            .collect())
    }

    pub async fn authenticate(&self, token: &str) -> Result<Option<Principal>, BrokerError> {
        if token.is_empty() || token.len() > 256 {
            return Ok(None);
        }
        let digest = util::sha256_hex(token.as_bytes());
        let mut conn = self.connect(true).await?;
        let row = sqlx::query(
            "SELECT token_id,actor,role FROM api_tokens WHERE token_sha256=? AND revoked_at IS NULL",
        )
        .bind(digest)
        .fetch_optional(&mut conn)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| Principal {
            actor: r.get("actor"),
            role: r.get("role"),
            token_id: r.get("token_id"),
        }))
    }

    pub async fn token_active(&self, token_id: i64, role: &str) -> Result<bool, BrokerError> {
        let mut conn = self.connect(true).await?;
        let row =
            sqlx::query("SELECT role FROM api_tokens WHERE token_id=? AND revoked_at IS NULL")
                .bind(token_id)
                .fetch_optional(&mut conn)
                .await
                .map_err(db_err)?;
        Ok(row
            .and_then(|r| r.try_get::<String, _>("role").ok())
            .as_deref()
            == Some(role))
    }

    async fn audit(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        actor: &str,
        action: &str,
        entity_type: &str,
        entity_id: Option<String>,
        details: Value,
    ) -> Result<(), BrokerError> {
        let clean = util::sort_keys(&util::scrub(&details));
        let text = util::py_dumps(&clean);
        sqlx::query(
            "INSERT INTO audit_log(actor,action,entity_type,entity_id,details,created_at) VALUES(?,?,?,?,?,?)",
        )
        .bind(actor)
        .bind(action)
        .bind(entity_type)
        .bind(entity_id)
        .bind(text)
        .bind(self.now())
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn audit_events(
        &self,
        entity_type: Option<&str>,
        entity_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Value>, BrokerError> {
        let limit = if !(1..=1000).contains(&limit) {
            return Err(BrokerError::bad("limit must be >= 1"));
        } else {
            limit
        };
        let mut conn = self.connect(true).await?;
        let rows = match (entity_type, entity_id) {
            (Some(t), Some(id)) => {
                sqlx::query(
                    "SELECT * FROM audit_log WHERE entity_type=? AND entity_id=? ORDER BY event_id DESC LIMIT ?",
                )
                .bind(t)
                .bind(id)
                .bind(limit)
                .fetch_all(&mut conn)
                .await
            }
            (Some(t), None) => {
                sqlx::query(
                    "SELECT * FROM audit_log WHERE entity_type=? ORDER BY event_id DESC LIMIT ?",
                )
                .bind(t)
                .bind(limit)
                .fetch_all(&mut conn)
                .await
            }
            _ => {
                sqlx::query("SELECT * FROM audit_log ORDER BY event_id DESC LIMIT ?")
                    .bind(limit)
                    .fetch_all(&mut conn)
                    .await
            }
        }
        .map_err(db_err)?;
        Ok(rows.iter().map(audit_json).collect())
    }

    pub async fn add_person(
        &self,
        data: &Value,
        actor: &str,
        system_id: Option<&Value>,
        record_id: Option<&Value>,
    ) -> Result<Value, BrokerError> {
        let clean = self.clean(data)?;
        let system_id = optional_text(system_id.unwrap_or(&Value::Null), "system_id", 64)?;
        let record_id = optional_text(record_id.unwrap_or(&Value::Null), "record_id", 128)?;
        if system_id.is_some() != record_id.is_some() {
            return Err(BrokerError::bad(
                "system_id and record_id must be given together",
            ));
        }
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let cpid = self.insert_person(&mut tx, &clean, 0).await?;
        sqlx::query("UPDATE demographics SET primary_cpid=? WHERE cpid=?")
            .bind(cpid)
            .bind(cpid)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        if let (Some(sys), Some(rec)) = (&system_id, &record_id) {
            sqlx::query("INSERT INTO external_ids VALUES(?,?,?)")
                .bind(sys)
                .bind(rec)
                .bind(cpid)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        let fields = fields_supplied(&clean);
        self.audit(
            &mut tx,
            actor,
            "add_person",
            "person",
            Some(cpid.to_string()),
            json!({"fields": fields, "external_system": system_id}),
        )
        .await?;
        let row = self.row(&mut tx, cpid).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(public_view(&row))
    }

    pub async fn add_alias(
        &self,
        primary_cpid: i64,
        data: &Value,
        actor: &str,
    ) -> Result<Value, BrokerError> {
        let clean = self.clean(data)?;
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let root = self.row(&mut tx, primary_cpid).await?.primary_cpid;
        let cpid = self.insert_person(&mut tx, &clean, root).await?;
        self.audit(
            &mut tx,
            actor,
            "add_alias",
            "person",
            Some(cpid.to_string()),
            json!({"primary_cpid": root, "fields": fields_supplied(&clean)}),
        )
        .await?;
        let row = self.row(&mut tx, cpid).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(public_view(&row))
    }

    pub async fn get_person(&self, cpid: i64, actor: &str) -> Result<Value, BrokerError> {
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let row = self.row(&mut tx, cpid).await?;
        let aliases = sqlx::query(
            "SELECT * FROM demographics WHERE primary_cpid=? AND cpid<>? ORDER BY cpid",
        )
        .bind(row.primary_cpid)
        .bind(cpid)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let external = sqlx::query(
            "SELECT system_id, record_id FROM external_ids WHERE cpid=? ORDER BY system_id, record_id",
        )
        .bind(row.primary_cpid)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "read_person",
            "person",
            Some(cpid.to_string()),
            json!({}),
        )
        .await?;
        let mut view = public_view(&row);
        let group: Vec<Value> = aliases
            .iter()
            .map(|r| public_view(&person_from_row(r)))
            .collect();
        let ids: Vec<Value> = external
            .iter()
            .map(|r| {
                json!({
                    "system_id": r.get::<String, _>("system_id"),
                    "record_id": r.get::<String, _>("record_id"),
                })
            })
            .collect();
        view.as_object_mut()
            .unwrap()
            .insert("identity_group".into(), json!(group));
        view.as_object_mut()
            .unwrap()
            .insert("external_ids".into(), json!(ids));
        tx.commit().await.map_err(db_err)?;
        Ok(view)
    }

    pub async fn lookup_external(
        &self,
        system_id: &Value,
        record_id: &Value,
        actor: &str,
    ) -> Result<Value, BrokerError> {
        let system = util::parse_text(system_id, "system_id", 64, true)?;
        let record = util::parse_text(record_id, "record_id", 128, true)?;
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT cpid FROM external_ids WHERE system_id=? AND record_id=?")
            .bind(&system)
            .bind(&record)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Err(BrokerError::missing("unknown external identifier"));
        };
        let cpid: i64 = row.get("cpid");
        // Python audits the original argument, which here is the parsed text when callers pass strings.
        let raw_system = match system_id {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        self.audit(
            &mut tx,
            actor,
            "lookup_external_id",
            "person",
            Some(cpid.to_string()),
            json!({"system_id": raw_system}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        self.get_person(cpid, actor).await
    }

    pub async fn link_external_id(
        &self,
        cpid: i64,
        system_id: &Value,
        record_id: &Value,
        actor: &str,
    ) -> Result<Value, BrokerError> {
        let system = util::parse_text(system_id, "system_id", 64, true)?;
        let record = util::parse_text(record_id, "record_id", 128, true)?;
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let root = self.row(&mut tx, cpid).await?.primary_cpid;
        sqlx::query("INSERT INTO external_ids VALUES(?,?,?)")
            .bind(&system)
            .bind(&record)
            .bind(root)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "link_external_id",
            "person",
            Some(root.to_string()),
            json!({"system_id": system}),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(json!({"cpid": root, "system_id": system, "record_id": record}))
    }

    pub async fn search(
        &self,
        query: &Value,
        actor: &str,
        limit: &Value,
        cutoff: &Value,
        include_inactive: bool,
    ) -> Result<Vec<Value>, BrokerError> {
        let limit = util::parse_int(limit, "limit", Some(1), Some(100))?;
        let cutoff = parse_cutoff(cutoff)?;
        let obj = query
            .as_object()
            .ok_or_else(|| BrokerError::bad("demographics must be an object"))?;
        let mut extra = Vec::new();
        for key in obj.keys() {
            let allowed =
                WEIGHTS.iter().any(|(k, _)| *k == key) || SEARCH_EXTRA.contains(&key.as_str());
            if !allowed {
                extra.push(key.clone());
            }
        }
        if !extra.is_empty() {
            extra.sort();
            return Err(BrokerError::bad(format!(
                "Unknown fields: {}",
                extra.join(", ")
            )));
        }
        let mut probe: Vec<(String, String)> = Vec::new();
        for (key, _) in WEIGHTS {
            if *key == "ssn" {
                continue;
            }
            let text = util::parse_text(obj.get(*key).unwrap_or(&Value::Null), key, 100, false)?;
            probe.push(((*key).to_string(), text));
        }
        let token = match obj.get("ssn") {
            Some(Value::Null) | None => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(v) => {
                let text = match v {
                    Value::String(s) => s.clone(),
                    other => numberish(other),
                };
                if text.is_empty() {
                    None
                } else {
                    Some(self.ssn.tokenize(&text)?.0)
                }
            }
        };
        let last = probe
            .iter()
            .find(|(k, _)| k == "last_name")
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        let initial = norm(last).chars().next().unwrap_or('\0').to_string();
        let initial = if initial == "\0" {
            String::new()
        } else {
            initial
        };
        let birth = probe
            .iter()
            .find(|(k, _)| k == "birth_year")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        if token.is_none() && initial.is_empty() && birth.is_empty() {
            return Err(BrokerError::bad(
                "search needs ssn, last_name or birth_year",
            ));
        }
        let statuses = if include_inactive {
            json!(["active", "inactive"])
        } else {
            json!(["active"])
        };
        let status_text = util::py_dumps(&statuses);
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let rows = sqlx::query(
            "SELECT * FROM demographics WHERE status IN (SELECT value FROM json_each(?)) AND \
             ((? IS NOT NULL AND ssn_token=?) OR (?<>'' AND last_initial=?) OR (?<>'' AND birth_year=?))",
        )
        .bind(&status_text)
        .bind(token.as_deref())
        .bind(token.as_deref())
        .bind(&initial)
        .bind(&initial)
        .bind(&birth)
        .bind(&birth)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let mut matches = Vec::new();
        for row in &rows {
            let person = person_from_row(row);
            let (confidence, exact) = score(&probe, token.as_deref(), &person);
            if confidence >= cutoff {
                let mut item = public_view(&person);
                let rounded = util::python_round(confidence, 4);
                item.as_object_mut().unwrap().insert(
                    "confidence".into(),
                    Value::Number(
                        serde_json::Number::from_f64(rounded)
                            .unwrap_or(serde_json::Number::from(0)),
                    ),
                );
                item.as_object_mut()
                    .unwrap()
                    .insert("exact_ssn".into(), json!(exact));
                matches.push(item);
            }
        }
        matches.sort_by(|a, b| {
            let ca = a.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let cb = b.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.0);
            cb.partial_cmp(&ca)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    let ea = a
                        .get("exact_ssn")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let eb = b
                        .get("exact_ssn")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    eb.cmp(&ea)
                })
        });
        let total_matches = matches.len();
        matches.truncate(limit as usize);
        let mut field_names: Vec<String> = probe
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, _)| k.clone())
            .collect();
        field_names.sort();
        if token.is_some() {
            field_names.push("ssn".into());
        }
        self.audit(
            &mut tx,
            actor,
            "search",
            "person",
            None,
            json!({
                "fields": field_names,
                "candidates_scored": rows.len(),
                "results": total_matches.min(limit as usize),
            }),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(matches)
    }

    pub async fn merge(
        &self,
        source_cpid: i64,
        target_cpid: i64,
        actor: &str,
    ) -> Result<Value, BrokerError> {
        if source_cpid == target_cpid {
            return Err(BrokerError::bad("Cannot merge a record into itself"));
        }
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let source = self.row(&mut tx, source_cpid).await?;
        let target = self.row(&mut tx, target_cpid).await?;
        let root = target.primary_cpid;
        if source.primary_cpid == root {
            return Err(BrokerError::bad("records already share an identity"));
        }
        if source.status == "merged" {
            return Err(BrokerError::bad("source is already merged"));
        }
        let moved_rows = sqlx::query(
            "SELECT cpid, primary_cpid FROM demographics WHERE primary_cpid=? OR cpid=?",
        )
        .bind(source.primary_cpid)
        .bind(source_cpid)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let moved: Vec<(i64, i64)> = moved_rows
            .iter()
            .map(|r| (r.get("cpid"), r.get("primary_cpid")))
            .collect();
        let ids: Vec<i64> = moved.iter().map(|(c, _)| *c).collect();
        let id_json = util::py_dumps(&json!(ids));
        let ext_rows = sqlx::query(
            "SELECT system_id, record_id, cpid FROM external_ids WHERE cpid IN (SELECT value FROM json_each(?))",
        )
        .bind(&id_json)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let moved_ext: Vec<Value> = ext_rows
            .iter()
            .map(|r| {
                json!([
                    r.get::<String, _>("system_id"),
                    r.get::<String, _>("record_id"),
                    r.get::<i64, _>("cpid")
                ])
            })
            .collect();
        let moved_json = util::py_dumps(&json!(moved
            .iter()
            .map(|(c, p)| json!([c, p]))
            .collect::<Vec<_>>()));
        let ext_json = util::py_dumps(&Value::Array(moved_ext));
        sqlx::query(
            "UPDATE demographics SET primary_cpid=? WHERE cpid IN (SELECT value FROM json_each(?))",
        )
        .bind(root)
        .bind(&id_json)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE external_ids SET cpid=? WHERE cpid IN (SELECT value FROM json_each(?))",
        )
        .bind(root)
        .bind(&id_json)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query("UPDATE demographics SET status='merged' WHERE cpid=?")
            .bind(source_cpid)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let res = sqlx::query(
            "INSERT INTO merge_history(source_cpid,target_root,moved,moved_external,source_status,merged_by,merged_at) \
             VALUES(?,?,?,?,?,?,?)",
        )
        .bind(source_cpid)
        .bind(root)
        .bind(&moved_json)
        .bind(&ext_json)
        .bind(&source.status)
        .bind(actor)
        .bind(self.now())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let merge_id = res.last_insert_rowid();
        self.audit(
            &mut tx,
            actor,
            "merge",
            "person",
            Some(source_cpid.to_string()),
            json!({"target_root": root, "merge_id": merge_id}),
        )
        .await?;
        let source_now = self.row(&mut tx, source_cpid).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(json!({
            "merge_id": merge_id,
            "source": public_view(&source_now),
            "target_root": root,
        }))
    }

    pub async fn unmerge(&self, merge_id: i64, actor: &str) -> Result<Value, BrokerError> {
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM merge_history WHERE merge_id=?")
            .bind(merge_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Err(BrokerError::missing(format!("unknown merge {merge_id}")));
        };
        let undone: Option<String> = row.try_get("undone_at").ok().flatten();
        if undone.is_some() {
            return Err(BrokerError::bad("merge already undone"));
        }
        let moved: Vec<Vec<i64>> = serde_json::from_str(row.get::<String, _>("moved").as_str())
            .map_err(|_| BrokerError::Internal)?;
        let moved_ids: Vec<i64> = moved.iter().filter_map(|p| p.first().copied()).collect();
        let id_json = util::py_dumps(&json!(moved_ids));
        let target_root: i64 = row.get("target_root");
        let later = sqlx::query(
            "SELECT 1 FROM merge_history WHERE merge_id>? AND undone_at IS NULL AND \
             (target_root=? OR source_cpid IN (SELECT value FROM json_each(?)))",
        )
        .bind(merge_id)
        .bind(target_root)
        .bind(&id_json)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        if later.is_some() {
            return Err(BrokerError::bad(
                "undo later merges involving these records first",
            ));
        }
        for pair in &moved {
            if pair.len() == 2 {
                sqlx::query("UPDATE demographics SET primary_cpid=? WHERE cpid=?")
                    .bind(pair[1])
                    .bind(pair[0])
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
            }
        }
        let ext: Vec<Value> = serde_json::from_str(row.get::<String, _>("moved_external").as_str())
            .unwrap_or_default();
        for item in ext {
            let Some(arr) = item.as_array() else { continue };
            if arr.len() == 3 {
                let system = arr[0].as_str().unwrap_or("");
                let record = arr[1].as_str().unwrap_or("");
                let cpid = arr[2].as_i64().unwrap_or(0);
                sqlx::query("UPDATE external_ids SET cpid=? WHERE system_id=? AND record_id=?")
                    .bind(cpid)
                    .bind(system)
                    .bind(record)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
            }
        }
        let source_status: String = row.get("source_status");
        let source_cpid: i64 = row.get("source_cpid");
        sqlx::query("UPDATE demographics SET status=? WHERE cpid=?")
            .bind(&source_status)
            .bind(source_cpid)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        sqlx::query("UPDATE merge_history SET undone_by=?, undone_at=? WHERE merge_id=?")
            .bind(actor)
            .bind(self.now())
            .bind(merge_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "unmerge",
            "person",
            Some(source_cpid.to_string()),
            json!({"merge_id": merge_id}),
        )
        .await?;
        let source = self.row(&mut tx, source_cpid).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(json!({"merge_id": merge_id, "source": public_view(&source)}))
    }

    pub async fn review(
        &self,
        cpid: i64,
        state: &Value,
        comments: &Value,
        actor: &str,
    ) -> Result<Value, BrokerError> {
        let state = util::parse_text(state, "state", 20, true)?;
        if !REVIEW_STATES.contains(&state.as_str()) {
            return Err(BrokerError::bad(
                "state must be pending, accepted, rejected, or resolved",
            ));
        }
        let comments = util::parse_text(comments, "comments", 2000, false)?;
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        self.row(&mut tx, cpid).await?;
        let now = self.now();
        sqlx::query(
            "INSERT INTO review_queue VALUES(?,?,?,?,?) ON CONFLICT(cpid) DO UPDATE SET \
             state=excluded.state, comments=excluded.comments, updated_at=excluded.updated_at, \
             updated_by=excluded.updated_by",
        )
        .bind(cpid)
        .bind(&state)
        .bind(&comments)
        .bind(&now)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "review",
            "person",
            Some(cpid.to_string()),
            json!({"state": state}),
        )
        .await?;
        let row = sqlx::query("SELECT * FROM review_queue WHERE cpid=?")
            .bind(cpid)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(review_json(&row))
    }

    pub async fn list_reviews(
        &self,
        state: &str,
        actor: &str,
        limit: i64,
    ) -> Result<Vec<Value>, BrokerError> {
        if !REVIEW_STATES.contains(&state) {
            return Err(BrokerError::bad(
                "state must be pending, accepted, rejected, or resolved",
            ));
        }
        if !(1..=500).contains(&limit) {
            return Err(BrokerError::bad("limit must be >= 1"));
        }
        let mut conn = self.connect(true).await?;
        let mut tx = conn.begin().await.map_err(db_err)?;
        let rows =
            sqlx::query("SELECT * FROM review_queue WHERE state=? ORDER BY updated_at LIMIT ?")
                .bind(state)
                .bind(limit)
                .fetch_all(&mut *tx)
                .await
                .map_err(db_err)?;
        self.audit(
            &mut tx,
            actor,
            "read_reviews",
            "review",
            None,
            json!({"state": state, "results": rows.len()}),
        )
        .await?;
        let out = rows.iter().map(review_json).collect();
        tx.commit().await.map_err(db_err)?;
        Ok(out)
    }

    pub async fn merge_history(&self) -> Result<Vec<Value>, BrokerError> {
        let mut conn = self.connect(true).await?;
        let rows = sqlx::query("SELECT * FROM merge_history ORDER BY merge_id")
            .fetch_all(&mut conn)
            .await
            .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| {
                json!({
                    "merge_id": r.get::<i64, _>("merge_id"),
                    "source_cpid": r.get::<i64, _>("source_cpid"),
                    "target_root": r.get::<i64, _>("target_root"),
                    "moved": serde_json::from_str::<Value>(&r.get::<String, _>("moved")).unwrap_or(Value::Null),
                    "moved_external": serde_json::from_str::<Value>(&r.get::<String, _>("moved_external")).unwrap_or(Value::Null),
                    "source_status": r.get::<String, _>("source_status"),
                    "merged_by": r.get::<String, _>("merged_by"),
                    "merged_at": r.get::<String, _>("merged_at"),
                    "undone_by": r.get::<Option<String>, _>("undone_by"),
                    "undone_at": r.get::<Option<String>, _>("undone_at"),
                })
            })
            .collect())
    }

    fn clean(&self, data: &Value) -> Result<Clean, BrokerError> {
        let obj = data
            .as_object()
            .ok_or_else(|| BrokerError::bad("demographics must be an object"))?;
        let mut extra = Vec::new();
        for key in obj.keys() {
            if !DEMOGRAPHIC_FIELDS.contains(&key.as_str()) && !INPUT_EXTRA.contains(&key.as_str()) {
                extra.push(key.clone());
            }
        }
        if !extra.is_empty() {
            extra.sort();
            return Err(BrokerError::bad(format!(
                "Unknown fields: {}",
                extra.join(", ")
            )));
        }
        let mut fields = Vec::with_capacity(DEMOGRAPHIC_FIELDS.len());
        for name in DEMOGRAPHIC_FIELDS {
            let text = util::parse_text(obj.get(*name).unwrap_or(&Value::Null), name, 100, false)?;
            fields.push(if text.is_empty() { None } else { Some(text) });
        }
        let first = fields[0].clone().unwrap_or_default();
        let last = fields[2].clone().unwrap_or_default();
        if first.is_empty() || last.is_empty() {
            return Err(BrokerError::bad("first_name and last_name are required"));
        }
        for (name, low, high) in [
            ("birth_month", 1i64, 12i64),
            ("birth_day", 1, 31),
            ("birth_year", 1850, 2200),
        ] {
            let idx = DEMOGRAPHIC_FIELDS.iter().position(|f| *f == name).unwrap();
            if let Some(raw) = fields[idx].clone() {
                let n = util::parse_int(&Value::String(raw), name, Some(low), Some(high))?;
                fields[idx] = Some(n.to_string());
            }
        }
        let status_in = match obj.get("status") {
            None | Some(Value::Null) => "active".to_string(),
            Some(Value::String(s)) if s.trim().is_empty() => "active".to_string(),
            Some(v) => util::parse_text(v, "status", 20, false)?,
        };
        let status = if status_in.is_empty() {
            "active".to_string()
        } else {
            status_in
        };
        if !STATUSES.contains(&status.as_str()) {
            return Err(BrokerError::bad(
                "status must be active, inactive or deleted",
            ));
        }
        let mut ssn_token = None;
        let mut ssn_last4 = None;
        if let Some(raw) = obj.get("ssn") {
            let present = match raw {
                Value::Null => false,
                Value::String(s) if s.is_empty() => false,
                _ => true,
            };
            if present {
                let text = match raw {
                    Value::String(s) => s.clone(),
                    other => numberish(other),
                };
                let (token, last4) = self.ssn.tokenize(&text)?;
                ssn_token = Some(token);
                ssn_last4 = Some(last4);
            }
        }
        let last_initial = norm(&last).chars().next().unwrap_or_default().to_string();
        Ok(Clean {
            fields,
            ssn_token,
            ssn_last4,
            last_initial,
            status,
        })
    }

    async fn insert_person(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        clean: &Clean,
        primary: i64,
    ) -> Result<i64, BrokerError> {
        let res = sqlx::query(
            "INSERT INTO demographics(primary_cpid,first_name,middle_name,last_name,suffix,sex,birth_month,\
             birth_day,birth_year,house_number,street_name,city,state,zip_code,ssn_token,ssn_last4,\
             last_initial,status,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(primary)
        .bind(&clean.fields[0])
        .bind(&clean.fields[1])
        .bind(&clean.fields[2])
        .bind(&clean.fields[3])
        .bind(&clean.fields[4])
        .bind(&clean.fields[5])
        .bind(&clean.fields[6])
        .bind(&clean.fields[7])
        .bind(&clean.fields[8])
        .bind(&clean.fields[9])
        .bind(&clean.fields[10])
        .bind(&clean.fields[11])
        .bind(&clean.fields[12])
        .bind(&clean.ssn_token)
        .bind(&clean.ssn_last4)
        .bind(&clean.last_initial)
        .bind(&clean.status)
        .bind(self.now())
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
        Ok(res.last_insert_rowid())
    }

    async fn row(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        cpid: i64,
    ) -> Result<Person, BrokerError> {
        let row = sqlx::query("SELECT * FROM demographics WHERE cpid=?")
            .bind(cpid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db_err)?;
        match row {
            Some(r) => Ok(person_from_row(&r)),
            None => Err(BrokerError::missing(format!("Unknown CPID {cpid}"))),
        }
    }
}

struct Clean {
    fields: Vec<Option<String>>,
    ssn_token: Option<String>,
    ssn_last4: Option<String>,
    last_initial: String,
    status: String,
}

fn fields_supplied(clean: &Clean) -> Vec<String> {
    let mut names = Vec::new();
    for (name, value) in DEMOGRAPHIC_FIELDS.iter().zip(clean.fields.iter()) {
        if value.as_ref().is_some_and(|v| !v.is_empty()) {
            names.push((*name).to_string());
        }
    }
    if clean.ssn_token.is_some() {
        names.push("ssn".into());
    }
    names
}

fn public_view(row: &Person) -> Value {
    let mut map = Map::new();
    map.insert("cpid".into(), json!(row.cpid));
    map.insert("primary_cpid".into(), json!(row.primary_cpid));
    for (name, value) in DEMOGRAPHIC_FIELDS.iter().zip(row.fields.iter()) {
        map.insert(
            (*name).to_string(),
            match value {
                Some(v) => Value::String(v.clone()),
                None => Value::Null,
            },
        );
    }
    map.insert("status".into(), Value::String(row.status.clone()));
    map.insert("created_at".into(), Value::String(row.created_at.clone()));
    map.insert(
        "ssn_present".into(),
        json!(row.ssn_token.as_ref().is_some_and(|s| !s.is_empty())),
    );
    map.insert(
        "ssn_masked".into(),
        match mask(row.ssn_last4.as_deref()) {
            Some(m) => Value::String(m),
            None => Value::Null,
        },
    );
    object(map)
}

fn person_from_row(row: &SqliteRow) -> Person {
    let fields = DEMOGRAPHIC_FIELDS
        .iter()
        .map(|name| row.try_get::<Option<String>, _>(*name).ok().flatten())
        .collect();
    Person {
        cpid: row.try_get("cpid").unwrap_or(0),
        primary_cpid: row.try_get("primary_cpid").unwrap_or(0),
        fields,
        ssn_token: row.try_get("ssn_token").ok().flatten(),
        ssn_last4: row.try_get("ssn_last4").ok().flatten(),
        last_initial: row.try_get("last_initial").unwrap_or_default(),
        status: row.try_get("status").unwrap_or_else(|_| "active".into()),
        created_at: row.try_get("created_at").unwrap_or_default(),
    }
}

fn score(probe: &[(String, String)], token: Option<&str>, row: &Person) -> (f64, bool) {
    let mut score = 0.0;
    let mut total = 0.0;
    let mut exact = false;
    for (key, weight) in WEIGHTS {
        if *key == "ssn" {
            if let (Some(tok), Some(have)) = (token, row.ssn_token.as_deref()) {
                if !have.is_empty() {
                    total += weight;
                    if token_eq(tok, have) {
                        score += weight;
                        exact = true;
                    }
                }
            }
            continue;
        }
        let left = probe
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        let right = row.field(key).unwrap_or("");
        if left.is_empty() || right.is_empty() {
            continue;
        }
        total += weight;
        let a = norm(left);
        let b = norm(right);
        let ratio = if a == b {
            1.0
        } else {
            util::sequence_ratio(&a, &b)
        };
        score += weight * ratio;
    }
    let confidence = if total == 0.0 { 0.0 } else { score / total };
    (confidence, exact)
}

fn audit_json(row: &SqliteRow) -> Value {
    let details_raw: String = row.try_get("details").unwrap_or_else(|_| "{}".into());
    let details: Value = serde_json::from_str(&details_raw).unwrap_or_else(|_| json!({}));
    json!({
        "event_id": row.get::<i64, _>("event_id"),
        "actor": row.get::<String, _>("actor"),
        "action": row.get::<String, _>("action"),
        "entity_type": row.get::<String, _>("entity_type"),
        "entity_id": row.get::<Option<String>, _>("entity_id"),
        "details": details,
        "created_at": row.get::<String, _>("created_at"),
    })
}

fn review_json(row: &SqliteRow) -> Value {
    json!({
        "cpid": row.get::<i64, _>("cpid"),
        "state": row.get::<String, _>("state"),
        "comments": row.get::<String, _>("comments"),
        "updated_at": row.get::<String, _>("updated_at"),
        "updated_by": row.get::<String, _>("updated_by"),
    })
}

fn actor_ok(actor: &str) -> bool {
    !actor.is_empty()
        && actor.len() <= 64
        && actor
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-'))
}

fn optional_text(value: &Value, field: &str, max: usize) -> Result<Option<String>, BrokerError> {
    let text = util::parse_text(value, field, max, false)?;
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

fn parse_cutoff(value: &Value) -> Result<f64, BrokerError> {
    let n = match value {
        Value::Bool(true) => 1.0,
        Value::Bool(false) => 0.0,
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| BrokerError::bad("cutoff must be a number"))?,
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| BrokerError::bad("cutoff must be a number"))?,
        _ => return Err(BrokerError::bad("cutoff must be a number")),
    };
    if !(0.0..=1.0).contains(&n) {
        return Err(BrokerError::bad("cutoff must be 0..1"));
    }
    Ok(n)
}

fn numberish(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if !n.is_f64() {
                    return i.to_string();
                }
            }
            n.as_f64().map(|f| format!("{f}")).unwrap_or_default()
        }
        _ => String::new(),
    }
}

async fn is_legacy(path: &Path) -> Result<bool, BrokerError> {
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .disable_statement_logging();
    let mut conn = SqliteConnection::connect_with(&opts)
        .await
        .map_err(|_| BrokerError::Msg("unable to open database".into()))?;
    let rows = sqlx::query("PRAGMA table_info(demographics)")
        .fetch_all(&mut conn)
        .await
        .map_err(db_err)?;
    Ok(rows
        .iter()
        .any(|r| r.try_get::<String, _>("name").ok().as_deref() == Some("ssn")))
}

pub async fn migrate_legacy(
    old_path: &Path,
    new_path: &Path,
    ssn_key: Vec<u8>,
    actor: &str,
) -> Result<Value, BrokerError> {
    if new_path.exists() {
        return Err(BrokerError::bad("target database already exists"));
    }
    if !old_path.is_file() {
        return Err(BrokerError::bad("source database not found"));
    }
    if !is_legacy(old_path).await? {
        return Err(BrokerError::bad(
            "source is not a legacy plaintext-SSN database",
        ));
    }
    let target = IdentityBroker::open(new_path, Some(ssn_key), Clock::system()).await?;
    let opts = SqliteConnectOptions::new()
        .filename(old_path)
        .read_only(true)
        .disable_statement_logging();
    let mut old = SqliteConnection::connect_with(&opts)
        .await
        .map_err(|_| BrokerError::Msg("unable to open database".into()))?;
    let people = sqlx::query("SELECT * FROM demographics ORDER BY cpid")
        .fetch_all(&mut old)
        .await
        .map_err(db_err)?;
    let external = sqlx::query("SELECT * FROM external_ids")
        .fetch_all(&mut old)
        .await
        .map_err(db_err)?;
    let reviews = sqlx::query("SELECT * FROM review_queue")
        .fetch_all(&mut old)
        .await
        .map_err(db_err)?;
    let mut conn = target.connect(true).await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    for person in &people {
        let ssn_raw = person.try_get::<Option<String>, _>("ssn").ok().flatten();
        let (token, last4) = if let Some(ssn) = ssn_raw.as_deref() {
            if ssn.is_empty() {
                (None, None)
            } else {
                match target.ssn.tokenize(ssn) {
                    Ok((t, l)) => (Some(t), Some(l)),
                    Err(BrokerError::BadRequest(_)) => (None, None),
                    Err(e) => return Err(e),
                }
            }
        } else {
            (None, None)
        };
        let status_raw = person
            .try_get::<Option<String>, _>("status")
            .ok()
            .flatten()
            .unwrap_or_else(|| "active".into());
        let status = if STATUSES.contains(&status_raw.as_str()) || status_raw == "merged" {
            status_raw
        } else {
            "active".into()
        };
        let last = person
            .try_get::<Option<String>, _>("last_name")
            .ok()
            .flatten()
            .unwrap_or_default();
        let initial = norm(&last).chars().next().unwrap_or_default().to_string();
        let created = person
            .try_get::<String, _>("created_at")
            .unwrap_or_else(|_| target.now());
        sqlx::query(
            "INSERT INTO demographics(cpid,primary_cpid,first_name,middle_name,last_name,suffix,sex,birth_month,\
             birth_day,birth_year,house_number,street_name,city,state,zip_code,ssn_token,ssn_last4,\
             last_initial,status,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(person.get::<i64, _>("cpid"))
        .bind(person.get::<i64, _>("primary_cpid"))
        .bind(opt_str(person, "first_name"))
        .bind(opt_str(person, "middle_name"))
        .bind(opt_str(person, "last_name"))
        .bind(opt_str(person, "suffix"))
        .bind(opt_str(person, "sex"))
        .bind(opt_str(person, "birth_month"))
        .bind(opt_str(person, "birth_day"))
        .bind(opt_str(person, "birth_year"))
        .bind(opt_str(person, "house_number"))
        .bind(opt_str(person, "street_name"))
        .bind(opt_str(person, "city"))
        .bind(opt_str(person, "state"))
        .bind(opt_str(person, "zip_code"))
        .bind(token)
        .bind(last4)
        .bind(initial)
        .bind(status)
        .bind(created)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    for ext in &external {
        sqlx::query("INSERT INTO external_ids VALUES(?,?,?)")
            .bind(ext.get::<String, _>("system_id"))
            .bind(ext.get::<String, _>("record_id"))
            .bind(ext.get::<i64, _>("cpid"))
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    for rev in &reviews {
        let comments = rev
            .try_get::<Option<String>, _>("comments")
            .ok()
            .flatten()
            .unwrap_or_default();
        sqlx::query("INSERT INTO review_queue VALUES(?,?,?,?,?)")
            .bind(rev.get::<i64, _>("cpid"))
            .bind(rev.get::<String, _>("state"))
            .bind(comments)
            .bind(rev.get::<String, _>("updated_at"))
            .bind("migration")
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    target
        .audit(
            &mut tx,
            actor,
            "migrate_legacy",
            "database",
            None,
            json!({
                "people": people.len(),
                "external_ids": external.len(),
                "reviews": reviews.len(),
            }),
        )
        .await?;
    tx.commit().await.map_err(db_err)?;
    Ok(json!({
        "people": people.len(),
        "external_ids": external.len(),
        "reviews": reviews.len(),
    }))
}

fn opt_str(row: &SqliteRow, name: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(name).ok().flatten()
}

pub fn loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

pub fn bind_allowed(host: &str, tls: bool, behind: bool) -> Result<(), BrokerError> {
    if !loopback_host(host) && !tls && !behind {
        Err(BrokerError::bad(
            "binding beyond loopback requires --tls-cert/--tls-key or --behind-tls-proxy",
        ))
    } else {
        Ok(())
    }
}

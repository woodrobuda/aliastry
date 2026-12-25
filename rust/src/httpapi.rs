// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, Method, Request, Response, StatusCode};
use axum::middleware::{self, Next};
use axum::Router;
use regex::Regex;
use serde_json::{json, Value};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::broker::{IdentityBroker, Principal};
use crate::error::BrokerError;
use crate::util::{self, parse_bool, parse_int};

pub const MAX_BODY_BYTES: usize = 1_048_576;

static ACCESS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn access_log() -> Vec<String> {
    ACCESS.lock().expect("log").clone()
}

pub fn clear_access_log() {
    ACCESS.lock().expect("log").clear();
}

struct ApiState {
    broker: IdentityBroker,
    tls: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Create,
    Get,
    Alias,
    Link,
    Lookup,
    Search,
    Merge,
    Unmerge,
    Review,
    Reviews,
    Audit,
}

struct RouteDef {
    method: &'static str,
    pattern: Regex,
    role: &'static str,
    kind: Kind,
}

pub fn router(broker: IdentityBroker, tls: bool) -> Router {
    let state = Arc::new(ApiState { broker, tls });
    Router::new()
        .fallback(dispatch)
        .with_state(state)
        .layer(middleware::from_fn(length_guard))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_BYTES))
}

async fn length_guard(req: Request<Body>, next: Next) -> Response<Body> {
    if let Some(len) = content_len(req.headers()) {
        if len > MAX_BODY_BYTES as i64 {
            return json_response(
                413,
                &json!({"error": "request body too large"}),
                false,
                None,
            );
        }
    }
    next.run(req).await
}

fn routes() -> Vec<RouteDef> {
    let cpid = r"(?P<cpid>[0-9]{1,12})";
    vec![
        route("POST", r"^/people$", "write", Kind::Create),
        route("GET", &format!(r"^/people/{cpid}$"), "read", Kind::Get),
        route(
            "POST",
            &format!(r"^/people/{cpid}/aliases$"),
            "write",
            Kind::Alias,
        ),
        route(
            "POST",
            &format!(r"^/people/{cpid}/external-ids$"),
            "write",
            Kind::Link,
        ),
        route("POST", r"^/lookup$", "read", Kind::Lookup),
        route("POST", r"^/search$", "read", Kind::Search),
        route("POST", r"^/merge$", "admin", Kind::Merge),
        route("POST", r"^/unmerge$", "admin", Kind::Unmerge),
        route("POST", r"^/review$", "write", Kind::Review),
        route("GET", r"^/review$", "read", Kind::Reviews),
        route("GET", r"^/audit$", "admin", Kind::Audit),
    ]
}

fn route(method: &'static str, pattern: &str, role: &'static str, kind: Kind) -> RouteDef {
    RouteDef {
        method,
        pattern: Regex::new(pattern).expect("route"),
        role,
        kind,
    }
}

async fn dispatch(State(state): State<Arc<ApiState>>, req: Request<Body>) -> Response<Body> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let response = match drive(&state, req).await {
        Ok(resp) => resp,
        Err(err) => {
            let (status, body) = map_err(err);
            json_response(status, &body, state.tls, None)
        }
    };
    let status = response.status().as_u16();
    ACCESS
        .lock()
        .expect("log")
        .push(format!("{method} {path} {status}"));
    response
}

async fn drive(state: &ApiState, req: Request<Body>) -> Result<Response<Body>, BrokerError> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = query_map(req.uri().query().unwrap_or(""))?;
    let (parts, body) = if matches!(method, Method::GET | Method::POST) {
        read_body(req).await?
    } else {
        let (parts, _) = req.into_parts();
        (parts, json!({}))
    };
    finish(state, &method, &path, &parts.headers, &query, &body).await
}

fn bearer_from(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let rest = value.strip_prefix("Bearer ")?;
    let token = rest.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

async fn read_body(req: Request<Body>) -> Result<(axum::http::request::Parts, Value), BrokerError> {
    let (parts, body) = req.into_parts();
    if parts.method != Method::POST {
        return Ok((parts, json!({})));
    }
    let Some(raw) = parts.headers.get(header::CONTENT_LENGTH) else {
        return Ok((parts, json!({})));
    };
    let text = raw
        .to_str()
        .map_err(|_| BrokerError::bad("invalid Content-Length"))?;
    let length: i64 = text
        .parse()
        .map_err(|_| BrokerError::bad("invalid Content-Length"))?;
    if length < 0 {
        return Err(BrokerError::bad("invalid Content-Length"));
    }
    if length > MAX_BODY_BYTES as i64 {
        return Err(BrokerError::PayloadTooLarge);
    }
    if length == 0 {
        return Ok((parts, json!({})));
    }
    let bytes = axum::body::to_bytes(body, length as usize)
        .await
        .map_err(|_| BrokerError::bad("body must be valid JSON"))?;
    let data: Value =
        serde_json::from_slice(&bytes).map_err(|_| BrokerError::bad("body must be valid JSON"))?;
    if !data.is_object() {
        return Err(BrokerError::bad("body must be a JSON object"));
    }
    Ok((parts, data))
}

fn query_map(query: &str) -> Result<HashMap<String, String>, BrokerError> {
    if query.is_empty() {
        return Ok(HashMap::new());
    }
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.len() > 50 {
        return Err(BrokerError::bad("invalid request"));
    }
    let mut map = HashMap::new();
    for (k, v) in pairs {
        map.insert(k, v);
    }
    Ok(map)
}

fn content_len(headers: &HeaderMap) -> Option<i64> {
    headers
        .get(header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse()
        .ok()
}

fn map_err(err: BrokerError) -> (u16, Value) {
    match err {
        BrokerError::PayloadTooLarge => (413, json!({"error": "request body too large"})),
        BrokerError::Forbidden(m) => (
            403,
            json!({"error": if m.is_empty() { "forbidden".to_string() } else { m }}),
        ),
        BrokerError::NotFound(m) => (
            404,
            json!({"error": if m.is_empty() { "not found".to_string() } else { m }}),
        ),
        BrokerError::Conflict => (409, json!({"error": "conflict with existing data"})),
        BrokerError::BadRequest(m) => (400, json!({"error": m})),
        BrokerError::Msg(m) => (400, json!({"error": m})),
        BrokerError::Internal => (500, json!({"error": "internal server error"})),
    }
}

pub fn json_response(
    status: u16,
    body: &Value,
    tls: bool,
    extra: Option<HeaderMap>,
) -> Response<Body> {
    let raw = util::py_dumps(body).into_bytes();
    let mut builder = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR));
    let headers = builder.headers_mut().expect("headers");
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&raw.len().to_string()).unwrap_or(HeaderValue::from_static("0")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if tls {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    if let Some(extra) = extra {
        for (k, v) in extra.iter() {
            headers.insert(k, v.clone());
        }
    }
    builder.body(Body::from(raw)).unwrap_or_else(|_| {
        Response::builder()
            .status(500)
            .body(Body::from(r#"{"error": "internal server error"}"#))
            .expect("response")
    })
}

pub async fn call_route(
    broker: &IdentityBroker,
    principal: &Principal,
    kind: &str,
    params: &HashMap<String, String>,
    query: &HashMap<String, String>,
    body: &Value,
) -> Result<(u16, Value), BrokerError> {
    let obj = body.as_object();
    match kind {
        "create" => {
            principal.require("write")?;
            let demo = demographics_create(body);
            let (status, value) = (
                201,
                broker
                    .add_person(
                        &demo,
                        &principal.actor,
                        obj.and_then(|m| m.get("system_id")),
                        obj.and_then(|m| m.get("record_id")),
                    )
                    .await?,
            );
            Ok((status, value))
        }
        "get" => {
            principal.require("read")?;
            Ok((
                200,
                broker.get_person(cpid(params)?, &principal.actor).await?,
            ))
        }
        "alias" => {
            principal.require("write")?;
            let demo = obj
                .and_then(|m| m.get("demographics"))
                .cloned()
                .unwrap_or_else(|| body.clone());
            Ok((
                201,
                broker
                    .add_alias(cpid(params)?, &demo, &principal.actor)
                    .await?,
            ))
        }
        "link" => {
            principal.require("write")?;
            Ok((
                201,
                broker
                    .link_external_id(
                        cpid(params)?,
                        obj.and_then(|m| m.get("system_id")).unwrap_or(&Value::Null),
                        obj.and_then(|m| m.get("record_id")).unwrap_or(&Value::Null),
                        &principal.actor,
                    )
                    .await?,
            ))
        }
        "lookup" => {
            principal.require("read")?;
            Ok((
                200,
                broker
                    .lookup_external(
                        obj.and_then(|m| m.get("system_id")).unwrap_or(&Value::Null),
                        obj.and_then(|m| m.get("record_id")).unwrap_or(&Value::Null),
                        &principal.actor,
                    )
                    .await?,
            ))
        }
        "search" => {
            principal.require("read")?;
            let demo = obj
                .and_then(|m| m.get("demographics"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            let limit = obj
                .and_then(|m| m.get("limit"))
                .cloned()
                .unwrap_or(json!(20));
            let cutoff = obj
                .and_then(|m| m.get("cutoff"))
                .cloned()
                .unwrap_or(json!(0));
            let inactive = parse_bool(
                obj.and_then(|m| m.get("include_inactive"))
                    .unwrap_or(&json!(false)),
                "include_inactive",
            )?;
            let hits = broker
                .search(&demo, &principal.actor, &limit, &cutoff, inactive)
                .await?;
            Ok((200, Value::Array(hits)))
        }
        "merge" => {
            principal.require("admin")?;
            let source = parse_int(
                obj.and_then(|m| m.get("source_cpid"))
                    .unwrap_or(&Value::Null),
                "source_cpid",
                Some(1),
                None,
            )?;
            let target = parse_int(
                obj.and_then(|m| m.get("target_cpid"))
                    .unwrap_or(&Value::Null),
                "target_cpid",
                Some(1),
                None,
            )?;
            Ok((200, broker.merge(source, target, &principal.actor).await?))
        }
        "unmerge" => {
            principal.require("admin")?;
            let id = parse_int(
                obj.and_then(|m| m.get("merge_id")).unwrap_or(&Value::Null),
                "merge_id",
                Some(1),
                None,
            )?;
            Ok((200, broker.unmerge(id, &principal.actor).await?))
        }
        "review" => {
            principal.require("write")?;
            let cpid = parse_int(
                obj.and_then(|m| m.get("cpid")).unwrap_or(&Value::Null),
                "cpid",
                Some(1),
                None,
            )?;
            Ok((
                200,
                broker
                    .review(
                        cpid,
                        obj.and_then(|m| m.get("state")).unwrap_or(&Value::Null),
                        obj.and_then(|m| m.get("comments")).unwrap_or(&json!("")),
                        &principal.actor,
                    )
                    .await?,
            ))
        }
        "reviews" => {
            principal.require("read")?;
            let state = query.get("state").map(|s| s.as_str()).unwrap_or("pending");
            let limit = query
                .get("limit")
                .map(|s| Value::String(s.clone()))
                .unwrap_or(json!("100"));
            let limit = parse_int(&limit, "limit", Some(1), Some(500))?;
            Ok((
                200,
                Value::Array(broker.list_reviews(state, &principal.actor, limit).await?),
            ))
        }
        "audit" => {
            principal.require("admin")?;
            let entity_type = query.get("entity_type").filter(|s| !s.is_empty()).cloned();
            let entity_id = query.get("entity_id").filter(|s| !s.is_empty()).cloned();
            if entity_id.is_some() && entity_type.is_none() {
                return Err(BrokerError::bad("entity_id requires entity_type"));
            }
            let limit = query
                .get("limit")
                .map(|s| Value::String(s.clone()))
                .unwrap_or(json!("100"));
            let limit = parse_int(&limit, "limit", Some(1), Some(1000))?;
            Ok((
                200,
                Value::Array(
                    broker
                        .audit_events(entity_type.as_deref(), entity_id.as_deref(), limit)
                        .await?,
                ),
            ))
        }
        _ => Ok((404, json!({"error": "route not found"}))),
    }
}

fn demographics_create(body: &Value) -> Value {
    let Some(obj) = body.as_object() else {
        return body.clone();
    };
    if obj.contains_key("demographics") {
        obj.get("demographics").cloned().unwrap_or(Value::Null)
    } else {
        let mut m = serde_json::Map::new();
        for (k, v) in obj {
            if k != "system_id" && k != "record_id" {
                m.insert(k.clone(), v.clone());
            }
        }
        Value::Object(m)
    }
}

fn cpid(params: &HashMap<String, String>) -> Result<i64, BrokerError> {
    let raw = params.get("cpid").cloned().unwrap_or_default();
    parse_int(&Value::String(raw), "cpid", Some(1), None)
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Create => "create",
        Kind::Get => "get",
        Kind::Alias => "alias",
        Kind::Link => "link",
        Kind::Lookup => "lookup",
        Kind::Search => "search",
        Kind::Merge => "merge",
        Kind::Unmerge => "unmerge",
        Kind::Review => "review",
        Kind::Reviews => "reviews",
        Kind::Audit => "audit",
    }
}

/// Finish the request after authentication. Split out so `handle` stays readable.
async fn finish(
    state: &ApiState,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    query: &HashMap<String, String>,
    body: &Value,
) -> Result<Response<Body>, BrokerError> {
    if *method == Method::GET && path == "/health" {
        return Ok(json_response(
            200,
            &json!({"status": "ok"}),
            state.tls,
            None,
        ));
    }
    if !matches!(*method, Method::GET | Method::POST) {
        return Ok(json_response(
            405,
            &json!({"error": "method not allowed"}),
            state.tls,
            None,
        ));
    }
    let table = routes();
    let candidates: Vec<&RouteDef> = table.iter().filter(|r| r.pattern.is_match(path)).collect();
    if candidates.is_empty() {
        return Ok(json_response(
            404,
            &json!({"error": "route not found"}),
            state.tls,
            None,
        ));
    }
    let method_name = method.as_str();
    let Some(matched) = candidates.iter().copied().find(|r| r.method == method_name) else {
        let mut allow: Vec<&str> = candidates.iter().map(|r| r.method).collect();
        allow.sort();
        allow.dedup();
        let mut extra = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(&allow.join(", ")) {
            extra.insert(header::ALLOW, v);
        }
        return Ok(json_response(
            405,
            &json!({"error": "method not allowed"}),
            state.tls,
            Some(extra),
        ));
    };
    let Some(token) = bearer_from(headers) else {
        let mut extra = HeaderMap::new();
        extra.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return Ok(json_response(
            401,
            &json!({"error": "unauthorized"}),
            state.tls,
            Some(extra),
        ));
    };
    let Some(principal) = state.broker.authenticate(&token).await? else {
        let mut extra = HeaderMap::new();
        extra.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return Ok(json_response(
            401,
            &json!({"error": "unauthorized"}),
            state.tls,
            Some(extra),
        ));
    };
    let mut params = HashMap::new();
    if let Some(caps) = matched.pattern.captures(path) {
        if let Some(m) = caps.name("cpid") {
            params.insert("cpid".to_string(), m.as_str().to_string());
        }
    }
    principal.require(matched.role)?;
    let (status, value) = call_route(
        &state.broker,
        &principal,
        kind_name(matched.kind),
        &params,
        query,
        body,
    )
    .await?;
    Ok(json_response(status, &value, state.tls, None))
}

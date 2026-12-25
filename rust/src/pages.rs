// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use regex::Regex;
use serde_json::{json, Value};

use crate::broker::{IdentityBroker, REVIEW_STATES, WEIGHTS};
use crate::error::BrokerError;
use crate::html::{self, Markup, Slot};
use crate::util::{self, norm};
use crate::webui::{
    standard_sessions, AuthFn, Page, PageCtx, PageError, PageFn, PageOut, RevalFn, UiApp, UiUser,
};

const STATE_LABELS: &[(&str, &str)] = &[
    ("pending", "Pending"),
    ("accepted", "Accepted"),
    ("rejected", "Rejected"),
    ("resolved", "Resolved"),
];

const FIELD_LABELS: &[(&str, &str)] = &[
    ("first_name", "First name"),
    ("middle_name", "Middle name"),
    ("last_name", "Last name"),
    ("suffix", "Suffix"),
    ("sex", "Sex"),
    ("birth_month", "Birth month"),
    ("birth_day", "Birth day"),
    ("birth_year", "Birth year"),
    ("house_number", "House number"),
    ("street_name", "Street"),
    ("city", "City"),
    ("state", "State"),
    ("zip_code", "ZIP code"),
];

pub fn identity_app(broker: IdentityBroker) -> Arc<UiApp> {
    let auth_broker = broker.clone();
    let authenticate: AuthFn = Arc::new(move |token| {
        let broker = auth_broker.clone();
        Box::pin(async move {
            match broker.authenticate(&token).await.ok().flatten() {
                Some(p) => Some(UiUser {
                    actor: p.actor,
                    role: p.role,
                    token_id: Some(p.token_id),
                }),
                None => None,
            }
        })
    });
    let re_broker = broker.clone();
    let revalidate: RevalFn = Arc::new(move |user| {
        let broker = re_broker.clone();
        Box::pin(async move {
            let Some(id) = user.token_id else {
                return false;
            };
            broker.token_active(id, &user.role).await.unwrap_or(false)
        })
    });
    let b = broker.clone();
    let home = handler(move |ctx| {
        let broker = b.clone();
        Box::pin(async move { home_page(&broker, &ctx).await })
    });
    let b = broker.clone();
    let queue = handler(move |ctx| {
        let broker = b.clone();
        Box::pin(async move { queue_page(&broker, &ctx).await })
    });
    let b = broker.clone();
    let flag = handler(move |ctx| {
        let broker = b.clone();
        Box::pin(async move { flag_action(&broker, &ctx).await })
    });
    let b = broker.clone();
    let compare = handler(move |ctx| {
        let broker = b.clone();
        Box::pin(async move { compare_page(&broker, &ctx).await })
    });
    let b = broker.clone();
    let decide = handler(move |ctx| {
        let broker = b.clone();
        Box::pin(async move { decide_action(&broker, &ctx).await })
    });
    let b = broker.clone();
    let merge = handler(move |ctx| {
        let broker = b.clone();
        Box::pin(async move { merge_action(&broker, &ctx).await })
    });
    let b = broker;
    let audit = handler(move |ctx| {
        let broker = b.clone();
        Box::pin(async move { audit_page(&broker, &ctx).await })
    });
    let cp = r"(?P<cpid>[0-9]{1,12})";
    let mut hosts = crate::webui::loopback_hosts();
    hosts.insert("127.0.0.1".into());
    Arc::new(UiApp {
        title: "Aliastry".into(),
        banner: "Synthetic data only. Research and non-clinical use only.".into(),
        login_help:
            "Sign in with the API access token your operator created with 'aliastry create-token'."
                .into(),
        nav: vec![
            ("/", "Overview", "read"),
            ("/queue", "Review queue", "read"),
            ("/audit", "Audit trail", "admin"),
        ],
        pages: vec![
            mk("GET", r"^/$", "read", "home", home),
            mk("GET", r"^/queue$", "read", "queue", queue),
            mk("POST", r"^/queue/flag$", "write", "queue.flag", flag),
            mk(
                "GET",
                &format!(r"^/queue/{cp}$"),
                "read",
                "queue.compare",
                compare,
            ),
            mk(
                "POST",
                &format!(r"^/queue/{cp}/decision$"),
                "write",
                "queue.decide",
                decide,
            ),
            mk(
                "POST",
                &format!(r"^/queue/{cp}/merge$"),
                "admin",
                "queue.merge",
                merge,
            ),
            mk("GET", r"^/audit$", "admin", "audit", audit),
        ],
        stylesheet: String::new(),
        allowed_hosts: std::sync::Mutex::new(hosts),
        sessions: standard_sessions(),
        limiter: crate::webui::RateLimiter::new(
            crate::webui::LOGIN_ATTEMPTS_PER_MINUTE,
            Arc::new(default_clock()),
        ),
        tls: std::sync::atomic::AtomicBool::new(false),
        authenticate,
        revalidate,
    })
}

fn default_clock() -> impl Fn() -> f64 + Send + Sync {
    let start = std::time::Instant::now();
    move || start.elapsed().as_secs_f64()
}

fn handler<F>(f: F) -> PageFn
where
    F: Fn(PageCtx) -> crate::webui::BoxFut<Result<PageOut, PageError>> + Send + Sync + 'static,
{
    Arc::new(f)
}

fn mk(
    method: &'static str,
    pattern: &str,
    role: &'static str,
    name: &'static str,
    func: PageFn,
) -> Page {
    Page {
        method,
        pattern: Regex::new(pattern).expect("page"),
        role,
        name,
        func,
    }
}

fn map_err(err: BrokerError) -> PageError {
    match err {
        BrokerError::BadRequest(m) => PageError::BadRequest(m),
        BrokerError::NotFound(_) => PageError::NotFound,
        BrokerError::Forbidden(_) => PageError::Forbidden,
        BrokerError::Conflict => PageError::Conflict,
        _ => PageError::Internal,
    }
}

async fn home_page(broker: &IdentityBroker, ctx: &PageCtx) -> Result<PageOut, PageError> {
    let mut stats = Vec::new();
    for (state, label) in STATE_LABELS {
        let rows = broker
            .list_reviews(state, &ctx.user.actor, 500)
            .await
            .map_err(map_err)?;
        let link = html::link("/queue", "View", &[("state", (*state).to_string())])
            .map_err(PageError::BadRequest)?;
        stats.push(
            html::render(
                "<div class=\"stat\"><span class=\"value\">{n}</span><span class=\"label\">{label}</span> {go}</div>",
                &[
                    ("n", Slot::Text(rows.len().to_string())),
                    ("label", Slot::Text((*label).into())),
                    ("go", Slot::Html(link)),
                ],
            )
            .map_err(PageError::BadRequest)?,
        );
    }
    let intro = html::render(
        "<p>Records flagged as possible duplicates wait in the review queue. Open one to compare it side by side with its strongest candidate, then accept, reject or (administrators) merge it. Every decision needs a written reason and an explicit confirmation, and is written to the audit trail.</p><div class=\"stats\">{stats}</div>",
        &[("stats", Slot::Html(html::join(&stats)))],
    )
    .map_err(PageError::BadRequest)?;
    Ok(PageOut::Html("Clerk review queue".into(), intro))
}

async fn queue_page(broker: &IdentityBroker, ctx: &PageCtx) -> Result<PageOut, PageError> {
    let state = ctx
        .query
        .get("state")
        .map(|s| s.as_str())
        .unwrap_or("pending");
    if !REVIEW_STATES.contains(&state) {
        return Err(PageError::Ui(400, "Unknown queue state.".into()));
    }
    let rows = broker
        .list_reviews(state, &ctx.user.actor, 200)
        .await
        .map_err(map_err)?;
    let label = STATE_LABELS
        .iter()
        .find(|(k, _)| *k == state)
        .map(|(_, v)| *v)
        .unwrap_or(state);
    let filt = html::get_form(
        "/queue",
        &html::select("state", "Queue state", STATE_LABELS, state),
        "Show",
    );
    let mut body_rows = Vec::new();
    for row in &rows {
        let cpid = row["cpid"].as_i64().unwrap_or(0);
        let link =
            html::link(&format!("/queue/{cpid}"), "Review", &[]).map_err(PageError::BadRequest)?;
        body_rows.push(vec![
            Slot::Text(cpid.to_string()),
            Slot::Text(
                STATE_LABELS
                    .iter()
                    .find(|(k, _)| *k == row["state"].as_str().unwrap_or(""))
                    .map(|(_, v)| *v)
                    .unwrap_or(state)
                    .into(),
            ),
            Slot::Text(html::when(row["updated_at"].as_str())),
            Slot::Text(row["updated_by"].as_str().unwrap_or("").into()),
            Slot::Text(row["comments"].as_str().unwrap_or("").into()),
            Slot::Html(link),
        ]);
    }
    let table = html::table(
        &[
            "CPID",
            "State",
            "Last updated",
            "By",
            "Reason / comments",
            "",
        ],
        &body_rows,
        &format!("{label} items ({})", rows.len()),
    );
    let flag = if ctx.user.has("write") {
        let inner = Markup::new(format!(
            "{}{}",
            html::text_input("cpid", "CPID", "number", true, 12),
            html::text_input("comments", "Why does it need review?", "text", false, 2000)
        ));
        html::render(
            "<fieldset><legend>Flag a record for review</legend>{form}</fieldset>",
            &[(
                "form",
                Slot::Html(html::post_form(
                    "/queue/flag",
                    &ctx.csrf,
                    &inner,
                    "Add to queue",
                    "secondary",
                    false,
                )),
            )],
        )
        .unwrap_or(Markup::empty())
    } else {
        Markup::empty()
    };
    let body = html::render(
        "<div class=\"toolbar\">{filt}</div>{body}{flag}",
        &[
            ("filt", Slot::Html(filt)),
            ("body", Slot::Html(table)),
            ("flag", Slot::Html(flag)),
        ],
    )
    .map_err(PageError::BadRequest)?;
    Ok(PageOut::Html("Review queue".into(), body))
}

async fn compare_page(broker: &IdentityBroker, ctx: &PageCtx) -> Result<PageOut, PageError> {
    let cpid = cpid_of(ctx)?;
    let person = broker
        .get_person(cpid, &ctx.user.actor)
        .await
        .map_err(map_err)?;
    let mut review = None;
    // CPython frozenset order with PYTHONHASHSEED=0. The page reads every queue
    // state; the product result does not depend on this order, the audit trail does.
    for state in ["rejected", "pending", "resolved", "accepted"] {
        let rows = broker
            .list_reviews(state, &ctx.user.actor, 500)
            .await
            .map_err(map_err)?;
        if let Some(found) = rows.into_iter().find(|r| r["cpid"].as_i64() == Some(cpid)) {
            review = Some(found);
            break;
        }
    }
    let mut group = HashSet::new();
    group.insert(cpid);
    if let Some(p) = person["primary_cpid"].as_i64() {
        group.insert(p);
    }
    if let Some(aliases) = person["identity_group"].as_array() {
        for alias in aliases {
            if let Some(id) = alias["cpid"].as_i64() {
                group.insert(id);
            }
        }
    }
    let mut probe = serde_json::Map::new();
    for (key, _) in WEIGHTS {
        if *key == "ssn" {
            continue;
        }
        if let Some(text) = person.get(*key).and_then(|v| v.as_str()) {
            if !text.is_empty() {
                probe.insert((*key).to_string(), json!(text));
            }
        }
    }
    let mut candidates = Vec::new();
    if probe.contains_key("last_name") || probe.contains_key("birth_year") {
        let hits = broker
            .search(
                &Value::Object(probe),
                &ctx.user.actor,
                &json!(10),
                &json!(0),
                false,
            )
            .await
            .map_err(map_err)?;
        candidates = hits
            .into_iter()
            .filter(|c| {
                let id = c["cpid"].as_i64().unwrap_or(0);
                let primary = c["primary_cpid"].as_i64().unwrap_or(0);
                !group.contains(&id) && !group.contains(&primary)
            })
            .collect();
    }
    let chosen = if let Some(with) = ctx.query.get("with") {
        let wanted = with
            .parse::<i64>()
            .map_err(|_| PageError::BadRequest("with must be an integer".into()))?;
        if wanted < 1 {
            return Err(PageError::BadRequest("with must be >= 1".into()));
        }
        match candidates
            .iter()
            .find(|c| c["cpid"].as_i64() == Some(wanted))
        {
            Some(c) => Some(c.clone()),
            None => {
                return Err(PageError::Ui(
                    404,
                    "That candidate is not among the current matches for this record.".into(),
                ))
            }
        }
    } else {
        candidates.first().cloned()
    };
    let mut parts = Vec::new();
    let queue_state = review
        .as_ref()
        .and_then(|r| r["state"].as_str())
        .unwrap_or("");
    let queue_label = if review.is_some() {
        STATE_LABELS
            .iter()
            .find(|(k, _)| *k == queue_state)
            .map(|(_, v)| *v)
            .unwrap_or("-")
            .to_string()
    } else {
        "Not queued".into()
    };
    let reason = review
        .as_ref()
        .and_then(|r| r["comments"].as_str())
        .unwrap_or("")
        .to_string();
    let external = person["external_ids"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .map(|e| {
                    format!(
                        "{}:{}",
                        e["system_id"].as_str().unwrap_or(""),
                        e["record_id"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "none".into());
    parts.push(html::definition_list(&[
        ("CPID", cpid.to_string()),
        (
            "Record status",
            person["status"].as_str().unwrap_or("").into(),
        ),
        ("Queue state", queue_label),
        ("Last reason", reason),
        ("External IDs", external),
    ]));
    if !candidates.is_empty() {
        let mut rows = Vec::new();
        for c in &candidates {
            let id = c["cpid"].as_i64().unwrap_or(0);
            let name = format!(
                "{} {}",
                c["first_name"].as_str().unwrap_or(""),
                c["last_name"].as_str().unwrap_or("")
            );
            let conf = c["confidence"].as_f64().unwrap_or(0.0);
            let link = html::link(
                &format!("/queue/{cpid}"),
                "Compare",
                &[("with", id.to_string())],
            )
            .map_err(PageError::BadRequest)?;
            rows.push(vec![
                Slot::Text(id.to_string()),
                Slot::Text(name),
                Slot::Text(c["birth_year"].as_str().unwrap_or("").into()),
                Slot::Text(util::py_percent(conf, 1)),
                Slot::Html(link),
            ]);
        }
        parts.push(html::table(
            &["Candidate CPID", "Name", "Birth year", "Confidence", ""],
            &rows,
            "Candidate matches (blocked search, same scoring as the API)",
        ));
    }
    if let Some(chosen) = &chosen {
        let mut rows = Vec::new();
        for (field, label) in FIELD_LABELS {
            let (css, ev_label, detail) = evidence(field, person.get(*field), chosen.get(*field));
            rows.push(
                html::render(
                    "<tr class=\"{css}\"><th scope=\"row\">{name}</th><td>{a}</td><td>{b}</td><td>{label} <span class=\"muted\">({detail})</span></td></tr>",
                    &[
                        ("css", Slot::Text(css)),
                        ("name", Slot::Text((*label).into())),
                        ("a", Slot::Text(text_of(person.get(*field)))),
                        ("b", Slot::Text(text_of(chosen.get(*field)))),
                        ("label", Slot::Text(ev_label)),
                        ("detail", Slot::Text(detail)),
                    ],
                )
                .map_err(PageError::BadRequest)?,
            );
        }
        let left = person["ssn_masked"].as_str().unwrap_or("");
        let right = chosen["ssn_masked"].as_str().unwrap_or("");
        let same = !left.is_empty() && left == right;
        rows.push(
            html::render(
                "<tr class=\"{css}\"><th scope=\"row\">SSN (masked)</th><td>{a}</td><td>{b}</td><td>{label} <span class=\"muted\">(last four digits only; full SSNs are tokenized and never shown)</span></td></tr>",
                &[
                    ("css", Slot::Text(if same { "partial".into() } else { String::new() })),
                    ("a", Slot::Text(if left.is_empty() { "none".into() } else { left.into() })),
                    ("b", Slot::Text(if right.is_empty() { "none".into() } else { right.into() })),
                    ("label", Slot::Text(if same { "Last four equal".into() } else { "Not comparable / different".into() })),
                ],
            )
            .map_err(PageError::BadRequest)?,
        );
        let conf = chosen["confidence"].as_f64().unwrap_or(0.0);
        parts.push(
            html::render(
                "<h2>Side-by-side comparison</h2><p>Overall confidence <strong>{conf}</strong>. Green = match, amber = similar, red = different. Weights are the broker's scoring weights.</p><div class=\"table-wrap\"><table><caption>Record {a} versus candidate {b}</caption><thead><tr><th scope=\"col\">Field</th><th scope=\"col\">Record {a}</th><th scope=\"col\">Candidate {b}</th><th scope=\"col\">Field-level evidence</th></tr></thead><tbody>{rows}</tbody></table></div>",
                &[
                    ("conf", Slot::Text(util::py_percent(conf, 1))),
                    ("a", Slot::Text(cpid.to_string())),
                    ("b", Slot::Text(chosen["cpid"].as_i64().unwrap_or(0).to_string())),
                    ("rows", Slot::Html(html::join(&rows))),
                ],
            )
            .map_err(PageError::BadRequest)?,
        );
    } else {
        parts.push(
            html::render(
                "<p class=\"alert info\">No candidate matches were found for this record.</p>",
                &[],
            )
            .map_err(PageError::BadRequest)?,
        );
    }
    parts.push(actions(ctx, cpid, chosen.as_ref()));
    parts.push(audit_block(broker, ctx, cpid).await?);
    Ok(PageOut::Html(
        format!("Review record {cpid}"),
        html::join(&parts),
    ))
}

fn actions(ctx: &PageCtx, cpid: i64, chosen: Option<&Value>) -> Markup {
    if !ctx.user.has("write") {
        return html::render(
            "<p class=\"alert info\">Your role is read-only: you can view the queue but not decide.</p>",
            &[],
        )
        .unwrap_or(Markup::empty());
    }
    let decision = html::select(
        "decision",
        "Decision",
        &[
            (
                "accepted",
                "Accept: this record is a valid, distinct identity",
            ),
            (
                "rejected",
                "Reject: the flag was wrong or the record is invalid",
            ),
        ],
        "",
    );
    let mut out = vec![html::render(
        "<fieldset><legend>Decision</legend>{f}</fieldset>",
        &[(
            "f",
            Slot::Html(html::post_form(
                &format!("/queue/{cpid}/decision"),
                &ctx.csrf,
                &decision,
                "Record decision",
                "",
                true,
            )),
        )],
    )
    .unwrap_or(Markup::empty())];
    if let Some(chosen) = chosen {
        if ctx.user.has("admin") {
            let target = chosen["cpid"].as_i64().unwrap_or(0);
            let hidden = html::hidden("target", &target.to_string());
            out.push(
                html::render(
                    "<fieldset><legend>Merge (administrators)</legend><p>Merges record {a} into the identity of candidate {b}. A merge can be undone with the API's unmerge.</p>{f}</fieldset>",
                    &[
                        ("a", Slot::Text(cpid.to_string())),
                        ("b", Slot::Text(target.to_string())),
                        (
                            "f",
                            Slot::Html(html::post_form(
                                &format!("/queue/{cpid}/merge"),
                                &ctx.csrf,
                                &hidden,
                                "Merge records",
                                "danger",
                                true,
                            )),
                        ),
                    ],
                )
                .unwrap_or(Markup::empty()),
            );
        }
    }
    html::join(&out)
}

async fn audit_block(
    broker: &IdentityBroker,
    ctx: &PageCtx,
    cpid: i64,
) -> Result<Markup, PageError> {
    if !ctx.user.has("admin") {
        return html::render(
            "<h2>Audit trail</h2><p class=\"muted\">The audit trail is visible to administrators.</p>",
            &[],
        )
        .map_err(PageError::BadRequest);
    }
    let events = broker
        .audit_events(Some("person"), Some(&cpid.to_string()), 50)
        .await
        .map_err(map_err)?;
    let rows = event_rows(&events);
    let table = html::table(&["When (UTC)", "Actor", "Action", "Details"], &rows, "");
    html::render("<h2>Audit trail</h2>{t}", &[("t", Slot::Html(table))])
        .map_err(PageError::BadRequest)
}

fn event_rows(events: &[Value]) -> Vec<Vec<Slot>> {
    events
        .iter()
        .map(|e| {
            let details = e["details"]
                .as_object()
                .map(|m| {
                    let mut pairs: Vec<_> = m.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    pairs.sort();
                    pairs.join(", ")
                })
                .unwrap_or_default();
            vec![
                Slot::Text(html::when(e["created_at"].as_str())),
                Slot::Text(e["actor"].as_str().unwrap_or("").into()),
                Slot::Text(e["action"].as_str().unwrap_or("").into()),
                Slot::Text(details),
            ]
        })
        .collect()
}

async fn decide_action(broker: &IdentityBroker, ctx: &PageCtx) -> Result<PageOut, PageError> {
    let cpid = cpid_of(ctx)?;
    let decision = ctx.form.get("decision").map(String::as_str).unwrap_or("");
    if decision != "accepted" && decision != "rejected" {
        return Err(PageError::Ui(400, "Choose accept or reject.".into()));
    }
    let reason = crate::webui::require_confirmation(&ctx.form)?;
    broker
        .review(cpid, &json!(decision), &json!(reason), &ctx.user.actor)
        .await
        .map_err(map_err)?;
    ctx.flash(&format!("Record {cpid} marked {decision}."));
    Ok(PageOut::Redirect(format!("/queue/{cpid}")))
}

async fn merge_action(broker: &IdentityBroker, ctx: &PageCtx) -> Result<PageOut, PageError> {
    let cpid = cpid_of(ctx)?;
    let target = ctx
        .form
        .get("target")
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|n| *n >= 1)
        .ok_or_else(|| PageError::BadRequest("target must be an integer".into()))?;
    let reason = crate::webui::require_confirmation(&ctx.form)?;
    let result = broker
        .merge(cpid, target, &ctx.user.actor)
        .await
        .map_err(map_err)?;
    let comment = format!(
        "Merged into identity {} (merge {}): {reason}",
        result["target_root"].as_i64().unwrap_or(0),
        result["merge_id"].as_i64().unwrap_or(0)
    );
    broker
        .review(cpid, &json!("resolved"), &json!(comment), &ctx.user.actor)
        .await
        .map_err(map_err)?;
    ctx.flash(&format!(
        "Record {cpid} merged (merge id {}).",
        result["merge_id"].as_i64().unwrap_or(0)
    ));
    Ok(PageOut::Redirect(format!("/queue/{cpid}")))
}

async fn flag_action(broker: &IdentityBroker, ctx: &PageCtx) -> Result<PageOut, PageError> {
    let cpid = ctx
        .form
        .get("cpid")
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|n| *n >= 1)
        .ok_or_else(|| PageError::BadRequest("cpid must be an integer".into()))?;
    let comments = ctx.form.get("comments").cloned().unwrap_or_default();
    broker
        .review(cpid, &json!("pending"), &json!(comments), &ctx.user.actor)
        .await
        .map_err(map_err)?;
    ctx.flash(&format!("Record {cpid} added to the review queue."));
    Ok(PageOut::Redirect("/queue".into()))
}

async fn audit_page(broker: &IdentityBroker, _ctx: &PageCtx) -> Result<PageOut, PageError> {
    let events = broker
        .audit_events(None, None, 200)
        .await
        .map_err(map_err)?;
    let rows = events
        .iter()
        .map(|e| {
            let details = e["details"]
                .as_object()
                .map(|m| {
                    let mut pairs: Vec<_> = m.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    pairs.sort();
                    pairs.join(", ")
                })
                .unwrap_or_default();
            vec![
                Slot::Text(e["event_id"].as_i64().unwrap_or(0).to_string()),
                Slot::Text(html::when(e["created_at"].as_str())),
                Slot::Text(e["actor"].as_str().unwrap_or("").into()),
                Slot::Text(e["action"].as_str().unwrap_or("").into()),
                Slot::Text(format!(
                    "{} {}",
                    e["entity_type"].as_str().unwrap_or(""),
                    e["entity_id"].as_str().unwrap_or("")
                )),
                Slot::Text(details),
            ]
        })
        .collect::<Vec<_>>();
    let table = html::table(
        &[
            "Event",
            "When (UTC)",
            "Actor",
            "Action",
            "Entity",
            "Details",
        ],
        &rows,
        "Most recent 200 events (field names only; no demographic values are logged)",
    );
    Ok(PageOut::Html("Audit trail".into(), table))
}

fn cpid_of(ctx: &PageCtx) -> Result<i64, PageError> {
    let raw = ctx.params.get("cpid").cloned().unwrap_or_default();
    let n: i64 = raw
        .parse()
        .map_err(|_| PageError::BadRequest("cpid must be an integer".into()))?;
    if n < 1 {
        return Err(PageError::BadRequest("cpid must be >= 1".into()));
    }
    Ok(n)
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn evidence(field: &str, left: Option<&Value>, right: Option<&Value>) -> (String, String, String) {
    let weight = WEIGHTS.iter().find(|(k, _)| *k == field).map(|(_, w)| *w);
    let wtxt = match weight {
        Some(w) => format!("weight {}", util::fmt_weight(w)),
        None => "not scored".into(),
    };
    let l = text_of(left);
    let r = text_of(right);
    if l.is_empty() || r.is_empty() {
        return (String::new(), "Missing".into(), wtxt);
    }
    let a = norm(&l);
    let b = norm(&r);
    if a == b {
        return ("match".into(), "Match".into(), wtxt);
    }
    let ratio = util::sequence_ratio(&a, &b);
    if ratio >= 0.75 {
        (
            "partial".into(),
            format!("Similar ({})", util::py_percent(ratio, 0)),
            wtxt,
        )
    } else {
        (
            "mismatch".into(),
            format!("Different ({})", util::py_percent(ratio, 0)),
            wtxt,
        )
    }
}

/// Suppress unused import if HashMap is only used indirectly.
#[allow(dead_code)]
fn _keep(map: HashMap<String, String>) -> usize {
    map.len()
}

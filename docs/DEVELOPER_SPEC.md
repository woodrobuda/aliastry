# Aliastry developer specification

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0.

## 1. Architecture

`aliastry.api.Handler` (shared `core.JSONHandler`) → `aliastry.service.IdentityBroker`
(shared `core.SQLiteStore`) → SQLite. `ssn.SSNTokenizer` performs all SSN handling. `core.py` is
byte-identical across clinquiry, aliastry, casendex and visittray.

| Module | Responsibility |
|---|---|
| `core.py` | connections, tokens, audit (sensitive-key scrub), parsers, JSON handler, TLS server, common CLI |
| `ssn.py` | SSN validation, HMAC-SHA256 tokenization, masking |
| `service.py` | people, aliases, external IDs, blocked search, merge/unmerge, review, legacy migration |
| `api.py` | route table |
| `cli.py` | CLI, SSN key loading |

## 2. Data model

| Table | Columns |
|---|---|
| `demographics` | `cpid` PK, `primary_cpid`, name parts, `sex`, `birth_month/day/year`, address parts, `ssn_token` (hex HMAC), `ssn_last4`, `last_initial` (blocking key), `status` (`active`/`inactive`/`deleted`/`merged`), `created_at` |
| `external_ids` | (`system_id`, `record_id`) PK → `cpid` (identity root) |
| `review_queue` | `cpid` PK, `state`, `comments`, `updated_at`, `updated_by` |
| `merge_history` | `merge_id`, `source_cpid`, `target_root`, `moved` (JSON [cpid, previous_primary]), `moved_external`, `source_status`, `merged_by/at`, `undone_by/at` |
| `api_tokens`, `audit_log` | core tables |

Core table roles: `demographics` stores person/alias records, `external_ids` stores
system/record cross-references, `review_queue` manages clerical review, and `merge` records merge history.

## 3. Matching

Blocking: candidates are rows (status `active`, plus `inactive` on request) that share the SSN
token, the normalised last-name initial, or the birth year. Scoring over supplied fields with
weights `ssn .45, last_name .22, first_name .15, birth_year .08, birth_month/day/zip/sex .025 each`;
names normalised (NFKD, A-Z0-9) and compared with `difflib.SequenceMatcher`; SSN contributes only
exact token equality (tokens cannot be compared fuzzily — a deliberate privacy trade-off versus
the port, which fuzzy-matched plaintext SSNs). Confidence = score / weight of fields present on
both sides.

## 4. SSN tokenization

`token = HMAC-SHA256(key, nine_digits)`; `last4` kept for masked display. Input accepts dashes or
spaces; rejects malformed and never-issued patterns (000, 666, 9xx area; 00 group; 0000 serial).
The audit log records field *names* supplied, never values. `core.scrub` additionally removes any
`ssn` key from audit details.

## 5. Configuration and extension points

* Weights: `service.WEIGHTS`; blocking query in `IdentityBroker.search`.
* Additional identifiers (e.g. MRN tokens): follow the `ssn_token` pattern with a separate key.
* Key rotation: not implemented; would require re-tokenizing from source data (plaintext is not
  retained by design).
* New routes: `api.py` route table; logic in `service.py`.

## 6. Build, test, scan

```bash
python -m pip install --require-hashes -r requirements/dev-requirements.txt
ruff check . && python -m pytest && scripts/scan.sh
```

Tests: `test_ssn.py` (tokenizer, no plaintext in DB dump or audit, legacy refusal + migration),
`test_service.py` (aliases, validation, ranking, blocking, merge/unmerge, review, read audit),
`test_api.py` (auth, roles, SSN never echoed, spoofed actor ignored, error codes), `test_core.py`,
`test_cli.py`. SSN-format test values are generated randomly at test time.

## 7. Rust port

The Rust crate and binary are both named `aliastry`. They live under `rust/` and do not replace the Python package. Python remains the reference implementation.

| Piece | Path |
|---|---|
| Library and `aliastry` binary | `rust/src` |
| HTTP API (`axum`, `tower-http` body limit and response headers) | `rust/src/httpapi.rs` |
| SQLite (`sqlx`, same schema and SQL as `service.py`) | `rust/src/broker.rs` |
| SSN HMAC (`hmac`, `sha2`, `subtle` constant-time compare) | `rust/src/ssn.rs` |
| No-JS UI (`minijinja` layout, escaped record text) | `rust/src/webui.rs`, `rust/src/pages.rs`, `rust/templates/layout.html` |
| Advisory AI (off unless `REPO_AI_ENABLED=1`) | `rust/src/ai.rs` |
| Parity harness | `rust/src/bin/parity.rs`, `rust/parity/reference.py` |

`cargo run --bin parity` runs the Python package and the Rust build on the same synthetic inputs and writes `docs/PARITY_REPORT.md`. The report records `git log -1 --format=%H -- src/aliastry`.

AI stays off unless `REPO_AI_ENABLED` is `1`, `true`, `yes`, or `on`. `REPO_AI_DISABLED` set to anything other than `0`/`false`/`no`/`off` forces it off. With AI off, the broker does not start an MCP server, a chat UI, or a model client. Tools are read-only: names that look like writes are refused, SQLite is opened `query_only`, and proposals are not applied. Tokenized SSNs are redacted before a prompt is sent. Remote model URLs need `https` and `REPO_AI_ALLOW_REMOTE_BACKEND=1`. Loopback HTTP is the default for a local model.

```bash
cd rust
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run --bin parity
```

## 8. Web UI

The server-rendered web console (`webui.py` core, `web.py` pages, `web_bridge.py` in-process API bridge,
`ui` CLI sub-command) is specified in [WEB_UI.md](WEB_UI.md). UI tests: `test_web_ui.py`, `test_webui_core.py`.

# Changelog

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0.

## 0.2.0 — 2026-12-25 (Initial public Apache-2.0 release)

### Added
- Public Apache-2.0 release of **Aliastry** (`woodrobuda/aliastry`), a Python and Rust person-identity
  index service for research and non-clinical use with synthetic data only.
- Keyed HMAC-SHA256 SSN tokenization (`ssn.py` / Rust `ssn.rs`), masked display, `generate-ssn-key`,
  and `migrate-legacy`.
- Merge history and `POST /unmerge`; `POST /people/{cpid}/external-ids`; `POST /lookup`;
  `GET /review`; `GET /audit`.
- Hardened core: per-actor SHA-256 hashed bearer tokens with `read`/`write`/`admin` roles, read
  auditing, 1 MiB body cap, timeouts, safe access logs, and TLS/trusted-proxy enforcement.
- Optional read-only advisory AI access layer (`aliastry.ai` / Rust `ai` subcommand): MCP server
  and web chat, off by default with `REPO_AI_ENABLED` / `REPO_AI_DISABLED` kill switch.
- Full Rust port (`rust/`) with golden parity harness, `cargo audit`, and `cargo deny`.

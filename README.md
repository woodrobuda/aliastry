# Aliastry

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0 (see [LICENSE](LICENSE)).
**Non-clinical / research use only — not a medical device. Synthetic data only; do not use with real PHI or patient data.**

A Python/SQLite person-identity index: create people, add aliases, link external system
identifiers, find likely matches, merge and **unmerge** identities, and run a clerical review
queue — all with an audit trail. Includes both a Python reference implementation and a verified Rust port (`rust/`).

Key properties:

* **SSNs are tokenized** with a keyed HMAC-SHA256; plaintext SSNs are never stored, returned or
  written to the audit log. Responses carry `ssn_present` and a masked `***-**-1234`.
* Per-actor bearer tokens with `read` / `write` / `admin` roles; audit actor from the token.
* Searches are `POST` so demographics never appear in URLs or access logs.
* Candidate scoring is an explainable weighted similarity; it is **not** MatchWare.

## Quick start

```bash
python -m venv .venv && . .venv/bin/activate
python -m pip install --require-hashes -r requirements/dev-requirements.txt
export PYTHONPATH=src
python -m aliastry generate-ssn-key > /secure/location/ssn.key     # outside the repository
export ALIASTRY_SSN_KEY_FILE=/secure/location/ssn.key
python -m aliastry create-token --actor clerk1 --role write        # printed once
python -m aliastry serve                                           # http://127.0.0.1:8080
```

Web UI: `python -m aliastry ui` (loopback by default) · [Web UI spec](docs/WEB_UI.md) · user manual also as
[DOCX](docs/USER_MANUAL.docx).

Docs: [User manual](docs/USER_MANUAL.md) · [Developer spec](docs/DEVELOPER_SPEC.md) ·
[Requirements](docs/REQUIREMENTS.md) · [Security analysis](docs/SECURITY_ANALYSIS.md) ·
[Provenance](docs/PROVENANCE.md) · [Changelog](CHANGELOG.md)

Development gate: `ruff check . && python -m pytest && scripts/scan.sh`.

## AI access (read-only, advisory)

An MCP server and a web chat can answer questions about this data without changing it:
`python -m aliastry.ai mcp` (stdio) or `python -m aliastry.ai web` (http://127.0.0.1:8765). The model
backend is any OpenAI-compatible endpoint, local models included, and is off by default. See
[docs/AI_ACCESS.md](docs/AI_ACCESS.md) for setup, the tool list and the security model.

**AI kill switch.** AI access is off unless `REPO_AI_ENABLED=1` is set, and `REPO_AI_DISABLED=1` always forces it off, even when a model, URL or API key is configured. When it is off, the AI command exits (code 3) before touching the database or any model, no MCP tools or chat routes exist, and the application runs normally without the AI dependencies. To remove AI entirely, see [Remove AI access entirely](docs/AI_ACCESS.md#remove-ai-access-entirely).

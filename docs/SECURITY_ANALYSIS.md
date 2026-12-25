# Aliastry security analysis

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0. Analysis date 2026-11-13 (America/New_York).

## 1. Findings and resolutions

| ID | Sev. | Finding (ZIP E evaluation) | Resolution |
|---|---|---|---|
| E-6 | High | SSN stored in plaintext, including in the audit log; no authz | **Fixed.** HMAC-SHA256 tokens + last4; audit stores field names only; roles enforced. `test_plaintext_ssn_never_persisted_or_logged` |
| E-8 | Med | Connection leak, unbounded body, spoofable actor, unaudited reads | **Fixed** via shared core. `test_connections_are_closed`, `test_actor_from_token`, `test_reads_audited` |
| E-9 | Med | Merged rows searchable; no unmerge; O(n) search | **Fixed** (exclusion, unmerge with history). **Partly** for O(n): blocking reduces candidates, scoring is still linear within a block |
| E-10 | Med | MIT LICENSE conflicts with plan | **Fixed.** Removed; placeholder LICENSE |
| E-12 | Low | No CI/tests/lint; unpinned base image | **Fixed** |
| (new) | Med | Port logged full request lines incl. query strings | **Fixed.** Method, path, status only |
| (new) | Low | Port accepted any `status`, including setting rows `deleted`/`merged` arbitrarily | **Fixed.** Validated; `merged` only via merge |
| E-2..E-5 | Crit/High | Legacy remote command execution, SQL injection, buffer overflows, plaintext admin passwords | **Not carried.** Clean-room implementation; no dynamic SQL; no hardcoded credentials |

## 2. Residual risks

| Risk | Rating | Note |
|---|---|---|
| Non-SSN demographics unencrypted at rest | Medium | Encrypted volume; synthetic data only |
| SSN key compromise allows dictionary confirmation of SSNs (9-digit space) | Medium | Keep key in a secret store, separate from DB backups; restrict file permissions |
| `ssn_last4` stored in clear | Low | Needed for masked display; remove column if not needed |
| No key rotation | Low | Re-tokenize from source |
| Search linear within block; large blocks slow | Low | Add finer blocking (e.g. phonetic codes) if volume grows |
| No rate limiting; search can be used for enumeration by any `read` token | Medium | Issue read tokens sparingly; rate-limit at proxy; audit reviewed |
| Token has no expiry | Low-Med | Rotate via revoke-token |
| Docker image not built here | Info | |

## 5. Local scan results

Run with `scripts/scan.sh` on 2026-11-13 (America/New_York) against commit
`4fccac0e4253e1e2f1119198bd341eeaee7a88c9` (the initial import). Raw outputs are in `docs/scan-results/`;
`SUMMARY.json` is machine-readable.

| Tool | Version | Result |
|---|---|---|
| pytest | 9.2.0 (Python 3.13.5; also run on 3.10.22) | 49 passed, 0 failed |
| Ruff | 0.17.5 (rules E,F,W,I,B,S,UP) | All checks passed! |
| Gitleaks | 8.21.2 | history: 1 commit(s), 0 findings; working tree: 0 findings |
| Semgrep | 1.184.0 (p/python, p/secrets, p/security-audit) | 238 rules, 0 findings, 0 errors |
| OSV-Scanner | 1.9.2 | no issues across 77 locked packages (10 + 67); 6 reviewed exceptions (below) |
| Syft | 1.18.1 | SBOM `sbom.cdx.json`, CycloneDX 1.6, 80 components |

**Reviewed OSV exceptions** (`osv-scanner.toml`, expire 2027-02-13): GHSA-5h93-6whr-6q8j,
GHSA-84m7-p3x7-pcfv, GHSA-rwrf-2pqf-9j8j, GHSA-w4fh-qvv9-3v23 (mcp 1.29.0) and GHSA-mf5v-w3w3-f6cg,
GHSA-xcq7-p3pf-p88h (opentelemetry-api 1.37.0). Both are exact pins of the Semgrep CLI and appear
only in `requirements/ci-tools-requirements.txt`; they are not runtime or development
dependencies of this project and are not exercised by `semgrep scan`. **No runtime or dev
dependency has a known vulnerability.**

Not run locally: GitHub Actions itself (no repository exists yet), Docker image build/scan (no
Docker in the build environment).


# Aliastry requirements

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0.

| ID | Requirement | Status | Verified by |
|---|---|---|---|
| F-1 | Create person with demographics and optional external ID | done | test_service, test_api |
| F-2 | Add alias to an identity group | done | test_service |
| F-3 | Link and look up external IDs | done | test_service, test_api |
| F-4 | Candidate search with confidence and exact-SSN flag | done | test_service |
| F-5 | Merge identities; merged rows excluded from search | done | test_service |
| F-6 | Undo a merge (in reverse order) | done | test_service, test_api |
| F-7 | Clerical review queue | done | test_service, test_api |
| F-8 | Migrate legacy plaintext-SSN databases | done | test_ssn |
| F-9 | MatchWare-equivalent standardisation | out of scope (proprietary) | — |
| F-10 | Sybase Open Server / legacy GUI emulation | out of scope | — |
| S-1 | No plaintext SSN stored, returned or logged | done | test_ssn |
| S-2 | Per-actor tokens with roles; actor from token | done | test_api |
| S-3 | Reads audited | done | test_service |
| S-4 | Connections closed; body cap; timeouts | done | test_core, test_api |
| S-5 | TLS option; non-loopback plain HTTP refused | done | test_core, test_cli |
| S-6 | Encryption at rest of non-SSN demographics | not provided | — |
| S-7 | SSN key rotation | not provided | — |
| N-1 | Python 3.10–3.13, stdlib only at runtime | done | CI matrix |
| N-2 | Hashed locks, SHA-pinned CI, scans | done | CI |

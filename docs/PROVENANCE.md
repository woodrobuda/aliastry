# Provenance and Licensing

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0 (see [LICENSE](../LICENSE) and [NOTICE](../NOTICE)).

**Non-clinical / research use only.** This software is not a medical device and is intended solely
for research, educational, and non-clinical evaluation using synthetic data. Do not use it with
real patient data or protected health information (PHI).

## Origin

Aliastry is an independent, clean-room Python and Rust implementation of a person-identity index
with keyed HMAC-SHA256 SSN tokenization, alias management, external identifier linking, explainable
candidate matching, merge/unmerge workflows, clerical review queues, and an optional read-only AI
advisory layer.

* **Candidate scoring** is an independent, explainable weighted similarity function; it is not
  MatchWare and contains no third-party proprietary matching code.
* **Synthetic data only:** All tests, parity fixtures, and sample inputs use synthetic data. No
  real patient records or legacy data extracts are included.
* **Third-party components:** Dependencies are listed in [THIRD_PARTY_NOTICES](../THIRD_PARTY_NOTICES)
  and the lockfiles under `requirements/` and `rust/Cargo.lock`.

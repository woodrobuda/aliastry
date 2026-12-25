# Aliastry user manual

Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.

> All names, record numbers, messages and other values in this manual and its screenshots are synthetic examples generated for demonstration. They do not describe real people.

This manual covers the clerk review web console first, then (appendix) the API and command-line reference.

## Contents

1. Getting started and sign-in
2. Navigation
3. Role-based use cases
4. Workflow use cases
5. Errors and troubleshooting
6. Security and privacy
7. AI kill switch
8. Glossary
9. Appendix: API, command line and administration reference

## 1. Getting started and sign-in

The clerk review console is a web interface to the Aliastry API. It runs on the same
computer as the broker and is started by your operator:

```bash
python -m aliastry create-token --actor clerk1 --role write   # prints the token once
python -m aliastry ui            # http://127.0.0.1:8090 (this computer only)
```

The Rust binary serves the same console and the same API. Build it from `rust/` with `cargo build --release`. The binary name is `aliastry`.

```bash
aliastry create-token --actor clerk1 --role write
aliastry ui            # http://127.0.0.1:8090
aliastry serve         # JSON API on http://127.0.0.1:8080
```

AI access is off unless the operator sets `REPO_AI_ENABLED=1`. With it off, neither build starts a model client, an MCP server, or a chat page.

1. Open the address your operator gives you (by default `http://127.0.0.1:8090`).
2. Paste your **API access token** into the *Access token* box and choose **Sign in**. The token was
   created for you with `create-token`; treat it like a password and never share it.
3. You arrive at the **Overview**, which counts records in each queue state.
4. Choose **Sign out** in the top bar when you finish. Sessions also end after 15 minutes without
   activity, after 8 hours, or as soon as an administrator revokes your token or changes your role.

![Figure: Sign-in page](images/ui/01-login.png)

## 2. Navigation

The top bar shows the product name, the pages your role can use, who you are signed in as, and **Sign out**. A yellow banner reminds you that the system holds synthetic data only. Pages adapt to narrow screens and follow your system's light or dark setting. Press Tab once on any page to reveal a **Skip to content** link.

| Menu item | What it shows | Who sees it |
|---|---|---|
| Overview | Counts of pending, accepted, rejected and resolved records, with links | All roles |
| Review queue | Records in one queue state; open a record to compare it; flag a record | All roles (flagging: write and admin) |
| Audit trail | The latest 200 audit events (field names only, never values) | admin |

![Figure: Overview for a clerk](images/ui/02-clerk-overview.png)

## 3. Role-based use cases

Roles are assigned outside the UI by an administrator. The UI enforces the same rules as the API on the server: hidden menu items are a convenience, not the protection.

| Action | read | write | admin |
|---|---|---|---|
| View overview, queue and comparisons | yes | yes | yes |
| Flag a record for review | no | yes | yes |
| Accept or reject (reason + confirmation) | no | yes | yes |
| Merge (reason + confirmation) | no | no | yes |
| Per-record and global audit trail | no | no | yes |

### Viewer (role `read`)

**Can see**

- The overview and every queue state
- A record's details and its side-by-side comparison with candidate matches (SSNs are never shown; only whether the last four digits match)

**Can do**

- Look up records and their candidates to answer questions

**Denied**

- Flagging, accepting, rejecting or merging records (the decision forms are not shown and the server refuses them with 403)
- The audit trail (403)

![Figure: A viewer sees the comparison but no decision forms](images/ui/12-viewer-compare-read-only.png)

### Clerk (role `write`)

**Can see**

- Everything a viewer sees

**Can do**

- Flag a record for review with a comment
- Accept a record as a valid, distinct identity, or reject the flag, with a written reason and an explicit confirmation

**Denied**

- Merging records (administrators only)
- The audit trail (403)

![Figure: A clerk opening the audit trail is refused](images/ui/08-clerk-audit-forbidden.png)

### Operational roles

The API has three technical roles (`read`, `write`, `admin`). Day-to-day work uses these names. Each name below is a way of using those roles. The server still enforces the technical role; the UI does not add a fourth permission level.

| Operational role | Technical role | What they do |
|---|---|---|
| Registrar | `write` | Creates a person, adds an alias, and links an external identifier from a registration system. Does not merge. |
| Clerical reviewer | `write` | Works the review queue: flags a record, accepts a distinct identity, or rejects a bad flag. Writes a reason and confirms. Does not merge. |
| Data steward | `admin` | Merges a confirmed duplicate and unmerges it if the merge was wrong. Also does everything a clerical reviewer can do. |
| Auditor | `admin` | Reads the per-record and global audit trail (field names only, never values or SSNs). Does not need to change records. |
| Administrator | `admin` | Issues and revokes tokens, holds the SSN key outside the repository, and decides who receives which technical role. |

### Registrar (role `write`)

**Can do:** create a person, add an alias, link `(system_id, record_id)`, flag a record for review.

**Cannot do:** merge, unmerge, or open the audit trail.

Example (synthetic): Avery Example, birth year 1980, external id `registration` / `DEMO-1`. The response shows `ssn_masked` as `***-**-####` when an SSN was supplied. The plaintext SSN is not returned.

### Clerical reviewer (role `write`)

**Can do:** everything in section 4, "Clerk resolves an ambiguous match."

**Cannot do:** merge, or read the audit trail (403).

### Data steward (role `admin`)

**Can do:** the merge workflow in section 4, and `POST /unmerge` with the `merge_id` the page shows. Unmerge the latest merge that touches those records first.

**Cannot do:** recover a plaintext SSN. The broker does not store one.

### Auditor (role `admin`)

**Can see:** the global audit trail and the per-record trail on a review page. Entries name the actor, the action, and the field names that were supplied.

**Cannot see:** demographic values, SSN tokens, or the SSN key.

### Administrator (role `admin`)

**Can see**

- Everything a clerk sees
- The per-record audit trail on each review page
- The global audit trail

**Can do**

- Everything a clerk can do
- Merge a record into its strongest candidate's identity, with a reason and confirmation (the merge can be undone with the API's unmerge)

**Denied**

- Nothing in the UI; tokens are still managed on the command line

![Figure: Administrator audit trail](images/ui/11-admin-audit.png)

## 4. Workflow use cases

Each workflow below is an end-to-end example with synthetic data. Screenshots were taken from a local demo of this branch.

### Registrar files a new person

*Who:* a registrar (technical role `write`)

1. The operator has issued a write token. The registrar calls `POST /people` with synthetic demographics and, when the source system has one, `system_id` and `record_id` together.
2. If the person might already exist, the registrar flags the new CPID on **Review queue** with a short reason. A clerical reviewer compares it. The registrar does not merge.

### Auditor reads one identity

*Who:* an auditor (technical role `admin`, used here only to read)

1. Open the record from **Review queue**, or open **Audit trail**.
2. Read who acted and which field names were supplied. The page does not show the values, and it never shows an SSN.

### Clerk resolves an ambiguous match

*Who:* a clerk (role `write`)

1. Open **Review queue**. Pending records are listed with the reason they were flagged.

![Figure: Pending review queue](images/ui/03-clerk-queue.png)

2. Choose **Review** on record 3 (synthetic *Marten Okafor*). The page shows the record, the candidate matches found by the broker's own blocked search, and a side-by-side comparison with the strongest candidate.
3. Read the **field-level evidence**: green rows match, amber rows are similar (for example *Marten* versus *Martin*), red rows differ (day of birth 3 versus 30). Each row shows the broker's scoring weight. Missing values are marked as not scored.

![Figure: Side-by-side comparison with field-level evidence](images/ui/04-clerk-compare.png)

4. Decide. Here the registration desk confirmed two different people, so choose **Accept: this record is a valid, distinct identity**, write the reason, and tick the confirmation box.

![Figure: Decision with a written reason and explicit confirmation](images/ui/05-clerk-decision-filled.png)

5. Choose **Record decision**. A green message confirms the change; the reason is stored with the review and the decision is written to the audit trail.

![Figure: Decision recorded](images/ui/06-clerk-decision-recorded.png)

6. The record now appears under **Accepted** in the queue filter.

![Figure: Accepted items](images/ui/07-clerk-resolved-queue.png)

### Administrator merges a confirmed duplicate

*Who:* an administrator (role `admin`)

1. Open record 1 (synthetic *Alda Quintero*) from the queue. Its strongest candidate is record 2 (*Alda Quinteros*) with matching birth date, ZIP code and house number.
2. In **Merge (administrators)**, write why the records are the same person and tick the confirmation.

![Figure: Merge form with reason and confirmation](images/ui/09-admin-compare-merge.png)

3. Choose **Merge records**. The broker merges record 1 into the identity of record 2, marks the review *resolved* and stores the reason with it. The audit trail on the same page shows the merge.

![Figure: Merged record and its audit trail](images/ui/10-admin-merged.png)

4. If the merge was wrong, an administrator can undo it with the API's unmerge using the merge id shown.

### Dark mode

The UI follows your operating system's dark setting.

![Figure: Comparison in dark mode](images/ui/04-clerk-compare-dark.png)

## 5. Errors and troubleshooting

| What you see | What it means and what to do |
|---|---|
| The comparison says "No candidate matches were found" | The broker's blocked search found no other record with the same last name or birth year. Accept or reject the flag on its own merits. |
| "That candidate is not a match for this record" (404) | The `with=` value in the address is not one of this record's candidates. Choose **Compare** from the candidate list instead. |
| "That change conflicts with existing data" (409) | The record was already merged or changed by someone else. Reload the page to see its current state. |
| You are sent back to the sign-in page | Your session ended: 15 minutes without activity, 8 hours in total, sign-out, a server restart, or your token was revoked or your role changed. Sign in again. |
| "Your form expired or was not sent from this site" (403) | The page was open too long, you signed in again in another tab, or the form was submitted from another site. Reload the page and repeat the action. |
| "Tick the confirmation box" or "A reason is required" (400) | Consequential actions need the confirmation box ticked and, where shown, a written reason. Nothing was changed. |
| "Not permitted" (403) | Your role does not include this page or action. The navigation only shows what your role can use; ask an administrator if you need more access. |
| "Not found" (404) for a record you expected | The record does not exist or is outside what you are allowed to see. The UI deliberately does not say which, so record ids cannot be probed. |
| "Too many attempts" (429) on sign-in | More than 10 sign-in attempts from your address in a minute. Wait a minute and try again. |
| "Invalid Host header" (400) | The UI was opened under a host name it was not started with. Use the address your administrator gave you (default http://127.0.0.1:<port>). |
| "Something went wrong" (500) | An unexpected error. No details are shown or logged with record values; tell your administrator the time it happened. |

## 6. Security and privacy

* Sign-in sessions are held on the server. Your browser only keeps a random session cookie that scripts
  cannot read (`HttpOnly`, `SameSite=Strict`, and `Secure` when served over HTTPS).
* Every form carries an anti-forgery (CSRF) token, and cross-site submissions are refused.
* Pages run no JavaScript at all. A strict Content Security Policy blocks scripts, framing and remote
  content; all styling is served locally.
* Every value shown is escaped, so text typed into a record cannot run as code in someone else's browser.
* Every record you open is authorized on the server for your role (and, where relevant, your tenant,
  ownership or care relationship). Changing a number in the address bar does not reveal other records.
* Server logs record only the method, the page name and the status code: no record values, names,
  free text or credentials.
* By default the UI listens only on this computer (127.0.0.1). Wider access requires TLS and an explicit
  list of allowed host names.

## 7. AI kill switch

The web UI does not use AI. It never imports or calls the optional AI access layer, and it works the same whether AI access is enabled or disabled. The AI kill switch is unchanged: AI access is **off unless `REPO_AI_ENABLED=1`**, and **`REPO_AI_DISABLED=1` always turns it off**, even when a model URL, model name or API key is configured. With AI disabled, every page and workflow in this manual works exactly as described. See [AI_ACCESS.md](AI_ACCESS.md).

## 8. Glossary

| Term | Meaning |
|---|---|
| CPID | Identifier of one demographic record |
| Identity group / root | Records that belong to one person; the root is the group's `primary_cpid` |
| Candidate | Another record the broker's search scores as a possible match |
| Confidence | The broker's weighted match score for a candidate (0 to 100%) |
| Field-level evidence | Per-field comparison (match, similar, different, missing) with the scoring weight |
| Accept / reject | Clerk decisions on a flagged record: valid distinct identity, or the flag was wrong |
| Merge / unmerge | Move a record's identity group under another root; reversible with unmerge |
| Audit trail | Append-only log of who did what and when (field names only, never values) |

## 9. Appendix: API, command line and administration reference

This appendix is the reference manual for the service behind the web UI.

Copyright 2026 Roy Woods. Licensed under the Apache License, Version 2.0. Research and non-clinical use only; synthetic data only.

### 1. Concepts

* **CPID** — identifier of one demographic record. Every record belongs to an *identity group*
  whose root is its `primary_cpid`.
* **Alias** — an extra demographic record in an existing identity group.
* **External ID** — `(system_id, record_id)` from a source system, linked to an identity root.
* **Merge** — moves a source record's whole identity group under a target's root and marks the
  source `merged` (excluded from search). Every merge gets a `merge_id` and can be undone.
* **Review** — a clerical state per CPID: `pending`, `accepted`, `rejected`, `resolved`.

### 2. Configuration

| Setting | How | Notes |
|---|---|---|
| Database | `--database PATH` or `ALIASTRY_DATABASE` | default `aliastry.sqlite3`; use encrypted storage |
| SSN key | `ALIASTRY_SSN_KEY_FILE` (preferred) or `ALIASTRY_SSN_KEY` | ≥ 32 bytes; without it SSNs are rejected |
| Bind/TLS | `serve --host --port --tls-cert --tls-key --behind-tls-proxy` | default `127.0.0.1:8080` |

**Losing or changing the SSN key makes existing SSN tokens unmatchable.** Back it up separately
from the database; never commit it.

### 3. Administration

```bash
python -m aliastry generate-ssn-key
python -m aliastry create-token --actor clerk1 --role write   # read | write | admin
python -m aliastry list-tokens
python -m aliastry revoke-token 3
python -m aliastry migrate-legacy --from old_port.sqlite3 --to new.sqlite3
```

`migrate-legacy` copies a database made by the original port (plaintext `ssn` column) into a new
tokenized database. It does not copy the legacy audit log (it contains plaintext SSNs). Afterwards
securely destroy the old file. The service refuses to open a legacy database directly.

### 4. API

All bodies are JSON objects (max 1 MiB). Send `Authorization: Bearer <token>`.

| Method | Path | Role | Body / query |
|---|---|---|---|
| GET | `/health` | none | |
| POST | `/people` | write | `{"demographics": {...}, "system_id"?, "record_id"?}` |
| GET | `/people/{cpid}` | read | returns record, identity group and external IDs |
| POST | `/people/{cpid}/aliases` | write | `{"demographics": {...}}` |
| POST | `/people/{cpid}/external-ids` | write | `{"system_id", "record_id"}` |
| POST | `/lookup` | read | `{"system_id", "record_id"}` |
| POST | `/search` | read | `{"demographics": {...}, "limit": 1-100, "cutoff": 0-1, "include_inactive": false}` |
| POST | `/merge` | admin | `{"source_cpid", "target_cpid"}` |
| POST | `/unmerge` | admin | `{"merge_id"}` (undo the latest merges first) |
| POST | `/review` | write | `{"cpid", "state", "comments"?}` |
| GET | `/review?state=pending&limit=` | read | |
| GET | `/audit?entity_type=&entity_id=&limit=` | admin | |

Demographic fields: `first_name`*, `middle_name`, `last_name`*, `suffix`, `sex`, `ssn`,
`birth_month` (1-12), `birth_day` (1-31), `birth_year`, `house_number`, `street_name`, `city`,
`state`, `zip_code`, `status` (`active`/`inactive`/`deleted`). *required.

Example (synthetic values):

```bash
curl -s -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"demographics":{"first_name":"Avery","last_name":"Example","birth_year":"1980","ssn":"123-45-6789"},
       "system_id":"registration","record_id":"DEMO-1"}' http://127.0.0.1:8080/people
```

Search needs at least one of `ssn`, `last_name` or `birth_year` (used for blocking). Each result
has `confidence` (0-1) and `exact_ssn`. Results are candidates for a human decision; the service
never merges automatically.

Status codes: 400 invalid, 401 no/invalid token, 403 role, 404 unknown, 405 method, 409 duplicate
external ID, 413 body too large.

### 5. Docker

`docker compose up --build -d`, then create tokens with
`docker compose exec aliastry python -m aliastry --database /data/aliastry.sqlite3 create-token --actor ops --role admin`.
Provide the SSN key as a mounted secret file and set `ALIASTRY_SSN_KEY_FILE` (add it to
`compose.yaml` locally; it is intentionally not configured in the repository).

---

Copyright 2026 Roy Woods. Synthetic example data only.

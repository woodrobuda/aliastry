# Aliastry web UI: developer specification

Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.

## 1. Scope and clean-room statement

A server-rendered clerk review console over the existing `GET/POST /review`, `POST /search`, `GET /people/{cpid}`, `POST /merge` and `GET /audit` API routes. Standard library only: no new runtime dependencies.

The UI was designed new on top of the existing API. No legacy layouts, screen dumps, or form definitions were copied or consulted; the visual design uses a clean, server-rendered HTML/CSS design system.

## 2. Architecture

`aliastry.webui` is a small shared UI core (escape-by-default renderer, sessions, CSRF, security headers, form helpers, threaded HTTP server). `aliastry.web.WebUI` defines the pages; it calls the API **route table** (`Handler.routes`) in-process as the signed-in principal through `ApiBridge`, so validation, role checks and audit events are exactly the API's. The side-by-side comparison re-uses the service's own normalization (`_norm`) and scoring weights (`WEIGHTS`) to classify each field as match, similar or different; SSNs are compared by token and only "last four match" is shown.

## 3. Files

| Path | Purpose |
|---|---|
| src/aliastry/webui.py | Shared UI core (identical in the four stdlib repositories) |
| src/aliastry/web.py | Pages, API bridge, `create_ui(service)` |
| src/aliastry/web_bridge.py | In-process API bridge (`ApiBridge`) |
| src/aliastry/cli.py | `ui` sub-command (`--host --port --tls-cert --tls-key --behind-tls-proxy --allowed-host`) |
| tests/test_web_ui.py | Page, flow and authorization tests |
| tests/test_webui_core.py, tests/uiclient.py, tests/ui_pkg.py | Core security tests and test client |
| docs/USER_MANUAL.md, docs/USER_MANUAL.docx, docs/images/ui/ | End-user manual and screenshots |

## 4. Pages and routes

| Method | Path | Minimum role | API used | Purpose |
|---|---|---|---|---|
| GET | / | read | GET /review (per state) | Overview counts |
| GET | /queue?state= | read | GET /review | Queue list by state |
| POST | /queue/flag | write | POST /review | Flag a record (pending) |
| GET | /queue/{cpid}[?with=] | read | GET /people, GET /review, POST /search, GET /audit (admin) | Record, candidates, side-by-side evidence, actions, per-record audit |
| POST | /queue/{cpid}/decision | write | POST /review | Accept or reject; confirmation + reason stored as review comments |
| POST | /queue/{cpid}/merge | admin | POST /merge, POST /review | Merge into candidate; reason stored in the review comments (the merge API has no reason field) |
| GET | /audit | admin | GET /audit | Latest 200 audit events |

## 5. Running

```bash
python -m aliastry create-token --actor clerk1 --role write
python -m aliastry ui                                   # 127.0.0.1:8090
python -m aliastry ui --host 0.0.0.0 --behind-tls-proxy --allowed-host review.example.internal
```

## 6. Security controls

| Control | Implementation |
|---|---|
| Authentication | Sign-in with an API token (`create-token`), compared in constant time; server-side session |
| Sessions | In-memory, random 256-bit id, rotated at sign-in; idle 15 min, absolute 8 h; revalidated against the token store on every request (revoked token or changed role ends the session) |
| Cookie | `ui_session`, `HttpOnly; SameSite=Strict; Path=/`, plus `Secure` under TLS |
| Authorization | Every page declares a minimum role; every object is fetched through the API route table as the signed-in principal, so object-level checks and audit are the API's |
| CSRF | Per-session token in every POST form, `hmac.compare_digest`; `Sec-Fetch-Site`/`Origin` same-origin checks (`Origin: null` accepted only with `Sec-Fetch-Site: same-origin`) |
| XSS | Escape-by-default renderer (`Markup` only for trusted fragments), no JavaScript, strict CSP |
| Headers | CSP `default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`, nosniff, DENY, no-referrer, no-store, COOP, CORP, Permissions-Policy, HSTS under TLS |
| Input | `application/x-www-form-urlencoded` only, 64 KB cap, PUT/DELETE refused (405) |
| Abuse | Sign-in limited to 10 attempts per minute per client address |
| Host | Host header allow-list (loopback names by default, `--allowed-host` to add) |
| Bind | 127.0.0.1 by default; a non-loopback bind needs TLS (`--tls-cert/--tls-key`) or `--behind-tls-proxy`, and `--allowed-host` |
| Logging | Method, route name and status only; never values, query strings, form fields or tokens |
| Errors | Generic messages; validation messages only for 400; no stack traces to the browser |
| Confirmation | Consequential actions require a ticked confirmation box and (where the API can store it) a written reason; the actor comes from the session, never from the form |

## 7. Design system and accessibility

* One local stylesheet (`ui.css`): CSS custom properties, light and dark themes via `prefers-color-scheme`, system font stack, no web fonts, images or remote assets.
* Colour pairs meet WCAG 2.1 AA contrast (4.5:1 text, 3:1 UI components); visible `:focus-visible` outline; skip link; landmarks (`header`, `nav`, `main`, `footer`); every input has a `<label>`; tables have captions and `scope` on header cells; status is never conveyed by colour alone.
* Responsive: wrapping app bar, cards and grids collapse to one column, wide tables scroll inside `.table-wrap`; `prefers-reduced-motion` honoured; print styles hide navigation and forms.
* No JavaScript framework and no JavaScript at all, so the CSP has no `script-src`.

## 8. Testing

`python -m pytest` runs the existing suite plus `tests/test_web_ui.py` (pages, flows, read/write/admin negatives, candidate IDOR via `?with=`, escaping) and `tests/test_webui_core.py` (headers, cookies, CSRF, cross-site and `Origin: null`, host allow-list, session rotation and expiry, body limits, rate limit, log hygiene, non-loopback refusal).

## 9. Extending the UI

Add a method on `WebUI` returning `(title, Markup)` or a `Response`, register it with `ui.page(method, regex, min_role, func, name)`, call the API through `self.call(...)` (never the database), use `ui.post_form(..., confirm_reason=True)` for consequential actions, and add a negative authorization test.

## 10. AI kill switch

The web UI does not use AI. It never imports or calls the optional AI access layer, and it works the same whether AI access is enabled or disabled. The AI kill switch is unchanged: AI access is **off unless `REPO_AI_ENABLED=1`**, and **`REPO_AI_DISABLED=1` always turns it off**, even when a model URL, model name or API key is configured. With AI disabled, every page and workflow in this manual works exactly as described. See [AI_ACCESS.md](AI_ACCESS.md).

## 11. Residual risks and known gaps

* Sessions are in memory: a restart signs everyone out, and the UI runs as a single process.
* Sign-in uses API tokens, not single sign-on.
* The merge reason is stored in the review comments because `POST /merge` has no reason field.
* Candidate search shows at most 10 candidates per record.

## 12. User documentation

The end-user manual is [USER_MANUAL.md](USER_MANUAL.md); `USER_MANUAL.docx` is generated from it with the screenshots embedded. Screenshots live in `docs/images/ui/`.

---

Copyright 2026 Roy Woods.

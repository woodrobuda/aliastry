# Copyright 2026 Roy Woods
"""Clerk review queue web UI for Aliastry (clean-room design; server-rendered, no JavaScript).

Every data access goes through the existing JSON API route table (``api.Handler.routes``), so each page and
action is subject to exactly the same role requirement, validation and audit logging as the API. Sign in
with an API bearer token issued by ``aliastry create-token``. See docs/WEB_UI.md.
"""
from __future__ import annotations

import sqlite3
from difflib import SequenceMatcher
from typing import Any

from . import webui as ui
from .api import Handler
from .core import BadRequest, Forbidden, NotFound, parse_int
from .service import DEMOGRAPHIC_FIELDS, REVIEW_STATES, WEIGHTS, IdentityBroker, _norm
from .web_bridge import ApiBridge

DEFAULT_UI_PORT = 8090
STATE_LABELS = {"pending": "Pending", "accepted": "Accepted", "rejected": "Rejected", "resolved": "Resolved"}
FIELD_LABELS = {"first_name": "First name", "middle_name": "Middle name", "last_name": "Last name",
                "suffix": "Suffix", "sex": "Sex", "birth_month": "Birth month", "birth_day": "Birth day",
                "birth_year": "Birth year", "house_number": "House number", "street_name": "Street",
                "city": "City", "state": "State", "zip_code": "ZIP code"}


class WebUI(ApiBridge):
    def __init__(self, service: IdentityBroker) -> None:
        super().__init__(service, Handler)

    # -- helpers ------------------------------------------------------------------------------------------
    @staticmethod
    def _cpid(request: ui.Request) -> int:
        return parse_int(request.params["cpid"], "cpid", 1)

    def _counts(self, user: ui.UIUser) -> dict[str, int]:
        return {s: len(self.call(user, "GET", "/review", {"state": s, "limit": "500"})) for s in STATE_LABELS}

    @staticmethod
    def _evidence(field: str, left: Any, right: Any) -> tuple[str, str, str]:
        """(css class, label, detail) for one field, using the service's own normalisation and weights."""
        weight = WEIGHTS.get(field)
        wtxt = f"weight {weight:.3f}" if weight else "not scored"
        if not left or not right:
            return "", "Missing", wtxt
        a, b = _norm(left), _norm(right)
        if a == b:
            return "match", "Match", wtxt
        ratio = SequenceMatcher(None, a, b).ratio()
        if ratio >= 0.75:
            return "partial", f"Similar ({ratio:.0%})", wtxt
        return "mismatch", f"Different ({ratio:.0%})", wtxt

    # -- pages --------------------------------------------------------------------------------------------
    def home(self, request: ui.Request) -> tuple[str, ui.Markup]:
        counts = self._counts(request.user)
        stats = ui.join(ui.render("<div class=\"stat\"><span class=\"value\">{n}</span><span class=\"label\">"
                                  "{label}</span> {go}</div>", n=counts[s], label=STATE_LABELS[s],
                                  go=ui.link("/queue", "View", state=s)) for s in STATE_LABELS)
        intro = ui.render(
            "<p>Records flagged as possible duplicates wait in the review queue. Open one to compare it side by "
            "side with its strongest candidate, then accept, reject or (administrators) merge it. Every decision "
            "needs a written reason and an explicit confirmation, and is written to the audit trail.</p>"
            "<div class=\"stats\">{stats}</div>", stats=stats)
        return "Clerk review queue", intro

    def queue(self, request: ui.Request) -> tuple[str, ui.Markup]:
        state = request.query.get("state", "pending")
        if state not in REVIEW_STATES:
            raise ui.UIError(400, "Unknown queue state.")
        rows = self.call(request.user, "GET", "/review", {"state": state, "limit": "200"})
        filt = ui.get_form("/queue", ui.select("state", "Queue state", STATE_LABELS.items(), state), "Show")
        body = ui.table(["CPID", "State", "Last updated", "By", "Reason / comments", ""],
                        [[r["cpid"], STATE_LABELS.get(r["state"], r["state"]), ui.when(r["updated_at"]),
                          r["updated_by"], r["comments"], ui.link(f"/queue/{r['cpid']}", "Review")] for r in rows],
                        caption=f"{STATE_LABELS[state]} items ({len(rows)})")
        flag = ui.Markup("")
        if request.user.has("write"):
            flag = ui.render("<fieldset><legend>Flag a record for review</legend>{form}</fieldset>",
                             form=ui.post_form(request, "/queue/flag",
                                               ui.text_input("cpid", "CPID", kind="number", required=True, maxlength=12)
                                               + ui.text_input("comments", "Why does it need review?", maxlength=2000),
                                               "Add to queue", "secondary"))
        return "Review queue", ui.render("<div class=\"toolbar\">{filt}</div>{body}{flag}", filt=filt, body=body,
                                         flag=flag)

    def compare(self, request: ui.Request) -> tuple[str, ui.Markup]:
        cpid = self._cpid(request)
        user = request.user
        person = self.call(user, "GET", f"/people/{cpid}")
        review = next((r for s in REVIEW_STATES for r in self.call(user, "GET", "/review", {"state": s, "limit": "500"})
                       if r["cpid"] == cpid), None)
        group = {cpid, person["primary_cpid"], *(a["cpid"] for a in person["identity_group"])}
        probe = {k: person[k] for k in WEIGHTS if k != "ssn" and person.get(k)}
        candidates: list[dict[str, Any]] = []
        if probe.get("last_name") or probe.get("birth_year"):
            candidates = [c for c in self.call(user, "POST", "/search", body={"demographics": probe, "limit": 10})
                          if c["cpid"] not in group and c["primary_cpid"] not in group]
        chosen = None
        if request.query.get("with"):
            wanted = parse_int(request.query["with"], "with", 1)
            chosen = next((c for c in candidates if c["cpid"] == wanted), None)
            if chosen is None:
                raise ui.UIError(404, "That candidate is not among the current matches for this record.")
        elif candidates:
            chosen = candidates[0]
        parts = [ui.definition_list([("CPID", cpid), ("Record status", person["status"]),
                                     ("Queue state",
                                      STATE_LABELS.get(review["state"], "-") if review else "Not queued"),
                                     ("Last reason", review["comments"] if review else ""),
                                     ("External IDs", ", ".join(f"{e['system_id']}:{e['record_id']}"
                                                                for e in person["external_ids"]) or "none")])]
        if candidates:
            parts.append(ui.table(["Candidate CPID", "Name", "Birth year", "Confidence", ""],
                                  [[c["cpid"], f"{c.get('first_name') or ''} {c.get('last_name') or ''}",
                                    c.get("birth_year") or "", f"{c['confidence']:.1%}",
                                    ui.link(f"/queue/{cpid}", "Compare", **{"with": c["cpid"]})] for c in candidates],
                                  caption="Candidate matches (blocked search, same scoring as the API)"))
        if chosen is None:
            parts.append(ui.render("<p class=\"alert info\">No candidate matches were found for this record.</p>"))
        else:
            rows = []
            for f in DEMOGRAPHIC_FIELDS:
                css, label, detail = self._evidence(f, person.get(f), chosen.get(f))
                rows.append(ui.render("<tr class=\"{css}\"><th scope=\"row\">{name}</th><td>{a}</td><td>{b}</td>"
                                      "<td>{label} <span class=\"muted\">({detail})</span></td></tr>", css=css,
                                      name=FIELD_LABELS[f], a=person.get(f) or "", b=chosen.get(f) or "", label=label,
                                      detail=detail))
            ssn_same = person["ssn_masked"] and person["ssn_masked"] == chosen["ssn_masked"]
            rows.append(ui.render("<tr class=\"{css}\"><th scope=\"row\">SSN (masked)</th><td>{a}</td><td>{b}</td>"
                                  "<td>{label} <span class=\"muted\">(last four digits only; full SSNs are "
                                  "tokenized and never shown)</span></td></tr>", css="partial" if ssn_same else "",
                                  a=person["ssn_masked"] or "none", b=chosen["ssn_masked"] or "none",
                                  label="Last four equal" if ssn_same else "Not comparable / different"))
            parts.append(ui.render(
                "<h2>Side-by-side comparison</h2><p>Overall confidence <strong>{conf}</strong>. Green = match, "
                "amber = similar, red = different. Weights are the broker's scoring weights.</p>"
                "<div class=\"table-wrap\"><table><caption>Record {a} versus candidate {b}</caption><thead><tr>"
                "<th scope=\"col\">Field</th><th scope=\"col\">Record {a}</th><th scope=\"col\">Candidate {b}</th>"
                "<th scope=\"col\">Field-level evidence</th></tr></thead><tbody>{rows}</tbody></table></div>",
                conf=f"{chosen['confidence']:.1%}", a=cpid, b=chosen["cpid"], rows=ui.join(rows)))
        parts.append(self._actions(request, cpid, chosen))
        parts.append(self._audit(user, cpid))
        return f"Review record {cpid}", ui.join(parts)

    def _actions(self, request: ui.Request, cpid: int, chosen: dict[str, Any] | None) -> ui.Markup:
        user = request.user
        if not user.has("write"):
            return ui.render("<p class=\"alert info\">Your role is read-only: you can view the queue but "
                             "not decide.</p>")
        out = [ui.render("<fieldset><legend>Decision</legend>{f}</fieldset>", f=ui.post_form(
            request, f"/queue/{cpid}/decision",
            ui.select("decision", "Decision", [("accepted", "Accept: this record is a valid, distinct identity"),
                                               ("rejected", "Reject: the flag was wrong or the record is invalid")]),
            "Record decision", confirm_reason=True))]
        if chosen is not None and user.has("admin"):
            out.append(ui.render("<fieldset><legend>Merge (administrators)</legend><p>Merges record {a} into the "
                                 "identity of candidate {b}. A merge can be undone with the API's unmerge.</p>{f}"
                                 "</fieldset>", a=cpid, b=chosen["cpid"], f=ui.post_form(
                                     request, f"/queue/{cpid}/merge",
                                     ui.render("<input type=\"hidden\" name=\"target\" value=\"{t}\">",
                                               t=chosen["cpid"]),
                                     "Merge records", "danger", confirm_reason=True)))
        return ui.join(out)

    def _audit(self, user: ui.UIUser, cpid: int) -> ui.Markup:
        if not user.has("admin"):
            return ui.render("<h2>Audit trail</h2><p class=\"muted\">The audit trail is visible to administrators.</p>")
        events = self.call(user, "GET", "/audit", {"entity_type": "person", "entity_id": str(cpid), "limit": "50"})
        return ui.render("<h2>Audit trail</h2>{t}", t=ui.table(
            ["When (UTC)", "Actor", "Action", "Details"],
            [[ui.when(e["created_at"]), e["actor"], e["action"],
              ", ".join(f"{k}={v}" for k, v in sorted(e["details"].items()))] for e in events]))

    def decide(self, request: ui.Request) -> ui.Response:
        cpid = self._cpid(request)
        decision = request.form.get("decision")
        if decision not in ("accepted", "rejected"):
            raise ui.UIError(400, "Choose accept or reject.")
        reason = ui.require_confirmation(request.form)
        self.call(request.user, "POST", "/review", body={"cpid": cpid, "state": decision, "comments": reason})
        request.flash(f"Record {cpid} marked {decision}.")
        return ui.redirect(f"/queue/{cpid}")

    def merge(self, request: ui.Request) -> ui.Response:
        cpid = self._cpid(request)
        target = parse_int(request.form.get("target"), "target", 1)
        reason = ui.require_confirmation(request.form)
        result = self.call(request.user, "POST", "/merge", body={"source_cpid": cpid, "target_cpid": target})
        self.call(request.user, "POST", "/review", body={
            "cpid": cpid, "state": "resolved",
            "comments": f"Merged into identity {result['target_root']} (merge {result['merge_id']}): {reason}"})
        request.flash(f"Record {cpid} merged (merge id {result['merge_id']}).")
        return ui.redirect(f"/queue/{cpid}")

    def flag(self, request: ui.Request) -> ui.Response:
        cpid = parse_int(request.form.get("cpid"), "cpid", 1)
        self.call(request.user, "POST", "/review", body={"cpid": cpid, "state": "pending",
                                                          "comments": request.form.get("comments", "")})
        request.flash(f"Record {cpid} added to the review queue.")
        return ui.redirect("/queue")

    def audit(self, request: ui.Request) -> tuple[str, ui.Markup]:
        events = self.call(request.user, "GET", "/audit", {"limit": "200"})
        return "Audit trail", ui.table(
            ["Event", "When (UTC)", "Actor", "Action", "Entity", "Details"],
            [[e["event_id"], ui.when(e["created_at"]), e["actor"], e["action"],
              f"{e['entity_type']} {e['entity_id'] or ''}",
              ", ".join(f"{k}={v}" for k, v in sorted(e["details"].items()))] for e in events],
            caption="Most recent 200 events (field names only; no demographic values are logged)")




def create_ui(service: IdentityBroker) -> ui.UIApp:
    web = WebUI(service)
    cp = r"(?P<cpid>[0-9]{1,12})"
    return ui.UIApp(
        title="Aliastry",
        authenticate=web.authenticate,
        revalidate=web.revalidate,
        pages=(
            ui.page("GET", r"/", "read", web.home, "home"),
            ui.page("GET", r"/queue", "read", web.queue, "queue"),
            ui.page("POST", r"/queue/flag", "write", web.flag, "queue.flag"),
            ui.page("GET", rf"/queue/{cp}", "read", web.compare, "queue.compare"),
            ui.page("POST", rf"/queue/{cp}/decision", "write", web.decide, "queue.decide"),
            ui.page("POST", rf"/queue/{cp}/merge", "admin", web.merge, "queue.merge"),
            ui.page("GET", r"/audit", "admin", web.audit, "audit"),
        ),
        nav=(("/", "Overview", "read"), ("/queue", "Review queue", "read"), ("/audit", "Audit trail", "admin")),
        login_help="Sign in with the API access token your operator created with 'aliastry create-token'.",
        error_map=((Forbidden, 403), (NotFound, 404), (BadRequest, 400), (sqlite3.IntegrityError, 409),
                   (ValueError, 400), (KeyError, 400)),
    )

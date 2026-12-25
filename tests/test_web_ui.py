# Copyright 2026 Roy Woods
"""Clerk review queue web UI: pages, flows, role checks and object-level negative tests (synthetic data)."""
from __future__ import annotations

import importlib
import sys

import pytest

from aliastry.web import create_ui
from aliastry.webui import build_ui_server
from uiclient import UIClient, start


@pytest.fixture()
def env(broker):
    tokens = {r: broker.create_token(f"{r}-clerk", r) for r in ("read", "write", "admin")}
    a = broker.add_person({"first_name": "Alda", "last_name": "Quintero", "birth_year": "1961", "birth_month": "4",
                           "zip_code": "10001", "sex": "F"}, "seed")
    b = broker.add_person({"first_name": "Alda", "last_name": "Quinteros", "birth_year": "1961", "birth_month": "4",
                           "zip_code": "10001", "sex": "F"}, "seed")
    c = broker.add_person({"first_name": "<script>alert(1)</script>", "last_name": "Quill", "birth_year": "1970"},
                          "seed")
    d = broker.add_person({"first_name": "Bo", "last_name": "Zed", "birth_year": "1990"}, "seed")
    broker.review(a["cpid"], "pending", "possible duplicate", "seed")
    server = start(build_ui_server(create_ui(broker), "127.0.0.1", 0))
    client = UIClient(server)
    yield {"client": client, "tokens": tokens, "a": a["cpid"], "b": b["cpid"], "c": c["cpid"], "d": d["cpid"],
           "broker": broker}
    server.shutdown()
    server.server_close()


def _state(broker, cpid):
    rows = [r for s in ("pending", "accepted", "rejected", "resolved") for r in broker.list_reviews(s, "t")
            if r["cpid"] == cpid]
    return rows[0]["state"] if rows else None


def test_overview_and_queue_list(env):
    c = env["client"]
    c.login(env["tokens"]["read"])
    status, text, _ = c.get("/")
    assert status == 200 and "Pending" in text
    status, text, _ = c.get("/queue")
    assert status == 200 and f'href="/queue/{env["a"]}"' in text and "possible duplicate" in text
    assert c.get("/queue?state=bogus")[0] == 400


def test_compare_shows_side_by_side_field_evidence(env):
    c = env["client"]
    c.login(env["tokens"]["read"])
    status, text, _ = c.get(f"/queue/{env['a']}")
    assert status == 200
    assert "Side-by-side comparison" in text and f"Candidate {env['b']}" in text
    assert 'class="match"' in text and 'class="partial"' in text  # first name equal, last name similar
    assert "weight 0.220" in text
    assert "read-only" in text and "/decision" not in text and "/merge" not in text


def test_compare_escapes_record_values(env):
    c = env["client"]
    c.login(env["tokens"]["admin"])
    env["broker"].review(env["c"], "pending", "<img src=x onerror=alert(1)>", "seed")
    _, text, _ = c.get(f"/queue/{env['c']}")
    assert "<script>alert(1)</script>" not in text and "<img src=x" not in text
    _, text, _ = c.get("/queue")
    assert "<img src=x" not in text and "&lt;img" in text


def test_clerk_accepts_with_confirmation_and_reason(env):
    c = env["client"]
    c.login(env["tokens"]["write"])
    page = f"/queue/{env['a']}"
    assert c.post(f"{page}/decision", {"decision": "accepted", "reason": "distinct"}, csrf_from=page)[0] == 400
    assert c.post(f"{page}/decision", {"decision": "accepted", "confirm": "yes"}, csrf_from=page)[0] == 400
    assert _state(env["broker"], env["a"]) == "pending"
    status, _, headers = c.post(f"{page}/decision", {"decision": "accepted", "confirm": "yes",
                                                     "reason": "Different people at one address"}, csrf_from=page)
    assert status == 303 and headers["Location"] == page
    assert _state(env["broker"], env["a"]) == "accepted"
    _, text, _ = c.get(page)
    assert "marked accepted" in text
    events = env["broker"].audit_events("person", env["a"])
    assert any(e["action"] == "review" and e["actor"] == "write-clerk" for e in events)


def test_reject_decision_and_invalid_decision(env):
    c = env["client"]
    c.login(env["tokens"]["write"])
    page = f"/queue/{env['a']}"
    assert c.post(f"{page}/decision", {"decision": "merged", "confirm": "yes", "reason": "x"}, csrf_from=page)[0] == 400
    assert c.post(f"{page}/decision", {"decision": "rejected", "confirm": "yes", "reason": "bad flag"},
                  csrf_from=page)[0] == 303
    assert _state(env["broker"], env["a"]) == "rejected"


def test_admin_merge_requires_confirmation_and_records_reason(env):
    c = env["client"]
    c.login(env["tokens"]["admin"])
    page = f"/queue/{env['a']}"
    _, text, _ = c.get(page)
    assert f"{page}/merge" in text and "Audit trail" in text
    assert c.post(f"{page}/merge", {"target": env["b"], "reason": "same person"}, csrf_from=page)[0] == 400
    assert env["broker"].get_person(env["a"], "t")["status"] == "active"
    status, _, _ = c.post(f"{page}/merge", {"target": env["b"], "confirm": "yes", "reason": "Same DOB and ZIP"},
                          csrf_from=page)
    assert status == 303
    assert env["broker"].get_person(env["a"], "t")["status"] == "merged"
    review = env["broker"].list_reviews("resolved", "t")
    assert review and "Same DOB and ZIP" in review[0]["comments"]
    _, text, _ = c.get(page)
    assert "merge" in text.lower()


def test_read_role_cannot_decide_or_merge(env):
    c = env["client"]
    c.login(env["tokens"]["read"])
    page = f"/queue/{env['a']}"
    assert c.post(f"{page}/decision", {"decision": "accepted", "confirm": "yes", "reason": "x"},
                  csrf_from=page)[0] == 403
    assert c.post(f"{page}/merge", {"target": env["b"], "confirm": "yes", "reason": "x"}, csrf_from=page)[0] == 403
    assert c.post("/queue/flag", {"cpid": env["c"]}, csrf_from="/queue")[0] == 403
    assert c.get("/audit")[0] == 403
    assert _state(env["broker"], env["a"]) == "pending"


def test_write_role_cannot_merge_or_read_audit(env):
    c = env["client"]
    c.login(env["tokens"]["write"])
    page = f"/queue/{env['a']}"
    assert "/merge" not in c.get(page)[1]
    assert c.post(f"{page}/merge", {"target": env["b"], "confirm": "yes", "reason": "x"}, csrf_from=page)[0] == 403
    assert env["broker"].get_person(env["a"], "t")["status"] == "active"
    assert c.get("/audit")[0] == 403


def test_unknown_objects_are_404_and_candidate_must_be_a_real_match(env):
    c = env["client"]
    c.login(env["tokens"]["admin"])
    assert c.get("/queue/999999")[0] == 404
    assert c.get(f"/queue/{env['a']}?with={env['d']}")[0] == 404  # not a candidate for this record
    assert c.post("/queue/999999/decision", {"decision": "accepted", "confirm": "yes", "reason": "x"},
                  csrf_from="/queue")[0] == 404
    assert c.post(f"/queue/{env['a']}/merge", {"target": "999999", "confirm": "yes", "reason": "x"},
                  csrf_from="/queue")[0] == 404
    assert c.post(f"/queue/{env['a']}/merge", {"target": env["a"], "confirm": "yes", "reason": "x"},
                  csrf_from="/queue")[0] == 400


def test_flag_record_and_admin_audit_page(env):
    c = env["client"]
    c.login(env["tokens"]["admin"])
    assert c.post("/queue/flag", {"cpid": env["c"], "comments": "check"}, csrf_from="/queue")[0] == 303
    assert _state(env["broker"], env["c"]) == "pending"
    status, text, _ = c.get("/audit")
    assert status == 200 and "review" in text and "Quintero" not in text


def test_revoked_token_ends_ui_session(env):
    c = env["client"]
    c.login(env["tokens"]["write"])
    assert c.get("/queue")[0] == 200
    token_id = next(t["token_id"] for t in env["broker"].list_tokens() if t["actor"] == "write-clerk")
    env["broker"].revoke_token(token_id)
    assert c.get("/queue")[0] == 303


def test_ui_works_with_ai_disabled_and_never_imports_ai(env, monkeypatch):
    monkeypatch.setenv("REPO_AI_DISABLED", "1")
    monkeypatch.delenv("REPO_AI_ENABLED", raising=False)
    for name in [m for m in sys.modules if m.startswith("aliastry.ai")]:
        monkeypatch.delitem(sys.modules, name)
    importlib.reload(importlib.import_module("aliastry.web"))
    c = env["client"]
    c.login(env["tokens"]["read"])
    assert c.get("/queue")[0] == 200
    assert not any(m.startswith("aliastry.ai") for m in sys.modules)


def test_cli_exposes_ui_command_with_loopback_default():
    from aliastry.cli import build_parser
    args = build_parser().parse_args(["ui"])
    assert args.host == "127.0.0.1" and args.port == 8090

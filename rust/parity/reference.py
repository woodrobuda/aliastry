# Copyright 2026 Roy Woods
# Research and non-clinical use only. Synthetic data only.
"""Frozen Python reference for the aliastry parity harness. Stdlib only."""

from __future__ import annotations

import http.client
import json
import re
import tempfile
import threading
from pathlib import Path

from aliastry import core, service
from aliastry.api import Handler
from aliastry.core import build_server, make_handler
from aliastry.web import create_ui
from aliastry.webui import build_ui_server

FIXED = "2026-01-15T12:00:00+00:00"
KEY = b"parity-key-parity-key-parity-key!"
SSN = "219-09-9999"
CSRF_RE = re.compile(r'name="csrf" value="([^"]+)"')


def _freeze() -> None:
    core.utc_now = lambda: FIXED  # noqa: E731
    service.utc_now = lambda: FIXED  # noqa: E731


def _http(port: int, method: str, path: str, body: dict | None, token: str) -> tuple[int, object]:
    raw = None if body is None else json.dumps(body).encode()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        headers = {"Authorization": "Bearer " + token}
        if raw is not None:
            headers["Content-Type"] = "application/json"
        conn.request(method, path, body=raw, headers=headers)
        response = conn.getresponse()
        payload = response.read()
        parsed = json.loads(payload) if payload else None
        return response.status, parsed
    finally:
        conn.close()


def _ui_get(port: int, path: str, cookie: str | None) -> tuple[int, str, str | None]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        headers = {"Host": f"127.0.0.1:{port}"}
        if cookie:
            headers["Cookie"] = cookie
        conn.request("GET", path, headers=headers)
        response = conn.getresponse()
        text = response.read().decode()
        set_cookie = response.getheader("Set-Cookie")
        return response.status, text, set_cookie
    finally:
        conn.close()


def _ui_post(port: int, path: str, form: dict[str, str], cookie: str | None) -> tuple[int, str, str | None]:
    body = "&".join(f"{k}={v}" for k, v in form.items()).encode()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        headers = {
            "Host": f"127.0.0.1:{port}",
            "Content-Type": "application/x-www-form-urlencoded",
            "Content-Length": str(len(body)),
        }
        if cookie:
            headers["Cookie"] = cookie
        conn.request("POST", path, body=body, headers=headers)
        response = conn.getresponse()
        text = response.read().decode()
        return response.status, text, response.getheader("Set-Cookie")
    finally:
        conn.close()


def main() -> None:
    _freeze()
    root = Path(tempfile.mkdtemp(prefix="ib-py-parity-"))
    broker = service.IdentityBroker(root / "ib.sqlite3", KEY)
    a = broker.add_person(
        {"first_name": "Avery", "last_name": "Example", "birth_year": "1980", "ssn": SSN},
        "clerk",
    )
    b = broker.add_person({"first_name": "Avery", "last_name": "Examples", "birth_year": "1980"}, "clerk")
    broker.link_external_id(b["cpid"], "reg", "R-2", "clerk")
    hits = broker.search({"ssn": SSN, "last_name": "Example", "first_name": "Avery"}, "viewer")
    merged = broker.merge(b["cpid"], a["cpid"], "admin")
    looked = broker.lookup_external("reg", "R-2", "viewer")
    audit_before = [e["action"] for e in broker.audit_events(limit=100)]
    broker.unmerge(merged["merge_id"], "admin")
    restored = broker.get_person(b["cpid"], "viewer")
    marked = broker.add_person({"first_name": "<b>x</b>", "last_name": "Quill", "birth_year": "1970"}, "seed")
    broker.add_person({"first_name": "Other", "last_name": "Quill", "birth_year": "1970"}, "seed")
    api = build_server(make_handler(Handler, broker), "127.0.0.1", 0)
    threading.Thread(target=api.serve_forever, daemon=True).start()
    token = broker.create_token("write-user", "write")
    status, created = _http(
        api.server_address[1],
        "POST",
        "/people",
        {"demographics": {"first_name": "Blake", "last_name": "Sample", "ssn": SSN}},
        token,
    )
    http_body = json.dumps(created)
    ui = build_ui_server(create_ui(broker), "127.0.0.1", 0)
    threading.Thread(target=ui.serve_forever, daemon=True).start()
    ui_port = ui.server_address[1]
    read = broker.create_token("read-clerk", "read")
    login_status, _login_body, set_cookie = _ui_post(ui_port, "/login", {"token": read}, None)
    cookie = set_cookie.split(";", 1)[0] if set_cookie else None
    ui_status, ui_html, _cookie = _ui_get(ui_port, f"/queue/{marked['cpid']}", cookie)
    audit = [
        {"actor": e["actor"], "action": e["action"], "entity_type": e["entity_type"], "details": e["details"]}
        for e in broker.audit_events(limit=100)
    ]
    api.shutdown()
    ui.shutdown()
    report = {
        "masked": a.get("ssn_masked"),
        "ssn_absent": SSN not in json.dumps(a) and SSN.replace("-", "") not in json.dumps(a),
        "search_exact": bool(hits and hits[0]["exact_ssn"] and hits[0]["confidence"] == 1.0),
        "search_cpid": None if not hits else hits[0]["cpid"],
        "merge_source_status": merged["source"]["status"],
        "lookup_after_merge": looked["cpid"],
        "restored_status": restored["status"],
        "restored_primary": restored["primary_cpid"],
        "audit_before_unmerge_actions": audit_before,
        "audit": audit,
        "http_status": status,
        "http_mask": None if not isinstance(created, dict) else created.get("ssn_masked"),
        "http_ssn_absent": SSN not in http_body and SSN.replace("-", "") not in http_body,
        "ui_login": login_status,
        "ui_status": ui_status,
        "ui_escaped": "<b>x</b>" not in ui_html and "&lt;b&gt;" in ui_html,
        "ui_has_compare": "Side-by-side comparison" in ui_html,
        "ui_read_only": "read-only" in ui_html and "/decision" not in ui_html,
        "ui_weight": "weight 0.220" in ui_html,
        "csrf_present": bool(CSRF_RE.search(ui_html)),
        "edges": _edges(),
    }
    print(json.dumps(report, sort_keys=True))


def _raises(fn) -> bool:
    try:
        fn()
    except Exception:
        return True
    return False


def _edges() -> dict:
    root = Path(tempfile.mkdtemp(prefix="ib-edge-"))
    broker = service.IdentityBroker(root / "e.sqlite3", KEY)
    unknown = _raises(lambda: broker.add_person({"first_name": "A", "last_name": "B", "nickname": "x"}, "c"))
    needs_block = _raises(lambda: broker.search({"first_name": "Avery"}, "v"))
    a = broker.add_person({"first_name": "A", "last_name": "Example"}, "c")
    c1 = broker.add_person({"first_name": "B", "last_name": "Example"}, "c")
    c2 = broker.add_person({"first_name": "C", "last_name": "Example"}, "c")
    first = broker.merge(c1["cpid"], a["cpid"], "admin")
    broker.merge(c2["cpid"], a["cpid"], "admin")
    order = _raises(lambda: broker.unmerge(first["merge_id"], "admin"))
    person = broker.add_person({"first_name": "Q", "last_name": "Zed"}, "c")
    review = broker.review(person["cpid"], "pending", "check", "clerk")
    bad_state = _raises(lambda: broker.review(person["cpid"], "maybe", "", "clerk"))
    return {
        "unknown_field": unknown,
        "search_needs_block": needs_block,
        "unmerge_order": order,
        "review_actor_clerk": review["updated_by"] == "clerk",
        "bad_review_state": bad_state,
    }


if __name__ == "__main__":
    main()

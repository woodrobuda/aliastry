# Copyright 2026 Roy Woods
"""aliastry AI adapter: read-only enforcement, masking, app-token reuse. Synthetic data only."""

from __future__ import annotations

import hashlib
import json
import secrets
import sqlite3
from pathlib import Path
from typing import Any

import pytest
from starlette.testclient import TestClient

from aliastry.ai.__main__ import main as ai_main
from aliastry.ai.adapter import build, compare
from aliastry.ai.killswitch import EXIT_DISABLED, AIDisabledError
from aliastry.ai.sqlite_source import ReadOnlySQLite
from aliastry.ai.tools import Principal, ToolError
from aliastry.ai.web import create_app
from aliastry.service import IdentityBroker
from conftest import synthetic_ssn

ANALYST = Principal("analyst-1", "analyst", "test")
VIEWER = Principal("viewer-1", "viewer", "test")


def _digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


@pytest.fixture(autouse=True)
def _ai_enabled(monkeypatch: pytest.MonkeyPatch) -> None:
    """These tests exercise the enabled layer; the disabled default is tested below and in test_ai_kill_switch.py."""
    monkeypatch.setenv("REPO_AI_ENABLED", "1")
    monkeypatch.delenv("REPO_AI_DISABLED", raising=False)


@pytest.fixture
def seeded(tmp_path: Path) -> dict[str, Any]:
    path = tmp_path / "ib.sqlite3"
    broker = IdentityBroker(path, secrets.token_bytes(32))
    ssn = synthetic_ssn()
    base = {
        "first_name": "Avery",
        "last_name": "Quill",
        "birth_year": "1971",
        "birth_month": "4",
        "birth_day": "9",
        "sex": "F",
        "zip_code": "02110",
        "state": "MA",
    }
    a = broker.add_person({**base, "ssn": ssn}, "seed", "EHR", "R-1")
    b = broker.add_person({**base, "first_name": "Avry", "ssn": ssn}, "seed")
    c = broker.add_person({"first_name": "Zed", "last_name": "Orrin", "birth_year": "1950"}, "seed")
    broker.review(b["cpid"], "pending", "possible duplicate of record a", "seed")
    token = broker.create_token("clerk", "read")
    writer = broker.create_token("lead", "write")
    env = {
        "REPO_AI_ENABLED": "1",
        "ALIASTRY_DATABASE": str(path),
        "REPO_AI_AUDIT_LOG": str(tmp_path / "ai-audit.jsonl"),
    }
    return {
        "path": path,
        "a": a["cpid"],
        "b": b["cpid"],
        "c": c["cpid"],
        "ssn": ssn,
        "env": env,
        "token": token,
        "writer": writer,
    }


def test_tools_are_read_only_and_masked(seeded: dict[str, Any]) -> None:
    before = _digest(seeded["path"])
    rt = build(seeded["env"])
    reg = rt.registry
    summary = reg.call(VIEWER, "index_summary", {})
    assert summary["records_by_status"] == {"active": 3} and summary["review_queue_by_state"] == {"pending": 1}
    assert reg.call(VIEWER, "matching_rules", {})["weights"]["ssn_token_match"] == 0.45
    person = reg.call(ANALYST, "get_person_summary", {"cpid": seeded["a"]})
    assert person["initials"] == "A.Q." and person["birth_year"] == "1971" and person["ssn_on_file"] is True
    assert person["external_id_systems"] == ["EHR"]
    match = reg.call(ANALYST, "explain_match", {"cpid_a": seeded["a"], "cpid_b": seeded["b"]})
    assert (
        match["fields"]["ssn_token_match"]["result"] == "agree" and match["fields"]["first_name"]["result"] == "similar"
    )
    assert 0.9 < match["confidence"] < 1
    similar = reg.call(ANALYST, "find_similar_records", {"cpid": seeded["a"]})
    assert [c["cpid"] for c in similar["candidates"]] == [seeded["b"]]
    queue = reg.call(VIEWER, "list_review_queue", {"state": "pending"})
    assert queue[0]["cpid"] == seeded["b"] and "comments" not in queue[0]
    assert reg.call(VIEWER, "recent_merges", {}) == []
    everything = json.dumps([summary, person, match, similar, queue])
    for secret in (seeded["ssn"], seeded["ssn"][-4:], "Avery", "Quill", "R-1", "possible duplicate"):
        assert secret not in everything
    assert _digest(seeded["path"]) == before, "AI tools must not modify the database"
    audit = Path(seeded["env"]["REPO_AI_AUDIT_LOG"]).read_text()
    assert "explain_match" in audit and str(seeded["ssn"]) not in audit


def test_roles_and_errors(seeded: dict[str, Any]) -> None:
    reg = build(seeded["env"]).registry
    with pytest.raises(ToolError, match="analyst"):
        reg.call(VIEWER, "get_person_summary", {"cpid": seeded["a"]})
    with pytest.raises(ToolError, match="unknown CPID"):
        reg.call(ANALYST, "get_person_summary", {"cpid": 999})
    with pytest.raises(ToolError, match="different"):
        reg.call(ANALYST, "explain_match", {"cpid_a": 1, "cpid_b": 1})
    with pytest.raises(ToolError):
        reg.call(ANALYST, "find_similar_records", {"cpid": "1"})
    assert not any(name.startswith(("merge", "unmerge", "link", "review")) for name in reg.names())


def test_read_only_connection_rejects_writes(seeded: dict[str, Any]) -> None:
    source = ReadOnlySQLite(seeded["path"])
    with source.connect() as db, pytest.raises(sqlite3.OperationalError):
        db.execute("UPDATE demographics SET status='deleted'")
    with pytest.raises(ToolError, match="query failed"):
        source.rows("DELETE FROM demographics")
    with pytest.raises(ValueError, match="not found"):
        ReadOnlySQLite(seeded["path"].with_name("missing.sqlite3"))


def test_app_tokens_are_reused_for_web_chat(seeded: dict[str, Any]) -> None:
    rt = build(seeded["env"])
    client = TestClient(create_app(rt), base_url="http://127.0.0.1")
    me = client.get("/api/tools", headers={"Authorization": f"Bearer {seeded['token']}"}).json()
    assert me["principal"] == "app:clerk" and me["role"] == "viewer"
    lead = client.get("/api/tools", headers={"Authorization": f"Bearer {seeded['writer']}"}).json()
    assert lead["role"] == "analyst"
    assert client.get("/api/tools", headers={"Authorization": "Bearer nope"}).status_code == 401


def test_compare_handles_missing_fields() -> None:
    result = compare({"first_name": "A"}, {"last_name": "B"})
    assert result["confidence"] == 0.0 and result["fields"]["ssn_token_match"]["result"] == "missing"
    differs = compare({"ssn_token": "x", "last_name": "Smith"}, {"ssn_token": "y", "last_name": "Jones"})
    assert (
        differs["fields"]["ssn_token_match"]["result"] == "disagree"
        and differs["fields"]["last_name"]["result"] == "disagree"
    )


def test_entry_point_lists_tools(
    seeded: dict[str, Any], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    for key, value in seeded["env"].items():
        monkeypatch.setenv(key, value)
    assert ai_main(["tools"]) == 0
    names = {json.loads(line)["name"] for line in capsys.readouterr().out.splitlines()}
    assert {"explain_match", "index_summary", "propose_change"} <= names


@pytest.mark.parametrize(
    "env",
    [
        {},
        {
            "REPO_AI_ENABLED": "1",
            "REPO_AI_DISABLED": "1",
            "REPO_AI_BASE_URL": "http://127.0.0.1:9/v1",
            "REPO_AI_MODEL": "m",
        },
    ],
)
def test_kill_switch_stops_adapter_before_database(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str], env: dict[str, str]
) -> None:
    missing = tmp_path / "never-opened.sqlite3"
    with pytest.raises(AIDisabledError):
        build({**env, "ALIASTRY_DATABASE": str(missing)})
    monkeypatch.delenv("REPO_AI_ENABLED")
    monkeypatch.setenv("ALIASTRY_DATABASE", str(missing))
    for key, value in env.items():
        monkeypatch.setenv(key, value)
    for argv in (["mcp"], ["web"], ["tools"]):
        assert ai_main(argv) == EXIT_DISABLED
    assert "AI access is disabled" in capsys.readouterr().err
    assert not missing.exists()

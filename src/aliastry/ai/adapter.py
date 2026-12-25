# Copyright 2026 Roy Woods
"""aliastry adapter for the read-only AI layer.

Tools return masked, minimal views: initials instead of names, birth year only, no SSN material
(neither tokens nor last four digits), no external record ids, no review comments. Matching is
explained per field (agree / similar / disagree / missing) without revealing the values compared.
Merge, unmerge, review and identifier writes stay with humans via the aliastry API/CLI.
"""

from __future__ import annotations

import os
from collections.abc import Mapping
from difflib import SequenceMatcher
from typing import Any

from ..service import REVIEW_STATES, WEIGHTS, _norm
from .killswitch import require_enabled
from .redaction import mask_name
from .runtime import AdapterSpec, Runtime, build_runtime
from .sqlite_source import ReadOnlySQLite, app_token_resolver
from .tools import Tool, ToolError

ID_SCHEMA = {"type": "integer", "minimum": 1, "maximum": 2_147_483_647}
LIMIT = {"type": "integer", "minimum": 1, "maximum": 50, "default": 20}
SYSTEM_PROMPT = """\
Application: aliastry, a person-identity index (aliases, external identifiers, candidate matching, \
merge/unmerge, clerical review) with tokenized SSNs. Records are identified by CPID. You see masked views only. \
Never request or repeat an SSN. You cannot merge, unmerge, link identifiers or change review state; when the \
evidence suggests one of those, explain the evidence and use propose_change so a reviewer can act.
"""
HOW_TO_APPLY = (
    "A reviewer applies it through the aliastry API after checking the source records: POST /merge or "
    "/unmerge (admin role), POST /review or /people/{cpid}/external-ids (write role). Nothing was changed by the AI."
)


def _masked(row: Mapping[str, Any]) -> dict[str, Any]:
    return {
        "cpid": row["cpid"],
        "primary_cpid": row["primary_cpid"],
        "initials": f"{mask_name(row.get('first_name'))}{mask_name(row.get('last_name'))}",
        "birth_year": row.get("birth_year") or "",
        "sex": row.get("sex") or "",
        "state": row.get("state") or "",
        "status": row["status"],
        "ssn_on_file": bool(row.get("ssn_token")),
    }


SSN_LABEL = "ssn_token_match"  # never call an output key "ssn": the redactor masks such keys entirely


def compare(a: Mapping[str, Any], b: Mapping[str, Any]) -> dict[str, Any]:
    """Field-by-field agreement using the broker's weights; values are never returned."""
    fields: dict[str, Any] = {}
    score = total = 0.0
    for key, weight in WEIGHTS.items():
        if key == "ssn":
            left, right = a.get("ssn_token"), b.get("ssn_token")
            if not left or not right:
                fields[SSN_LABEL] = {"result": "missing", "weight": weight}
                continue
            same = left == right
            total += weight
            score += weight if same else 0.0
            fields[SSN_LABEL] = {"result": "agree" if same else "disagree", "weight": weight}
            continue
        x, y = _norm(a.get(key)), _norm(b.get(key))
        if not x or not y:
            fields[key] = {"result": "missing", "weight": weight}
            continue
        ratio = 1.0 if x == y else SequenceMatcher(None, x, y).ratio()
        total += weight
        score += weight * ratio
        label = "agree" if ratio == 1.0 else ("similar" if ratio >= 0.8 else "disagree")
        fields[key] = {"result": label, "similarity": round(ratio, 3), "weight": weight}
    return {
        "confidence": round(score / total, 4) if total else 0.0,
        "weight_compared": round(total, 3),
        "fields": fields,
    }


class IdentityBrokerTools:
    def __init__(self, source: ReadOnlySQLite) -> None:
        self.db = source

    def _person(self, cpid: int) -> dict[str, Any]:
        return self.db.one("SELECT * FROM demographics WHERE cpid=?", (cpid,), missing="unknown CPID")

    def index_summary(self, _args: dict[str, Any]) -> dict[str, Any]:
        by_status = {
            r["status"]: r["n"] for r in self.db.rows("SELECT status, COUNT(*) AS n FROM demographics GROUP BY status")
        }
        reviews = {
            r["state"]: r["n"] for r in self.db.rows("SELECT state, COUNT(*) AS n FROM review_queue GROUP BY state")
        }
        systems = {
            r["system_id"]: r["n"]
            for r in self.db.rows(
                "SELECT system_id, COUNT(*) AS n FROM external_ids GROUP BY system_id ORDER BY system_id LIMIT 50"
            )
        }
        return {
            "records_by_status": by_status,
            "identity_groups": self.db.scalar("SELECT COUNT(DISTINCT primary_cpid) FROM demographics"),
            "records_with_ssn_token": self.db.scalar("SELECT COUNT(*) FROM demographics WHERE ssn_token IS NOT NULL"),
            "review_queue_by_state": reviews,
            "external_ids_by_system": systems,
            "merges": {
                "total": self.db.scalar("SELECT COUNT(*) FROM merge_history"),
                "undone": self.db.scalar("SELECT COUNT(*) FROM merge_history WHERE undone_at IS NOT NULL"),
            },
        }

    def matching_rules(self, _args: dict[str, Any]) -> dict[str, Any]:
        return {
            "weights": {(SSN_LABEL if k == "ssn" else k): v for k, v in WEIGHTS.items()},
            "normalisation": "accents stripped, upper-cased, non-alphanumerics removed",
            "similarity": "exact match = 1.0, otherwise difflib SequenceMatcher ratio",
            "confidence": "sum(weight * similarity) / sum(weights of fields present on both sides)",
            "blocking": "only rows sharing the SSN token, last-name initial or birth year are scored",
            "excluded": "merged and deleted records are not search candidates; inactive only on request",
            "decisions": "the broker never merges automatically; merges and unmerges are human actions",
        }

    def get_person_summary(self, args: dict[str, Any]) -> dict[str, Any]:
        row = self._person(args["cpid"])
        group = self.db.rows("SELECT * FROM demographics WHERE primary_cpid=? ORDER BY cpid", (row["primary_cpid"],))
        systems = [
            r["system_id"]
            for r in self.db.rows(
                "SELECT DISTINCT system_id FROM external_ids WHERE cpid=? ORDER BY system_id", (row["primary_cpid"],)
            )
        ]
        review = self.db.rows("SELECT state, updated_at FROM review_queue WHERE cpid=?", (row["cpid"],))
        return {
            **_masked(row),
            "identity_group": [_masked(r) for r in group if r["cpid"] != row["cpid"]],
            "external_id_systems": systems,
            "review": review[0] if review else None,
        }

    def explain_match(self, args: dict[str, Any]) -> dict[str, Any]:
        if args["cpid_a"] == args["cpid_b"]:
            raise ToolError("choose two different CPIDs")
        a, b = self._person(args["cpid_a"]), self._person(args["cpid_b"])
        result = compare(a, b)
        result["same_identity_group"] = a["primary_cpid"] == b["primary_cpid"]
        result["records"] = [_masked(a), _masked(b)]
        result["note"] = "Advisory comparison only; any merge must be made by a reviewer."
        return result

    def find_similar_records(self, args: dict[str, Any]) -> dict[str, Any]:
        anchor = self._person(args["cpid"])
        rows = self.db.rows(
            "SELECT * FROM demographics WHERE cpid<>? AND status IN ('active','inactive') AND primary_cpid<>? AND "
            "((ssn_token IS NOT NULL AND ssn_token=?) OR (last_initial<>'' AND last_initial=?) OR "
            "(birth_year IS NOT NULL AND birth_year=?)) LIMIT 2000",
            (anchor["cpid"], anchor["primary_cpid"], anchor["ssn_token"], anchor["last_initial"], anchor["birth_year"]),
        )
        scored = [{**_masked(r), "confidence": compare(anchor, r)["confidence"]} for r in rows]
        scored = [s for s in scored if s["confidence"] >= args["min_confidence"]]
        scored.sort(key=lambda s: s["confidence"], reverse=True)
        return {
            "anchor": _masked(anchor),
            "candidates_scored": len(rows),
            "candidates": scored[: args["limit"]],
            "note": "Possible duplicates for clerical review; nothing has been merged.",
        }

    def list_review_queue(self, args: dict[str, Any]) -> list[dict[str, Any]]:
        rows = self.db.rows(
            "SELECT cpid, state, updated_at, updated_by, length(comments) AS comment_chars FROM review_queue "
            "WHERE state=? ORDER BY updated_at LIMIT ?",
            (args["state"], args["limit"]),
        )
        return rows

    def recent_merges(self, args: dict[str, Any]) -> list[dict[str, Any]]:
        return self.db.rows(
            "SELECT merge_id, source_cpid, target_root, merged_by, merged_at, undone_by, undone_at "
            "FROM merge_history ORDER BY merge_id DESC LIMIT ?",
            (args["limit"],),
        )

    def tools(self) -> list[Tool]:
        obj = "object"
        return [
            Tool(
                "index_summary",
                "Counts of records by status, identity groups, review queue, external-id systems and merges.",
                self.index_summary,
            ),
            Tool(
                "matching_rules", "How candidate matching works: weights, normalisation, blocking.", self.matching_rules
            ),
            Tool(
                "get_person_summary",
                "Masked summary of one record (initials, birth year, status, group, "
                "external-id systems, review state). No SSN material.",
                self.get_person_summary,
                {"type": obj, "properties": {"cpid": ID_SCHEMA}, "required": ["cpid"], "additionalProperties": False},
                min_role="analyst",
            ),
            Tool(
                "explain_match",
                "Explain field-by-field why two records do or do not look like the same "
                "person, using the broker's weights (values are not shown).",
                self.explain_match,
                {
                    "type": obj,
                    "properties": {"cpid_a": ID_SCHEMA, "cpid_b": ID_SCHEMA},
                    "required": ["cpid_a", "cpid_b"],
                    "additionalProperties": False,
                },
                min_role="analyst",
            ),
            Tool(
                "find_similar_records",
                "Rank possible duplicates of a record (masked) for clerical review.",
                self.find_similar_records,
                {
                    "type": obj,
                    "properties": {
                        "cpid": ID_SCHEMA,
                        "limit": LIMIT,
                        "min_confidence": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.6},
                    },
                    "required": ["cpid"],
                    "additionalProperties": False,
                },
                min_role="analyst",
            ),
            Tool(
                "list_review_queue",
                "Records in the clerical review queue by state (comment text omitted).",
                self.list_review_queue,
                {
                    "type": obj,
                    "properties": {
                        "state": {"type": "string", "enum": sorted(REVIEW_STATES), "default": "pending"},
                        "limit": LIMIT,
                    },
                    "additionalProperties": False,
                },
            ),
            Tool(
                "recent_merges",
                "Recent merges and whether they were undone.",
                self.recent_merges,
                {"type": obj, "properties": {"limit": LIMIT}, "additionalProperties": False},
            ),
        ]


def build(env: Mapping[str, str] | None = None) -> Runtime:
    source_env = dict(os.environ if env is None else env)
    require_enabled(source_env)  # kill switch: nothing (database, auth, model) is touched while AI is off
    source = ReadOnlySQLite(source_env.get("ALIASTRY_DATABASE", "aliastry.sqlite3"))
    spec = AdapterSpec(
        app_name="aliastry",
        tools=IdentityBrokerTools(source).tools(),
        system_prompt=SYSTEM_PROMPT,
        how_to_apply=HOW_TO_APPLY,
        extra_sensitive_keys=("ssn_last4", "ssn_masked", "record_id", "comments"),
        principal_resolver=app_token_resolver(source),
    )
    return build_runtime(spec, source_env)

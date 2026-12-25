"""Aliastry service on SQLite.

Hardened Python/SQLite person-identity index implementing
classic person-identity index workflows. Hardening: SSNs are tokenized (E-6), the audit log
records field names only (no demographic values, never SSNs), merged rows are excluded from
search and merges can be undone (E-9), search is blocked by SSN token / last-name initial /
birth year instead of scanning every row, and the shared core fixes connection leaks, unbounded
bodies, the spoofable actor and unaudited reads (E-8).
"""
from __future__ import annotations

import json
import re
import sqlite3
import unicodedata
from difflib import SequenceMatcher
from pathlib import Path
from typing import Any

from .core import BadRequest, NotFound, SQLiteStore, parse_int, parse_text, utc_now
from .ssn import SSNTokenizer, mask

DEMOGRAPHIC_FIELDS = ("first_name", "middle_name", "last_name", "suffix", "sex", "birth_month",
                      "birth_day", "birth_year", "house_number", "street_name", "city", "state", "zip_code")
INPUT_FIELDS = frozenset((*DEMOGRAPHIC_FIELDS, "ssn", "status"))
STATUSES = frozenset({"active", "inactive", "deleted"})
REVIEW_STATES = frozenset({"pending", "accepted", "rejected", "resolved"})
WEIGHTS = {"ssn": .45, "last_name": .22, "first_name": .15, "birth_year": .08,
           "birth_month": .025, "birth_day": .025, "zip_code": .025, "sex": .025}
PUBLIC_COLUMNS = ("cpid", "primary_cpid", *DEMOGRAPHIC_FIELDS, "status", "created_at")

SCHEMA = """
CREATE TABLE IF NOT EXISTS demographics (
    cpid INTEGER PRIMARY KEY AUTOINCREMENT,
    primary_cpid INTEGER NOT NULL,
    first_name TEXT, middle_name TEXT, last_name TEXT, suffix TEXT, sex TEXT,
    birth_month TEXT, birth_day TEXT, birth_year TEXT,
    house_number TEXT, street_name TEXT, city TEXT, state TEXT, zip_code TEXT,
    ssn_token TEXT, ssn_last4 TEXT, last_initial TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'active', created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_demo_name ON demographics(last_name, first_name);
CREATE INDEX IF NOT EXISTS ix_demo_ssn_token ON demographics(ssn_token);
CREATE INDEX IF NOT EXISTS ix_demo_block ON demographics(last_initial, birth_year);
CREATE INDEX IF NOT EXISTS ix_demo_primary ON demographics(primary_cpid);
CREATE TABLE IF NOT EXISTS external_ids (
    system_id TEXT NOT NULL, record_id TEXT NOT NULL,
    cpid INTEGER NOT NULL REFERENCES demographics(cpid), PRIMARY KEY(system_id, record_id)
);
CREATE TABLE IF NOT EXISTS review_queue (
    cpid INTEGER PRIMARY KEY REFERENCES demographics(cpid), state TEXT NOT NULL,
    comments TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL, updated_by TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS merge_history (
    merge_id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_cpid INTEGER NOT NULL, target_root INTEGER NOT NULL,
    moved TEXT NOT NULL, moved_external TEXT NOT NULL, source_status TEXT NOT NULL,
    merged_by TEXT NOT NULL, merged_at TEXT NOT NULL, undone_by TEXT, undone_at TEXT
);
"""


def _norm(value: Any) -> str:
    raw = unicodedata.normalize("NFKD", str(value or "")).encode("ascii", "ignore").decode()
    return re.sub(r"[^A-Z0-9]", "", raw.upper())


def _is_legacy(database: str | Path) -> bool:
    conn = sqlite3.connect(f"file:{Path(database).resolve()}?mode=ro", uri=True)
    try:
        return any(r[1] == "ssn" for r in conn.execute("PRAGMA table_info(demographics)"))
    finally:
        conn.close()


class IdentityBroker(SQLiteStore):
    schema = SCHEMA

    def __init__(self, database: str | Path, ssn_key: bytes | None = None) -> None:
        self.ssn = SSNTokenizer(ssn_key)
        if Path(database).exists() and _is_legacy(database):
            raise BadRequest("legacy plaintext-SSN database detected; run `aliastry migrate-legacy` "
                             "to create a tokenized copy")
        super().__init__(database)

    # -- helpers -----------------------------------------------------------------
    @staticmethod
    def _public(row: sqlite3.Row | dict[str, Any]) -> dict[str, Any]:
        data = dict(row)
        out = {k: data.get(k) for k in PUBLIC_COLUMNS}
        out["ssn_present"] = bool(data.get("ssn_token"))
        out["ssn_masked"] = mask(data.get("ssn_last4"))
        return out

    def _row(self, db: sqlite3.Connection, cpid: int) -> sqlite3.Row:
        row = db.execute("SELECT * FROM demographics WHERE cpid=?", (cpid,)).fetchone()
        if row is None:
            raise NotFound(f"Unknown CPID {cpid}")
        return row

    def _clean(self, data: dict[str, Any]) -> dict[str, Any]:
        if not isinstance(data, dict):
            raise BadRequest("demographics must be an object")
        extra = set(data) - INPUT_FIELDS
        if extra:
            raise BadRequest("Unknown fields: " + ", ".join(sorted(extra)))
        clean: dict[str, Any] = {f: (parse_text(data.get(f), f, 100) or None) for f in DEMOGRAPHIC_FIELDS}
        if not clean["first_name"] or not clean["last_name"]:
            raise BadRequest("first_name and last_name are required")
        for field, low, high in (("birth_month", 1, 12), ("birth_day", 1, 31), ("birth_year", 1850, 2200)):
            if clean[field] is not None:
                clean[field] = str(parse_int(clean[field], field, low, high))
        status = parse_text(data.get("status") or "active", "status", 20)
        if status not in STATUSES:
            raise BadRequest("status must be active, inactive or deleted")
        clean["status"] = status
        clean["ssn_token"], clean["ssn_last4"] = (None, None)
        if data.get("ssn") not in (None, ""):
            clean["ssn_token"], clean["ssn_last4"] = self.ssn.tokenize(data["ssn"])
        clean["last_initial"] = _norm(clean["last_name"])[:1]
        return clean

    def _insert(self, db: sqlite3.Connection, clean: dict[str, Any], primary: int) -> int:
        cols = (*DEMOGRAPHIC_FIELDS, "ssn_token", "ssn_last4", "last_initial", "status")
        cur = db.execute(
            "INSERT INTO demographics(primary_cpid,first_name,middle_name,last_name,suffix,sex,birth_month,"
            "birth_day,birth_year,house_number,street_name,city,state,zip_code,ssn_token,ssn_last4,"
            "last_initial,status,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            (primary, *(clean[c] for c in cols), utc_now()))
        return int(cur.lastrowid)

    @staticmethod
    def _fields_supplied(clean: dict[str, Any]) -> list[str]:
        names = [f for f in DEMOGRAPHIC_FIELDS if clean.get(f)]
        if clean.get("ssn_token"):
            names.append("ssn")
        return names

    # -- operations --------------------------------------------------------------
    def add_person(self, data: dict[str, Any], actor: str, system_id: Any = None,
                   record_id: Any = None) -> dict[str, Any]:
        clean = self._clean(data)
        system_id = parse_text(system_id, "system_id", 64) or None
        record_id = parse_text(record_id, "record_id", 128) or None
        if bool(system_id) != bool(record_id):
            raise BadRequest("system_id and record_id must be given together")
        with self.connect() as db:
            cpid = self._insert(db, clean, 0)
            db.execute("UPDATE demographics SET primary_cpid=? WHERE cpid=?", (cpid, cpid))
            if system_id:
                db.execute("INSERT INTO external_ids VALUES(?,?,?)", (system_id, record_id, cpid))
            # Audit stores field names only: no names, dates or SSNs.
            self.audit(db, actor, "add_person", "person", cpid,
                       {"fields": self._fields_supplied(clean), "external_system": system_id})
            return self._public(self._row(db, cpid))

    def add_alias(self, primary_cpid: int, data: dict[str, Any], actor: str) -> dict[str, Any]:
        clean = self._clean(data)
        with self.connect() as db:
            root = self._row(db, primary_cpid)["primary_cpid"]
            cpid = self._insert(db, clean, root)
            self.audit(db, actor, "add_alias", "person", cpid,
                       {"primary_cpid": root, "fields": self._fields_supplied(clean)})
            return self._public(self._row(db, cpid))

    def get_person(self, cpid: int, actor: str) -> dict[str, Any]:
        with self.connect() as db:
            row = self._row(db, cpid)
            aliases = [self._public(r) for r in db.execute(
                "SELECT * FROM demographics WHERE primary_cpid=? AND cpid<>? ORDER BY cpid",
                (row["primary_cpid"], cpid))]
            external = [dict(r) for r in db.execute(
                "SELECT system_id, record_id FROM external_ids WHERE cpid=? ORDER BY system_id, record_id",
                (row["primary_cpid"],))]
            self.audit(db, actor, "read_person", "person", cpid)
            return {**self._public(row), "identity_group": aliases, "external_ids": external}

    def lookup_external(self, system_id: str, record_id: str, actor: str) -> dict[str, Any]:
        with self.connect() as db:
            row = db.execute("SELECT cpid FROM external_ids WHERE system_id=? AND record_id=?",
                             (parse_text(system_id, "system_id", 64, True),
                              parse_text(record_id, "record_id", 128, True))).fetchone()
            if row is None:
                raise NotFound("unknown external identifier")
            self.audit(db, actor, "lookup_external_id", "person", row["cpid"], {"system_id": system_id})
        return self.get_person(row["cpid"], actor)

    def link_external_id(self, cpid: int, system_id: Any, record_id: Any, actor: str) -> dict[str, Any]:
        system_id = parse_text(system_id, "system_id", 64, True)
        record_id = parse_text(record_id, "record_id", 128, True)
        with self.connect() as db:
            root = self._row(db, cpid)["primary_cpid"]
            db.execute("INSERT INTO external_ids VALUES(?,?,?)", (system_id, record_id, root))
            self.audit(db, actor, "link_external_id", "person", root, {"system_id": system_id})
        return {"cpid": root, "system_id": system_id, "record_id": record_id}

    def search(self, query: dict[str, Any], actor: str, limit: Any = 20, cutoff: Any = 0.0,
               include_inactive: bool = False) -> list[dict[str, Any]]:
        limit = parse_int(limit, "limit", 1, 100)
        try:
            cutoff = float(cutoff)
        except (TypeError, ValueError) as exc:
            raise BadRequest("cutoff must be a number") from exc
        if not 0 <= cutoff <= 1:
            raise BadRequest("cutoff must be 0..1")
        if not isinstance(query, dict):
            raise BadRequest("demographics must be an object")
        extra = set(query) - set(WEIGHTS) - {"middle_name", "suffix", "house_number", "street_name", "city", "state"}
        if extra:
            raise BadRequest("Unknown fields: " + ", ".join(sorted(extra)))
        probe = {k: parse_text(query.get(k), k, 100) for k in WEIGHTS if k != "ssn"}
        token = self.ssn.tokenize(query["ssn"])[0] if query.get("ssn") not in (None, "") else None
        initial = _norm(probe.get("last_name"))[:1]
        if not (token or initial or probe.get("birth_year")):
            raise BadRequest("search needs ssn, last_name or birth_year")
        statuses = ("active", "inactive") if include_inactive else ("active",)
        with self.connect() as db:
            # Blocking: only rows sharing the SSN token, last-name initial or birth year are scored.
            rows = db.execute(
                "SELECT * FROM demographics WHERE status IN (SELECT value FROM json_each(?)) AND "
                "((? IS NOT NULL AND ssn_token=?) OR (?<>'' AND last_initial=?) OR (?<>'' AND birth_year=?))",
                (json.dumps(statuses), token, token, initial, initial, probe.get("birth_year", ""),
                 probe.get("birth_year", ""))).fetchall()
            matches = []
            for row in rows:
                score = total = 0.0
                for key, weight in WEIGHTS.items():
                    if key == "ssn":
                        if token and row["ssn_token"]:
                            total += weight
                            score += weight if token == row["ssn_token"] else 0.0
                        continue
                    left, right = probe.get(key), row[key]
                    if not left or not right:
                        continue
                    total += weight
                    a, b = _norm(left), _norm(right)
                    score += weight * (1.0 if a == b else SequenceMatcher(None, a, b).ratio())
                confidence = score / total if total else 0.0
                if confidence >= cutoff:
                    item = self._public(row)
                    item["confidence"] = round(confidence, 4)
                    item["exact_ssn"] = bool(token and token == row["ssn_token"])
                    matches.append(item)
            matches.sort(key=lambda m: (m["confidence"], m["exact_ssn"]), reverse=True)
            self.audit(db, actor, "search", "person", None,
                       {"fields": sorted(k for k, v in probe.items() if v) + (["ssn"] if token else []),
                        "candidates_scored": len(rows), "results": min(len(matches), limit)})
            return matches[:limit]

    def merge(self, source_cpid: int, target_cpid: int, actor: str) -> dict[str, Any]:
        if source_cpid == target_cpid:
            raise BadRequest("Cannot merge a record into itself")
        with self.connect() as db:
            source, target = self._row(db, source_cpid), self._row(db, target_cpid)
            root = target["primary_cpid"]
            if source["primary_cpid"] == root:
                raise BadRequest("records already share an identity")
            if source["status"] == "merged":
                raise BadRequest("source is already merged")
            moved = [(r["cpid"], r["primary_cpid"]) for r in db.execute(
                "SELECT cpid, primary_cpid FROM demographics WHERE primary_cpid=? OR cpid=?",
                (source["primary_cpid"], source_cpid))]
            moved_ext = [(r["system_id"], r["record_id"], r["cpid"]) for r in db.execute(
                "SELECT * FROM external_ids WHERE cpid IN (SELECT value FROM json_each(?))",
                (json.dumps([c for c, _ in moved]),))]
            db.execute("UPDATE demographics SET primary_cpid=? WHERE cpid IN (SELECT value FROM json_each(?))",
                       (root, json.dumps([c for c, _ in moved])))
            db.execute("UPDATE external_ids SET cpid=? WHERE cpid IN (SELECT value FROM json_each(?))",
                       (root, json.dumps([c for c, _ in moved])))
            db.execute("UPDATE demographics SET status='merged' WHERE cpid=?", (source_cpid,))
            cur = db.execute(
                "INSERT INTO merge_history(source_cpid,target_root,moved,moved_external,source_status,merged_by,"
                "merged_at) VALUES(?,?,?,?,?,?,?)",
                (source_cpid, root, json.dumps(moved), json.dumps(moved_ext), source["status"], actor, utc_now()))
            self.audit(db, actor, "merge", "person", source_cpid, {"target_root": root, "merge_id": cur.lastrowid})
            return {"merge_id": cur.lastrowid, "source": self._public(self._row(db, source_cpid)),
                    "target_root": root}

    def unmerge(self, merge_id: int, actor: str) -> dict[str, Any]:
        with self.connect() as db:
            row = db.execute("SELECT * FROM merge_history WHERE merge_id=?", (merge_id,)).fetchone()
            if row is None:
                raise NotFound(f"unknown merge {merge_id}")
            if row["undone_at"]:
                raise BadRequest("merge already undone")
            later = db.execute("SELECT 1 FROM merge_history WHERE merge_id>? AND undone_at IS NULL AND "
                               "(target_root=? OR source_cpid IN (SELECT value FROM json_each(?)))",
                               (merge_id, row["target_root"],
                                json.dumps([c for c, _ in json.loads(row["moved"])]))).fetchone()
            if later:
                raise BadRequest("undo later merges involving these records first")
            for cpid, previous in json.loads(row["moved"]):
                db.execute("UPDATE demographics SET primary_cpid=? WHERE cpid=?", (previous, cpid))
            for system_id, record_id, cpid in json.loads(row["moved_external"]):
                db.execute("UPDATE external_ids SET cpid=? WHERE system_id=? AND record_id=?",
                           (cpid, system_id, record_id))
            db.execute("UPDATE demographics SET status=? WHERE cpid=?", (row["source_status"], row["source_cpid"]))
            db.execute("UPDATE merge_history SET undone_by=?, undone_at=? WHERE merge_id=?",
                       (actor, utc_now(), merge_id))
            self.audit(db, actor, "unmerge", "person", row["source_cpid"], {"merge_id": merge_id})
            return {"merge_id": merge_id, "source": self._public(self._row(db, row["source_cpid"]))}

    def review(self, cpid: int, state: Any, comments: Any, actor: str) -> dict[str, Any]:
        state = parse_text(state, "state", 20, True)
        if state not in REVIEW_STATES:
            raise BadRequest("state must be pending, accepted, rejected, or resolved")
        comments = parse_text(comments, "comments", 2000)
        with self.connect() as db:
            self._row(db, cpid)
            db.execute("INSERT INTO review_queue VALUES(?,?,?,?,?) ON CONFLICT(cpid) DO UPDATE SET "
                       "state=excluded.state, comments=excluded.comments, updated_at=excluded.updated_at, "
                       "updated_by=excluded.updated_by", (cpid, state, comments, utc_now(), actor))
            self.audit(db, actor, "review", "person", cpid, {"state": state})
            return dict(db.execute("SELECT * FROM review_queue WHERE cpid=?", (cpid,)).fetchone())

    def list_reviews(self, state: str, actor: str, limit: Any = 100) -> list[dict[str, Any]]:
        if state not in REVIEW_STATES:
            raise BadRequest("state must be pending, accepted, rejected, or resolved")
        with self.connect() as db:
            rows = [dict(r) for r in db.execute("SELECT * FROM review_queue WHERE state=? ORDER BY updated_at "
                                                "LIMIT ?", (state, parse_int(limit, "limit", 1, 500)))]
            self.audit(db, actor, "read_reviews", "review", None, {"state": state, "results": len(rows)})
            return rows


LEGACY_COLUMNS = ("cpid", "primary_cpid", *DEMOGRAPHIC_FIELDS, "ssn", "status", "created_at")


def migrate_legacy(old_path: str | Path, new_path: str | Path, ssn_key: bytes, actor: str = "cli") -> dict[str, int]:
    """Copy a database created by the original aliastry port into a new tokenized
    database. Plaintext SSNs are tokenized; the legacy audit log is *not* copied because it
    contains plaintext SSNs. The old file is opened read-only and left for the operator to destroy."""
    if Path(new_path).exists():
        raise BadRequest("target database already exists")
    if not Path(old_path).is_file():
        raise BadRequest("source database not found")
    if not _is_legacy(old_path):
        raise BadRequest("source is not a legacy plaintext-SSN database")
    target = IdentityBroker(new_path, ssn_key)
    old = sqlite3.connect(f"file:{Path(old_path).resolve()}?mode=ro", uri=True)
    try:
        old.row_factory = sqlite3.Row
        people = [dict(r) for r in old.execute("SELECT * FROM demographics ORDER BY cpid")]
        external = [dict(r) for r in old.execute("SELECT * FROM external_ids")]
        reviews = [dict(r) for r in old.execute("SELECT * FROM review_queue")]
    finally:
        old.close()
    with target.connect() as db:
        for person in people:
            token, last4 = (None, None)
            if person.get("ssn"):
                try:
                    token, last4 = target.ssn.tokenize(person["ssn"])
                except BadRequest:
                    token, last4 = None, None  # malformed legacy value: dropped, not stored
            status = person.get("status") if person.get("status") in (*STATUSES, "merged") else "active"
            db.execute(
                "INSERT INTO demographics(cpid,primary_cpid,first_name,middle_name,last_name,suffix,sex,birth_month,"
                "birth_day,birth_year,house_number,street_name,city,state,zip_code,ssn_token,ssn_last4,"
                "last_initial,status,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                (person["cpid"], person["primary_cpid"], *(person.get(f) for f in DEMOGRAPHIC_FIELDS),
                 token, last4, _norm(person.get("last_name"))[:1], status, person["created_at"]))
        for ext in external:
            db.execute("INSERT INTO external_ids VALUES(?,?,?)", (ext["system_id"], ext["record_id"], ext["cpid"]))
        for rev in reviews:
            db.execute("INSERT INTO review_queue VALUES(?,?,?,?,?)",
                       (rev["cpid"], rev["state"], rev.get("comments") or "", rev["updated_at"], "migration"))
        target.audit(db, actor, "migrate_legacy", "database", None,
                     {"people": len(people), "external_ids": len(external), "reviews": len(reviews)})
    return {"people": len(people), "external_ids": len(external), "reviews": len(reviews)}

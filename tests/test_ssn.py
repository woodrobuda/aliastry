import json
import sqlite3

import pytest

from aliastry.core import BadRequest
from aliastry.service import IdentityBroker
from aliastry.ssn import SSNTokenizer, mask
from conftest import synthetic_ssn


def test_tokenizer_is_keyed_and_deterministic(key):
    ssn = synthetic_ssn()
    a, b = SSNTokenizer(key), SSNTokenizer(key)
    assert a.tokenize(ssn) == b.tokenize(ssn.replace("-", ""))
    assert SSNTokenizer(b"k" * 32).tokenize(ssn)[0] != a.tokenize(ssn)[0]
    assert ssn.replace("-", "") not in a.tokenize(ssn)[0]


@pytest.mark.parametrize("bad", ["12345678", "1234567890", "abc-de-fghi", "000-12-3456", "666-12-3456",
                                 "900-12-3456", "123-00-4567", "123-45-0000"])
def test_invalid_ssn_rejected(key, bad):
    with pytest.raises(BadRequest):
        SSNTokenizer(key).tokenize(bad)


def test_no_key_rejects_ssn(tmp_path):
    broker = IdentityBroker(tmp_path / "nokey.sqlite3", None)
    with pytest.raises(BadRequest):
        broker.add_person({"first_name": "A", "last_name": "B", "ssn": synthetic_ssn()}, "t")
    assert broker.add_person({"first_name": "A", "last_name": "B"}, "t")["ssn_present"] is False


def test_short_key_rejected():
    with pytest.raises(ValueError):
        SSNTokenizer(b"short")


def test_plaintext_ssn_never_persisted_or_logged(broker):
    ssn = synthetic_ssn()
    digits = ssn.replace("-", "")
    person = broker.add_person({"first_name": "Avery", "last_name": "Example", "ssn": ssn}, "clerk")
    assert person["ssn_masked"] == mask(digits[-4:]) and "ssn" not in person
    broker.search({"ssn": ssn, "last_name": "Example"}, "clerk")
    broker.get_person(person["cpid"], "clerk")
    with sqlite3.connect(broker.database) as db:
        dump = "\n".join(db.iterdump())
    db.close()
    assert digits not in dump and ssn not in dump
    for event in broker.audit_events(limit=1000):
        text = json.dumps(event)
        assert digits not in text and ssn not in text and "Avery" not in text


def test_legacy_database_refused_and_migrated(tmp_path, key):
    legacy = tmp_path / "legacy.sqlite3"
    ssn = synthetic_ssn()
    conn = sqlite3.connect(legacy)
    conn.executescript("""
        CREATE TABLE demographics (cpid INTEGER PRIMARY KEY AUTOINCREMENT, primary_cpid INTEGER NOT NULL,
          first_name TEXT, middle_name TEXT, last_name TEXT, suffix TEXT, sex TEXT, ssn TEXT, birth_month TEXT,
          birth_day TEXT, birth_year TEXT, house_number TEXT, street_name TEXT, city TEXT, state TEXT,
          zip_code TEXT, status TEXT NOT NULL DEFAULT 'active', created_at TEXT NOT NULL);
        CREATE TABLE external_ids (system_id TEXT NOT NULL, record_id TEXT NOT NULL, cpid INTEGER NOT NULL,
          PRIMARY KEY(system_id, record_id));
        CREATE TABLE review_queue (cpid INTEGER PRIMARY KEY, state TEXT NOT NULL, comments TEXT,
          updated_at TEXT NOT NULL);
        CREATE TABLE audit_log (event_id INTEGER PRIMARY KEY AUTOINCREMENT, actor TEXT NOT NULL,
          action TEXT NOT NULL, cpid INTEGER, details TEXT NOT NULL, created_at TEXT NOT NULL);
    """)
    conn.execute("INSERT INTO demographics(primary_cpid,first_name,last_name,ssn,created_at) VALUES(1,?,?,?,?)",
                 ("Blake", "Sample", ssn, "2026-01-01T00:00:00+00:00"))
    conn.execute("INSERT INTO external_ids VALUES('reg','R-1',1)")
    conn.execute("INSERT INTO audit_log(actor,action,cpid,details,created_at) VALUES('x','add',1,?,?)",
                 (json.dumps({"ssn": ssn}), "2026-01-01"))
    conn.commit()
    conn.close()
    with pytest.raises(BadRequest):
        IdentityBroker(legacy, key)
    from aliastry.service import migrate_legacy
    target = tmp_path / "new.sqlite3"
    assert migrate_legacy(legacy, target, key) == {"people": 1, "external_ids": 1, "reviews": 0}
    migrated = IdentityBroker(target, key)
    hits = migrated.search({"ssn": ssn}, "t")
    assert hits and hits[0]["exact_ssn"] and hits[0]["ssn_masked"].endswith(ssn[-4:])
    with sqlite3.connect(target) as db:
        dump = "\n".join(db.iterdump())
    db.close()
    assert ssn not in dump and ssn.replace("-", "") not in dump

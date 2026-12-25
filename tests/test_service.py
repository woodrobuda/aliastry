import pytest

from aliastry.core import BadRequest, NotFound
from conftest import synthetic_ssn


def _p(broker, first="Avery", last="Example", **extra):
    return broker.add_person({"first_name": first, "last_name": last, **extra}, "clerk")


def test_create_alias_and_get(broker):
    p = _p(broker, birth_year="1980")
    alias = broker.add_alias(p["cpid"], {"first_name": "Avery", "last_name": "Exampel"}, "clerk")
    assert alias["primary_cpid"] == p["cpid"]
    full = broker.get_person(p["cpid"], "viewer")
    assert [a["cpid"] for a in full["identity_group"]] == [alias["cpid"]]


def test_validation(broker):
    with pytest.raises(BadRequest):
        broker.add_person({"first_name": "A"}, "c")
    with pytest.raises(BadRequest):
        broker.add_person({"first_name": "A", "last_name": "B", "nickname": "x"}, "c")
    with pytest.raises(BadRequest):
        broker.add_person({"first_name": "A", "last_name": "B", "birth_month": "13"}, "c")
    with pytest.raises(BadRequest):
        broker.add_person({"first_name": "A", "last_name": "B", "status": "merged"}, "c")
    with pytest.raises(BadRequest):
        broker.add_person({"first_name": "A", "last_name": "B"}, "c", system_id="reg")
    with pytest.raises(NotFound):
        broker.get_person(999, "c")


def test_search_ranks_exact_ssn_first(broker):
    ssn = synthetic_ssn()
    target = _p(broker, "Avery", "Example", ssn=ssn, birth_year="1980")
    _p(broker, "Avery", "Example", birth_year="1980")
    _p(broker, "Quinn", "Mockley", birth_year="1990")
    hits = broker.search({"ssn": ssn, "last_name": "Example", "first_name": "Avery"}, "viewer")
    assert hits[0]["cpid"] == target["cpid"] and hits[0]["exact_ssn"] and hits[0]["confidence"] == 1.0
    assert all(h["last_name"] != "Mockley" for h in hits)  # blocked out


def test_search_requires_blocking_key(broker):
    with pytest.raises(BadRequest):
        broker.search({"first_name": "Avery"}, "v")
    with pytest.raises(BadRequest):
        broker.search({"last_name": "X"}, "v", cutoff=2)


def test_merge_excludes_from_search_and_unmerge_restores(broker):
    a = _p(broker, "Avery", "Example", birth_year="1980")
    b = _p(broker, "Avery", "Examples", birth_year="1980")
    broker.link_external_id(b["cpid"], "reg", "R-2", "clerk")
    result = broker.merge(b["cpid"], a["cpid"], "admin")
    assert result["source"]["status"] == "merged"
    hits = broker.search({"last_name": "Example", "birth_year": "1980"}, "v")
    assert [h["cpid"] for h in hits] == [a["cpid"]]
    assert broker.lookup_external("reg", "R-2", "v")["cpid"] == a["cpid"]
    with pytest.raises(BadRequest):
        broker.merge(b["cpid"], a["cpid"], "admin")
    broker.unmerge(result["merge_id"], "admin")
    restored = broker.get_person(b["cpid"], "v")
    assert restored["status"] == "active" and restored["primary_cpid"] == b["cpid"]
    assert broker.lookup_external("reg", "R-2", "v")["cpid"] == b["cpid"]
    with pytest.raises(BadRequest):
        broker.unmerge(result["merge_id"], "admin")


def test_unmerge_order_enforced(broker):
    a, b, c = (_p(broker, n, "Example") for n in ("Avery", "Blake", "Casey"))
    m1 = broker.merge(b["cpid"], a["cpid"], "admin")
    broker.merge(c["cpid"], a["cpid"], "admin")
    with pytest.raises(BadRequest):
        broker.unmerge(m1["merge_id"], "admin")


def test_review_queue(broker):
    p = _p(broker)
    assert broker.review(p["cpid"], "pending", "check", "clerk")["updated_by"] == "clerk"
    assert len(broker.list_reviews("pending", "v")) == 1
    with pytest.raises(BadRequest):
        broker.review(p["cpid"], "maybe", "", "clerk")


def test_reads_audited(broker):
    p = _p(broker)
    broker.get_person(p["cpid"], "viewer1")
    assert any(e["actor"] == "viewer1" and e["action"] == "read_person"
               for e in broker.audit_events("person", p["cpid"]))

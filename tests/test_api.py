from conftest import synthetic_ssn


def test_auth_and_roles(api):
    t = api.tokens
    assert api.call("GET", "/health")[0] == 200
    assert api.call("POST", "/search", {"demographics": {"last_name": "X"}})[0] == 401
    assert api.call("POST", "/people", {"first_name": "A", "last_name": "B"}, token=t["read"])[0] == 403
    status, person, _ = api.call("POST", "/people", {"demographics": {"first_name": "A", "last_name": "B"}},
                                 token=t["write"])
    assert status == 201
    assert api.call("POST", "/merge", {"source_cpid": 1, "target_cpid": 1}, token=t["write"])[0] == 403
    assert api.call("GET", "/audit", token=t["write"])[0] == 403
    assert api.call("GET", "/audit", token=t["admin"])[0] == 200


def test_ssn_not_echoed_over_http(api):
    ssn = synthetic_ssn()
    t = api.tokens["write"]
    status, person, _ = api.call("POST", "/people", {"demographics": {"first_name": "Avery", "last_name": "Example",
                                                                     "ssn": ssn}, "system_id": "reg",
                                                     "record_id": "R-9"}, token=t)
    assert status == 201 and ssn not in str(person) and person["ssn_present"]
    status, hits, _ = api.call("POST", "/search", {"demographics": {"ssn": ssn}}, token=api.tokens["read"])
    assert status == 200 and hits[0]["exact_ssn"] and ssn not in str(hits)
    status, found, _ = api.call("POST", "/lookup", {"system_id": "reg", "record_id": "R-9"}, token=t)
    assert status == 200 and found["cpid"] == person["cpid"]


def test_actor_from_token(api, broker):
    status, person, _ = api.call("POST", "/people", {"first_name": "A", "last_name": "B"},
                                 token=api.tokens["write"], headers={"X-Actor": "spoof"})
    assert status == 201
    assert {e["actor"] for e in broker.audit_events("person", person["cpid"])} == {"write-user"}


def test_errors(api):
    t = api.tokens["admin"]
    assert api.call("GET", "/people/abc", token=t)[0] == 404  # route regex: digits only
    assert api.call("GET", "/people/999", token=t)[0] == 404
    assert api.call("POST", "/search", raw=b"nope", token=t)[0] == 400
    assert api.call("POST", "/merge", {"source_cpid": "x", "target_cpid": 1}, token=t)[0] == 400
    assert api.call("POST", "/people", raw=b'{"first_name":"' + b"x" * 1_100_000 + b'"}', token=t)[0] in (413, None)
    api.call("POST", "/people", {"first_name": "A", "last_name": "B", "system_id": "s", "record_id": "1"}, token=t)
    status, body, _ = api.call("POST", "/people", {"first_name": "C", "last_name": "D", "system_id": "s",
                                                   "record_id": "1"}, token=t)
    assert status == 409


def test_merge_unmerge_http(api):
    t = api.tokens["admin"]
    a = api.call("POST", "/people", {"first_name": "Avery", "last_name": "Example"}, token=t)[1]
    b = api.call("POST", "/people", {"first_name": "Avery", "last_name": "Exampel"}, token=t)[1]
    status, merged, _ = api.call("POST", "/merge", {"source_cpid": b["cpid"], "target_cpid": a["cpid"]}, token=t)
    assert status == 200
    assert api.call("POST", "/unmerge", {"merge_id": merged["merge_id"]}, token=t)[0] == 200
    assert api.call("POST", "/review", {"cpid": a["cpid"], "state": "pending"}, token=t)[0] == 200
    assert len(api.call("GET", "/review?state=pending", token=t)[1]) == 1

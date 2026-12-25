"""JSON API routes for Aliastry. Searches use POST so demographics never appear in URLs."""
from __future__ import annotations

from typing import Any

from .core import BadRequest, JSONHandler, Principal, parse_bool, parse_int, route
from .service import IdentityBroker

Q = dict[str, str]
B = dict[str, Any]


def _cpid(params: Q) -> int:
    return parse_int(params["cpid"], "cpid", 1)


def get_person(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 200, s.get_person(_cpid(params), p.actor)


def create_person(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 201, s.add_person(b.get("demographics", b) if "demographics" in b else
                             {k: v for k, v in b.items() if k not in {"system_id", "record_id"}},
                             p.actor, b.get("system_id"), b.get("record_id"))


def add_alias(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 201, s.add_alias(_cpid(params), b.get("demographics", b), p.actor)


def link_external(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 201, s.link_external_id(_cpid(params), b.get("system_id"), b.get("record_id"), p.actor)


def lookup(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 200, s.lookup_external(b.get("system_id"), b.get("record_id"), p.actor)


def search(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 200, s.search(b.get("demographics", {}), p.actor, b.get("limit", 20), b.get("cutoff", 0),
                         parse_bool(b.get("include_inactive", False), "include_inactive"))


def merge(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 200, s.merge(parse_int(b.get("source_cpid"), "source_cpid", 1),
                        parse_int(b.get("target_cpid"), "target_cpid", 1), p.actor)


def unmerge(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 200, s.unmerge(parse_int(b.get("merge_id"), "merge_id", 1), p.actor)


def review(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 200, s.review(parse_int(b.get("cpid"), "cpid", 1), b.get("state"), b.get("comments", ""), p.actor)


def list_reviews(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    return 200, s.list_reviews(q.get("state", "pending"), p.actor, q.get("limit", "100"))


def audit(s: IdentityBroker, p: Principal, params: Q, q: Q, b: B):
    if q.get("entity_id") and not q.get("entity_type"):
        raise BadRequest("entity_id requires entity_type")
    return 200, s.audit_events(q.get("entity_type") or None, q.get("entity_id") or None, q.get("limit", "100"))


CPID = r"(?P<cpid>[0-9]{1,12})"


class Handler(JSONHandler):
    routes = (
        route("POST", r"/people", "write", create_person),
        route("GET", rf"/people/{CPID}", "read", get_person),
        route("POST", rf"/people/{CPID}/aliases", "write", add_alias),
        route("POST", rf"/people/{CPID}/external-ids", "write", link_external),
        route("POST", r"/lookup", "read", lookup),
        route("POST", r"/search", "read", search),
        route("POST", r"/merge", "admin", merge),
        route("POST", r"/unmerge", "admin", unmerge),
        route("POST", r"/review", "write", review),
        route("GET", r"/review", "read", list_reviews),
        route("GET", r"/audit", "admin", audit),
    )

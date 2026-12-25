"""Fixtures. Every value (names, SSN-format numbers, keys) is generated in-test."""
from __future__ import annotations

import http.client
import importlib.util
import json
import random
import secrets
import threading

import pytest

from aliastry.api import Handler
from aliastry.core import build_server, make_handler
from aliastry.service import IdentityBroker

# The AI layer is optional. Without the 'ai' dependencies (the MCP SDK), only the SDK-based AI tests are
# skipped; the application tests and tests/test_ai_kill_switch.py still run.
collect_ignore = [] if importlib.util.find_spec("mcp") else ["test_ai_core.py", "test_ai_adapter.py"]


def synthetic_ssn(rng: random.Random | None = None) -> str:
    """A random number in valid SSN format, generated fresh (never a real record value)."""
    rng = rng or random.Random()  # noqa: S311 - test data only
    area = rng.choice([a for a in range(100, 900) if a != 666])
    return f"{area:03d}-{rng.randrange(1, 100):02d}-{rng.randrange(1, 10000):04d}"


@pytest.fixture()
def key():
    return secrets.token_bytes(32)


@pytest.fixture()
def broker(tmp_path, key):
    return IdentityBroker(tmp_path / "ib.sqlite3", key)


class Client:
    def __init__(self, port: int):
        self.port = port

    def call(self, method, path, body=None, token=None, raw=None, headers=None):
        data = raw if raw is not None else (None if body is None else json.dumps(body).encode())
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        try:
            hdrs = dict(headers or {})
            if token:
                hdrs["Authorization"] = "Bearer " + token
            if data is not None:
                hdrs["Content-Type"] = "application/json"
            try:
                conn.request(method, path, body=data, headers=hdrs)
                response = conn.getresponse()
            except (BrokenPipeError, ConnectionResetError):
                return None, None, {}
            payload = response.read()
            return response.status, (json.loads(payload) if payload else None), dict(response.headers)
        finally:
            conn.close()


@pytest.fixture()
def api(broker):
    server = build_server(make_handler(Handler, broker), "127.0.0.1", 0)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    client = Client(server.server_address[1])
    client.tokens = {role: broker.create_token(f"{role}-user", role) for role in ("read", "write", "admin")}
    yield client
    server.shutdown()
    server.server_close()

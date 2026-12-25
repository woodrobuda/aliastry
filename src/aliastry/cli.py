"""Command-line entry point: ``aliastry <command>``."""
from __future__ import annotations

import argparse
import json
import os
import sys

from .api import Handler
from .core import BadRequest, add_common_arguments, run_common
from .service import IdentityBroker, migrate_legacy
from .web import DEFAULT_UI_PORT, create_ui
from .webui import add_ui_arguments, serve_ui


def load_ssn_key() -> bytes | None:
    """SSN HMAC key from ALIASTRY_SSN_KEY_FILE (preferred) or ALIASTRY_SSN_KEY."""
    path = os.environ.get("ALIASTRY_SSN_KEY_FILE")
    if path:
        with open(path, "rb") as handle:
            return handle.read().strip()
    value = os.environ.get("ALIASTRY_SSN_KEY")
    return value.encode() if value else None


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="aliastry", description="Aliastry (research use only)")
    parser.add_argument("--database", default=os.environ.get("ALIASTRY_DATABASE", "aliastry.sqlite3"))
    sub = parser.add_subparsers(dest="command", required=True)
    add_common_arguments(sub, 8080)
    mig = sub.add_parser("migrate-legacy", help="copy a plaintext-SSN legacy database into a tokenized one")
    mig.add_argument("--from", dest="source", required=True)
    mig.add_argument("--to", dest="target", required=True)
    ui_parser = sub.add_parser("ui", help="run the clerk review web UI (loopback by default; see docs/WEB_UI.md)")
    add_ui_arguments(ui_parser, DEFAULT_UI_PORT)
    sub.add_parser("generate-ssn-key", help="print a new random SSN key (store it outside the repository)")
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "generate-ssn-key":
            import secrets
            print(secrets.token_urlsafe(48))
            return 0
        key = load_ssn_key()
        if args.command == "migrate-legacy":
            if key is None:
                raise BadRequest("an SSN key is required for migration")
            print(json.dumps(migrate_legacy(args.source, args.target, key)))
            return 0
        service = IdentityBroker(args.database, key)
        if args.command == "serve" and key is None:
            print("warning: no SSN key configured; requests containing an SSN will be rejected", file=sys.stderr)
        if args.command == "ui":
            serve_ui(create_ui(service), args, "Aliastry")
            return 0
        run_common(args, service, Handler, "Aliastry")
    except (BadRequest, LookupError, ValueError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())

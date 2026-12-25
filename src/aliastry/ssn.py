"""SSN tokenization. Plaintext SSNs are never stored, returned or logged.

An SSN is normalised to 9 digits and replaced by ``HMAC-SHA256(key, digits)`` (hex) for exact
matching, plus the last four digits for masked display. The key comes from configuration
(file or environment), never from source. Without a key, SSN input is rejected.
"""
from __future__ import annotations

import hashlib
import hmac
import re

from .core import BadRequest

MIN_KEY_BYTES = 32
_DIGITS = re.compile(r"^\d{9}$")


class SSNTokenizer:
    def __init__(self, key: bytes | None) -> None:
        if key is not None and len(key) < MIN_KEY_BYTES:
            raise ValueError(f"SSN key must be at least {MIN_KEY_BYTES} bytes")
        self._key = key

    @property
    def enabled(self) -> bool:
        return self._key is not None

    @staticmethod
    def normalise(value: object) -> str:
        digits = re.sub(r"[\s-]", "", str(value or ""))
        if not _DIGITS.fullmatch(digits):
            raise BadRequest("ssn must be 9 digits (dashes/spaces allowed)")
        if digits[:3] in {"000", "666"} or digits[0] == "9" or digits[3:5] == "00" or digits[5:] == "0000":
            raise BadRequest("ssn is not a valid SSN pattern")
        return digits

    def tokenize(self, value: object) -> tuple[str, str]:
        """Return (token, last4). Raises BadRequest if no key is configured."""
        if self._key is None:
            raise BadRequest("SSN processing is disabled: no SSN key configured")
        digits = self.normalise(value)
        token = hmac.new(self._key, digits.encode(), hashlib.sha256).hexdigest()
        return token, digits[-4:]


def mask(last4: str | None) -> str | None:
    return f"***-**-{last4}" if last4 else None

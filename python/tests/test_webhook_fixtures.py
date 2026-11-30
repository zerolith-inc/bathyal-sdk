from __future__ import annotations

import hashlib
import hmac
import json
import re
from pathlib import Path

import pytest

FIXTURE_PATH = Path(__file__).resolve().parents[2] / "fixtures" / "webhook.json"
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")


def _load_fixtures() -> dict:
    return json.loads(FIXTURE_PATH.read_text(encoding="utf-8"))


def _verify_signature(secret: str, body: str, signature: str) -> bool:
    if not signature.startswith("sha256="):
        return False
    provided_hex = signature.removeprefix("sha256=")
    if not HEX64_RE.fullmatch(provided_hex):
        return False
    expected_hex = hmac.new(
        secret.encode("utf-8"),
        body.encode("utf-8"),
        hashlib.sha256,
    ).hexdigest()
    return hmac.compare_digest(provided_hex, expected_hex)


def test_fixture_metadata() -> None:
    fixtures = _load_fixtures()
    assert fixtures["header"] == "X-Signature"
    assert fixtures["algorithm"] == "HMAC-SHA256"
    assert len(fixtures["vectors"]) >= 8


@pytest.mark.parametrize(
    "vector",
    _load_fixtures()["vectors"],
    ids=lambda v: v["name"],
)
def test_webhook_fixture_vector(vector: dict) -> None:
    json.loads(vector["body"])
    assert (
        _verify_signature(vector["secret"], vector["body"], vector["signature"]) is vector["valid"]
    )

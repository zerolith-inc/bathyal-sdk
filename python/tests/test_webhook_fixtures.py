from __future__ import annotations

import json
from pathlib import Path

import pytest
from pydantic import ValidationError

from bathyal import (
    WebhookHit,
    WebhookSignatureError,
    parse_webhook_hit,
    verify_webhook_signature,
)

FIXTURE_PATH = Path(__file__).resolve().parents[2] / "fixtures" / "webhook.json"


def _load_fixtures() -> dict:
    return json.loads(FIXTURE_PATH.read_text(encoding="utf-8"))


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
    raw_str: str = vector["body"]
    raw_bytes = raw_str.encode("utf-8")
    parsed = json.loads(raw_str)

    assert (
        verify_webhook_signature(raw_str, vector["signature"], vector["secret"]) is vector["valid"]
    )
    assert (
        verify_webhook_signature(raw_bytes, vector["signature"], vector["secret"])
        is vector["valid"]
    )

    if vector["kind"] == "hit":
        if vector["valid"]:
            hit = parse_webhook_hit(raw_str, vector["signature"], vector["secret"])
            assert isinstance(hit, WebhookHit)
            assert str(hit.hit_id) == parsed["hit_id"]
            assert str(hit.monitor_id) == parsed["monitor_id"]
            assert hit.version_id == parsed["version_id"]
        else:
            with pytest.raises(WebhookSignatureError):
                parse_webhook_hit(raw_str, vector["signature"], vector["secret"])
    elif vector["kind"] == "test" and vector["valid"]:
        with pytest.raises(ValidationError):
            parse_webhook_hit(raw_str, vector["signature"], vector["secret"])


def test_webhook_rejects_uppercase_and_missing_signature() -> None:
    valid = _load_fixtures()["vectors"][0]
    assert verify_webhook_signature(valid["body"], valid["signature"].upper(), valid["secret"]) is (
        False
    )
    assert verify_webhook_signature(valid["body"], None, valid["secret"]) is False
    assert verify_webhook_signature(valid["body"], valid["signature"], "") is False

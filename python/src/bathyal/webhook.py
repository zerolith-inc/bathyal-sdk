from __future__ import annotations

import hashlib
import hmac
import re

from ._generated.models import WebhookHit
from .errors import WebhookSignatureError

_SIGNATURE_PREFIX = "sha256="
_LOWERCASE_HEX_64 = re.compile(r"^[0-9a-f]{64}$")


def verify_webhook_signature(
    raw_body: str | bytes,
    signature_header: str | None,
    secret: str,
) -> bool:
    """Verify an X-Signature header against raw_body using HMAC-SHA256."""
    if not signature_header or not secret or not signature_header.startswith(_SIGNATURE_PREFIX):
        return False
    provided_hex = signature_header.removeprefix(_SIGNATURE_PREFIX)
    if not _LOWERCASE_HEX_64.fullmatch(provided_hex):
        return False
    body_bytes = raw_body.encode("utf-8") if isinstance(raw_body, str) else raw_body
    expected_hex = hmac.new(
        secret.encode("utf-8"),
        body_bytes,
        hashlib.sha256,
    ).hexdigest()
    return hmac.compare_digest(provided_hex, expected_hex)


def parse_webhook_hit(
    raw_body: str | bytes,
    signature_header: str | None,
    secret: str,
) -> WebhookHit:
    """Verify the webhook signature first, then parse and validate a WebhookHit payload."""
    if not verify_webhook_signature(raw_body, signature_header, secret):
        raise WebhookSignatureError("Invalid webhook signature")
    return WebhookHit.model_validate_json(raw_body)

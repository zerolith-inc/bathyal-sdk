from __future__ import annotations

import json
import math
from datetime import datetime, timezone
from email.utils import parsedate_to_datetime

import httpx


class BathyalError(Exception):
    """Base exception for all Bathyal SDK errors."""

    def __init__(
        self,
        message: str,
        *,
        status: int | None = None,
        request_id: str | None = None,
    ) -> None:
        super().__init__(message)
        self.message = message
        self.status = status
        self.request_id = request_id


class AuthenticationError(BathyalError):
    """Raised on 401 responses or missing API key."""


class InsufficientBalanceError(BathyalError):
    """Raised on 402 responses."""


class ForbiddenError(BathyalError):
    """Raised on 403 responses."""


class NotFoundError(BathyalError):
    """Raised on 404 responses."""


class ConflictError(BathyalError):
    """Raised on 409 responses."""


class InvalidRequestError(BathyalError):
    """Raised on 400, 413, 415, and 422 responses."""


class ServerError(BathyalError):
    """Raised on 5xx responses."""


class BathyalConnectionError(BathyalError):
    """Raised when a network transport error occurs."""


class BathyalTimeoutError(BathyalError):
    """Raised when a request times out."""


class WebhookSignatureError(BathyalError):
    """Raised when webhook signature verification fails."""


class RateLimitError(BathyalError):
    """Raised on 429 responses."""

    def __init__(
        self,
        message: str,
        *,
        status: int | None = None,
        request_id: str | None = None,
        retry_after: float | None = None,
    ) -> None:
        super().__init__(message, status=status, request_id=request_id)
        self.retry_after = retry_after


def parse_retry_after(header_value: str | None) -> float | None:
    """Parse an HTTP Retry-After header (seconds or HTTP-date) into seconds."""
    if not header_value:
        return None
    trimmed = header_value.strip()
    if not trimmed:
        return None
    try:
        seconds = float(trimmed)
    except ValueError:
        pass
    else:
        if math.isfinite(seconds) and seconds >= 0:
            return seconds
        return None

    try:
        dt = parsedate_to_datetime(trimmed)
    except (TypeError, ValueError):
        return None
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=timezone.utc)
    delta = (dt - datetime.now(timezone.utc)).total_seconds()
    return max(0.0, delta)


def _extract_error_message(response: httpx.Response) -> str:
    body_text = response.text
    try:
        parsed = json.loads(body_text)
    except ValueError:
        parsed = None
    if isinstance(parsed, dict):
        err = parsed.get("error")
        if isinstance(err, str) and err.strip():
            return err.strip()
    stripped = body_text.strip()
    if stripped:
        return stripped
    return f"HTTP {response.status_code}"


def error_from_response(response: httpx.Response) -> BathyalError:
    """Map an error HTTP response to a typed BathyalError subclass."""
    status = response.status_code
    message = _extract_error_message(response)
    request_id = response.headers.get("x-request-id")

    if status in (400, 413, 415, 422):
        return InvalidRequestError(message, status=status, request_id=request_id)
    if status == 401:
        return AuthenticationError(message, status=status, request_id=request_id)
    if status == 402:
        return InsufficientBalanceError(message, status=status, request_id=request_id)
    if status == 403:
        return ForbiddenError(message, status=status, request_id=request_id)
    if status == 404:
        return NotFoundError(message, status=status, request_id=request_id)
    if status == 409:
        return ConflictError(message, status=status, request_id=request_id)
    if status == 429:
        retry_after = parse_retry_after(response.headers.get("retry-after"))
        return RateLimitError(
            message,
            status=status,
            request_id=request_id,
            retry_after=retry_after,
        )
    if status >= 500:
        return ServerError(message, status=status, request_id=request_id)
    return BathyalError(message, status=status, request_id=request_id)

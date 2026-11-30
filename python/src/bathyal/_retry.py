from __future__ import annotations

import os
from collections.abc import Sequence
from datetime import datetime
from typing import Any

import httpx

from ._generated.models import (
    CreateMonitorRequest,
    ExcerptsConfig,
    ExtractRequest,
    ExtractType,
    FetchRequest,
    HitDeliveryStatus,
    MonitorFilters,
    MonitorKind,
    MutableMonitorStatus,
    Network,
    SearchMode,
    SearchRequest,
    SiteKind,
    UpdateMonitorRequest,
)
from ._version import __version__
from .errors import AuthenticationError, BathyalError, RateLimitError, parse_retry_after

DEFAULT_BASE_URL = "https://api.bathyal.ai"
DEFAULT_TIMEOUT = 70.0
DEFAULT_MAX_RETRIES = 2
INITIAL_BACKOFF_SECONDS = 0.5
MAX_BACKOFF_SECONDS = 8.0
MAX_PAGE_LIMIT = 100


def resolve_api_key(api_key: str | None) -> str:
    resolved = api_key if api_key is not None else os.environ.get("BATHYAL_API_KEY")
    if not resolved or not resolved.strip():
        raise AuthenticationError("Missing Bathyal API key. Pass api_key or set BATHYAL_API_KEY.")
    return resolved


def validate_client_options(timeout: float, max_retries: int) -> None:
    if isinstance(timeout, bool) or timeout <= 0:
        raise ValueError("timeout must be a positive number of seconds")
    if isinstance(max_retries, bool) or not isinstance(max_retries, int) or max_retries < 0:
        raise ValueError("max_retries must be a non-negative integer")


def validate_max_items(max_items: int) -> None:
    if isinstance(max_items, bool) or not isinstance(max_items, int) or max_items < 0:
        raise ValueError("max_items must be a non-negative integer")


def build_default_headers(api_key: str) -> dict[str, str]:
    return {
        "Authorization": f"Bearer {api_key}",
        "User-Agent": f"bathyal-python/{__version__}",
    }


def should_retry_status(status: int, *, idempotent: bool) -> bool:
    if status == 429:
        return True
    if status in (502, 504):
        return False
    if idempotent and status in (500, 503):
        return True
    return False


def backoff_delay_seconds(attempt: int) -> float:
    return min(INITIAL_BACKOFF_SECONDS * (2**attempt), MAX_BACKOFF_SECONDS)


def retry_delay_seconds(
    attempt: int,
    error: BathyalError | None = None,
    response: httpx.Response | None = None,
) -> float:
    if isinstance(error, RateLimitError) and error.retry_after is not None:
        return error.retry_after
    if response is not None and response.status_code == 503:
        retry_after = parse_retry_after(response.headers.get("retry-after"))
        if retry_after is not None:
            return retry_after
    return backoff_delay_seconds(attempt)


def build_search_body(
    query: str | None = None,
    *,
    objective: str | None = None,
    mode: SearchMode | str | None = None,
    excerpts: ExcerptsConfig | dict[str, Any] | None = None,
    alive: bool | None = None,
    as_of: datetime | str | None = None,
    cursor: str | None = None,
    kind: Sequence[SiteKind | str] | None = None,
    lang: Sequence[str] | None = None,
    limit: int | None = None,
    network: Sequence[Network | str] | None = None,
    since: datetime | str | None = None,
    site_id: int | None = None,
    until: datetime | str | None = None,
) -> dict[str, Any]:
    req = SearchRequest.model_validate(
        {
            "query": query,
            "objective": objective,
            "mode": mode,
            "excerpts": excerpts,
            "alive": alive,
            "as_of": as_of,
            "cursor": cursor,
            "kind": list(kind) if kind is not None else None,
            "lang": list(lang) if lang is not None else None,
            "limit": limit,
            "network": list(network) if network is not None else None,
            "since": since,
            "site_id": site_id,
            "until": until,
        }
    )
    return req.model_dump(mode="json", exclude_none=True)


def build_fetch_body(
    url: str,
    *,
    as_of: datetime | str | None = None,
) -> dict[str, Any]:
    req = FetchRequest.model_validate({"url": url, "as_of": as_of})
    return req.model_dump(mode="json", exclude_none=True)


def build_extract_body(
    *,
    url: str | None = None,
    version_id: int | None = None,
    as_of: datetime | str | None = None,
    types: Sequence[ExtractType | str] | None = None,
) -> dict[str, Any]:
    req = ExtractRequest.model_validate(
        {
            "url": url,
            "version_id": version_id,
            "as_of": as_of,
            "types": list(types) if types is not None else None,
        }
    )
    return req.model_dump(mode="json", exclude_none=True)


def build_create_monitor_body(
    *,
    kind: MonitorKind | str,
    pattern: str,
    name: str | None = None,
    filters: MonitorFilters | dict[str, Any] | None = None,
    webhook_url: str | None = None,
    backfill_days: int | None = None,
) -> dict[str, Any]:
    req = CreateMonitorRequest.model_validate(
        {
            "kind": kind,
            "pattern": pattern,
            "name": name,
            "filters": filters,
            "webhook_url": webhook_url,
            "backfill_days": backfill_days,
        }
    )
    return req.model_dump(mode="json", exclude_none=True)


def build_update_monitor_body(
    *,
    status: MutableMonitorStatus | str | None = None,
    webhook_url: str | None = None,
) -> dict[str, Any]:
    req = UpdateMonitorRequest.model_validate(
        {
            "status": status,
            "webhook_url": webhook_url,
        }
    )
    return req.model_dump(mode="json", exclude_none=True)


def build_hits_query(
    *,
    limit: int | None = None,
    delivery_status: HitDeliveryStatus | str | None = None,
    cursor: str | None = None,
) -> dict[str, Any]:
    params: dict[str, Any] = {}
    if limit is not None:
        params["limit"] = limit
    if delivery_status is not None:
        params["delivery_status"] = HitDeliveryStatus(delivery_status).value
    if cursor is not None:
        params["cursor"] = cursor
    return params

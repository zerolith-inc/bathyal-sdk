from __future__ import annotations

import asyncio
import time
from collections.abc import AsyncIterator, Awaitable, Callable, Iterator, Sequence
from datetime import datetime
from typing import Any, TypeVar
from uuid import UUID

import httpx
from pydantic import BaseModel, ValidationError

from ._generated.models import (
    CreateMonitorResponse,
    ExcerptsConfig,
    ExtractResponse,
    ExtractType,
    FetchResult,
    Hit,
    HitDeliveryStatus,
    HitsResponse,
    MonitorFilters,
    MonitorKind,
    MonitorsResponse,
    MutableMonitorStatus,
    Network,
    RotateSecretResponse,
    SearchMode,
    SearchResponse,
    SearchResult,
    SiteKind,
    TestWebhookResponse,
    UpdateMonitorResponse,
    VersionDetail,
)
from ._retry import (
    DEFAULT_BASE_URL,
    DEFAULT_MAX_RETRIES,
    DEFAULT_TIMEOUT,
    MAX_PAGE_LIMIT,
    backoff_delay_seconds,
    build_create_monitor_body,
    build_default_headers,
    build_extract_body,
    build_fetch_body,
    build_hits_query,
    build_search_body,
    build_update_monitor_body,
    resolve_api_key,
    retry_delay_seconds,
    should_retry_status,
    validate_client_options,
    validate_max_items,
)
from .errors import (
    BathyalConnectionError,
    BathyalError,
    BathyalTimeoutError,
    error_from_response,
)

_MAX_PARSE_ERROR_PREVIEW = 200
_ModelT = TypeVar("_ModelT", bound=BaseModel)
_ItemT = TypeVar("_ItemT")


def _format_body_preview(text: str) -> str:
    trimmed = text.strip()
    if len(trimmed) <= _MAX_PARSE_ERROR_PREVIEW:
        return trimmed
    return f"{trimmed[:_MAX_PARSE_ERROR_PREVIEW]}..."


def _parse_json_model(response: httpx.Response, model: type[_ModelT]) -> _ModelT:
    try:
        return model.model_validate_json(response.content)
    except ValidationError as exc:
        preview = _format_body_preview(response.text)
        suffix = f": {preview}" if preview else ""
        raise BathyalError(
            f"Failed to parse JSON response (HTTP {response.status_code}){suffix}",
            status=response.status_code,
            request_id=response.headers.get("x-request-id"),
        ) from exc


def _expect_no_content(response: httpx.Response) -> None:
    if response.status_code != 204:
        preview = _format_body_preview(response.text)
        suffix = f": {preview}" if preview else ""
        raise BathyalError(
            f"Expected HTTP 204 No Content, got HTTP {response.status_code}{suffix}",
            status=response.status_code,
            request_id=response.headers.get("x-request-id"),
        )


def _paginate_sync(
    *,
    max_items: int,
    limit: int | None,
    cursor: str | None,
    fetch_page: Callable[[int, str | None], tuple[Sequence[_ItemT], str | None]],
) -> Iterator[_ItemT]:
    validate_max_items(max_items)
    if max_items == 0:
        return

    yielded = 0
    next_cursor = cursor
    while yielded < max_items:
        remaining = max_items - yielded
        page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
        items, page_cursor = fetch_page(page_limit, next_cursor)
        if not items:
            return
        for item in items:
            yield item
            yielded += 1
            if yielded >= max_items:
                return
        if not page_cursor:
            return
        next_cursor = page_cursor


async def _paginate_async(
    *,
    max_items: int,
    limit: int | None,
    cursor: str | None,
    fetch_page: Callable[[int, str | None], Awaitable[tuple[Sequence[_ItemT], str | None]]],
) -> AsyncIterator[_ItemT]:
    validate_max_items(max_items)
    if max_items == 0:
        return

    yielded = 0
    next_cursor = cursor
    while yielded < max_items:
        remaining = max_items - yielded
        page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
        items, page_cursor = await fetch_page(page_limit, next_cursor)
        if not items:
            return
        for item in items:
            yield item
            yielded += 1
            if yielded >= max_items:
                return
        if not page_cursor:
            return
        next_cursor = page_cursor


class Bathyal:
    """Synchronous client for the Bathyal API."""

    def __init__(
        self,
        *,
        api_key: str | None = None,
        base_url: str = DEFAULT_BASE_URL,
        timeout: float = DEFAULT_TIMEOUT,
        max_retries: int = DEFAULT_MAX_RETRIES,
        transport: httpx.BaseTransport | None = None,
    ) -> None:
        resolved_key = resolve_api_key(api_key)
        validate_client_options(timeout, max_retries)
        self._max_retries = max_retries
        self._client = httpx.Client(
            base_url=base_url.rstrip("/"),
            headers=build_default_headers(resolved_key),
            timeout=timeout,
            transport=transport,
        )

    def close(self) -> None:
        self._client.close()

    def __enter__(self) -> Bathyal:
        return self

    def __exit__(self, *_args: object) -> None:
        self.close()

    def _request(
        self,
        method: str,
        path: str,
        *,
        idempotent: bool,
        json: dict[str, Any] | None = None,
        params: dict[str, Any] | None = None,
        headers: dict[str, str] | None = None,
    ) -> httpx.Response:
        for attempt in range(self._max_retries + 1):
            try:
                response = self._client.request(
                    method,
                    path,
                    json=json,
                    params=params,
                    headers=headers,
                )
            except httpx.TimeoutException as exc:
                err: BathyalError = BathyalTimeoutError(str(exc))
                if idempotent and attempt < self._max_retries:
                    time.sleep(backoff_delay_seconds(attempt))
                    continue
                raise err from exc
            except httpx.TransportError as exc:
                err = BathyalConnectionError(str(exc))
                if idempotent and attempt < self._max_retries:
                    time.sleep(backoff_delay_seconds(attempt))
                    continue
                raise err from exc

            if response.is_success:
                return response

            err = error_from_response(response)
            if attempt < self._max_retries and should_retry_status(
                response.status_code, idempotent=idempotent
            ):
                time.sleep(retry_delay_seconds(attempt, err))
                continue
            raise err

        raise BathyalError("Request failed after retries")

    def search(
        self,
        query: str | None = None,
        *,
        objective: str | None = None,
        mode: SearchMode | str | None = None,
        excerpts: ExcerptsConfig | dict[str, Any] | bool | None = None,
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
    ) -> SearchResponse:
        body = build_search_body(
            query,
            objective=objective,
            mode=mode,
            excerpts=excerpts,
            alive=alive,
            as_of=as_of,
            cursor=cursor,
            kind=kind,
            lang=lang,
            limit=limit,
            network=network,
            since=since,
            site_id=site_id,
            until=until,
        )
        response = self._request("POST", "/v1/search", idempotent=True, json=body)
        return _parse_json_model(response, SearchResponse)

    def fetch(
        self,
        url: str,
        *,
        as_of: datetime | str | None = None,
    ) -> FetchResult:
        body = build_fetch_body(url, as_of=as_of)
        response = self._request("POST", "/v1/fetch", idempotent=True, json=body)
        return _parse_json_model(response, FetchResult)

    def extract(
        self,
        *,
        url: str | None = None,
        version_id: int | None = None,
        as_of: datetime | str | None = None,
        types: Sequence[ExtractType | str] | None = None,
    ) -> ExtractResponse:
        body = build_extract_body(
            url=url,
            version_id=version_id,
            as_of=as_of,
            types=types,
        )
        response = self._request("POST", "/v1/extract", idempotent=True, json=body)
        return _parse_json_model(response, ExtractResponse)

    def get_version(self, version_id: int) -> VersionDetail:
        response = self._request(
            "GET",
            f"/v1/versions/{version_id}",
            idempotent=True,
            headers={"Accept": "application/json"},
        )
        return _parse_json_model(response, VersionDetail)

    def get_version_markdown(self, version_id: int) -> str:
        response = self._request(
            "GET",
            f"/v1/versions/{version_id}",
            idempotent=True,
            headers={"Accept": "text/markdown"},
        )
        return response.text

    def create_monitor(
        self,
        *,
        kind: MonitorKind | str,
        pattern: str,
        name: str | None = None,
        filters: MonitorFilters | dict[str, Any] | None = None,
        webhook_url: str | None = None,
        backfill_days: int | None = None,
    ) -> CreateMonitorResponse:
        body = build_create_monitor_body(
            kind=kind,
            pattern=pattern,
            name=name,
            filters=filters,
            webhook_url=webhook_url,
            backfill_days=backfill_days,
        )
        response = self._request("POST", "/v1/monitors", idempotent=False, json=body)
        return _parse_json_model(response, CreateMonitorResponse)

    def list_monitors(self) -> MonitorsResponse:
        response = self._request("GET", "/v1/monitors", idempotent=True)
        return _parse_json_model(response, MonitorsResponse)

    def update_monitor(
        self,
        monitor_id: str | UUID,
        *,
        status: MutableMonitorStatus | str | None = None,
        webhook_url: str | None = None,
    ) -> UpdateMonitorResponse:
        body = build_update_monitor_body(status=status, webhook_url=webhook_url)
        response = self._request(
            "PATCH",
            f"/v1/monitors/{monitor_id}",
            idempotent=False,
            json=body,
        )
        return _parse_json_model(response, UpdateMonitorResponse)

    def delete_monitor(self, monitor_id: str | UUID) -> None:
        response = self._request("DELETE", f"/v1/monitors/{monitor_id}", idempotent=True)
        _expect_no_content(response)

    def rotate_monitor_secret(self, monitor_id: str | UUID) -> RotateSecretResponse:
        response = self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/rotate-secret",
            idempotent=False,
        )
        return _parse_json_model(response, RotateSecretResponse)

    def test_monitor_webhook(self, monitor_id: str | UUID) -> TestWebhookResponse:
        response = self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/test",
            idempotent=False,
        )
        return _parse_json_model(response, TestWebhookResponse)

    def list_monitor_hits(
        self,
        monitor_id: str | UUID,
        *,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> HitsResponse:
        params = build_hits_query(limit=limit, delivery_status=delivery_status, cursor=cursor)
        response = self._request(
            "GET",
            f"/v1/monitors/{monitor_id}/hits",
            idempotent=True,
            params=params or None,
        )
        return _parse_json_model(response, HitsResponse)

    def list_hits(
        self,
        *,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> HitsResponse:
        params = build_hits_query(limit=limit, delivery_status=delivery_status, cursor=cursor)
        response = self._request(
            "GET",
            "/v1/hits",
            idempotent=True,
            params=params or None,
        )
        return _parse_json_model(response, HitsResponse)

    def redeliver_hit(self, monitor_id: str | UUID, hit_id: str | UUID) -> Hit:
        response = self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/hits/{hit_id}/redeliver",
            idempotent=False,
        )
        return _parse_json_model(response, Hit)

    def search_iter(
        self,
        query: str | None = None,
        *,
        max_items: int,
        objective: str | None = None,
        mode: SearchMode | str | None = None,
        excerpts: ExcerptsConfig | dict[str, Any] | bool | None = None,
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
    ) -> Iterator[SearchResult]:
        def fetch_page(
            page_limit: int, next_cursor: str | None
        ) -> tuple[Sequence[SearchResult], str | None]:
            page = self.search(
                query,
                objective=objective,
                mode=mode,
                excerpts=excerpts,
                alive=alive,
                as_of=as_of,
                cursor=next_cursor,
                kind=kind,
                lang=lang,
                limit=page_limit,
                network=network,
                since=since,
                site_id=site_id,
                until=until,
            )
            return page.results, page.cursor

        yield from _paginate_sync(
            max_items=max_items,
            limit=limit,
            cursor=cursor,
            fetch_page=fetch_page,
        )

    def list_hits_iter(
        self,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> Iterator[Hit]:
        def fetch_page(
            page_limit: int, next_cursor: str | None
        ) -> tuple[Sequence[Hit], str | None]:
            page = self.list_hits(
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            return page.hits, page.cursor

        yield from _paginate_sync(
            max_items=max_items,
            limit=limit,
            cursor=cursor,
            fetch_page=fetch_page,
        )

    def list_monitor_hits_iter(
        self,
        monitor_id: str | UUID,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> Iterator[Hit]:
        def fetch_page(
            page_limit: int, next_cursor: str | None
        ) -> tuple[Sequence[Hit], str | None]:
            page = self.list_monitor_hits(
                monitor_id,
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            return page.hits, page.cursor

        yield from _paginate_sync(
            max_items=max_items,
            limit=limit,
            cursor=cursor,
            fetch_page=fetch_page,
        )


class AsyncBathyal:
    """Asynchronous client for the Bathyal API."""

    def __init__(
        self,
        *,
        api_key: str | None = None,
        base_url: str = DEFAULT_BASE_URL,
        timeout: float = DEFAULT_TIMEOUT,
        max_retries: int = DEFAULT_MAX_RETRIES,
        transport: httpx.AsyncBaseTransport | None = None,
    ) -> None:
        resolved_key = resolve_api_key(api_key)
        validate_client_options(timeout, max_retries)
        self._max_retries = max_retries
        self._client = httpx.AsyncClient(
            base_url=base_url.rstrip("/"),
            headers=build_default_headers(resolved_key),
            timeout=timeout,
            transport=transport,
        )

    async def aclose(self) -> None:
        await self._client.aclose()

    async def __aenter__(self) -> AsyncBathyal:
        return self

    async def __aexit__(self, *_args: object) -> None:
        await self.aclose()

    async def _request(
        self,
        method: str,
        path: str,
        *,
        idempotent: bool,
        json: dict[str, Any] | None = None,
        params: dict[str, Any] | None = None,
        headers: dict[str, str] | None = None,
    ) -> httpx.Response:
        for attempt in range(self._max_retries + 1):
            try:
                response = await self._client.request(
                    method,
                    path,
                    json=json,
                    params=params,
                    headers=headers,
                )
            except httpx.TimeoutException as exc:
                err: BathyalError = BathyalTimeoutError(str(exc))
                if idempotent and attempt < self._max_retries:
                    await asyncio.sleep(backoff_delay_seconds(attempt))
                    continue
                raise err from exc
            except httpx.TransportError as exc:
                err = BathyalConnectionError(str(exc))
                if idempotent and attempt < self._max_retries:
                    await asyncio.sleep(backoff_delay_seconds(attempt))
                    continue
                raise err from exc

            if response.is_success:
                return response

            err = error_from_response(response)
            if attempt < self._max_retries and should_retry_status(
                response.status_code, idempotent=idempotent
            ):
                await asyncio.sleep(retry_delay_seconds(attempt, err))
                continue
            raise err

        raise BathyalError("Request failed after retries")

    async def search(
        self,
        query: str | None = None,
        *,
        objective: str | None = None,
        mode: SearchMode | str | None = None,
        excerpts: ExcerptsConfig | dict[str, Any] | bool | None = None,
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
    ) -> SearchResponse:
        body = build_search_body(
            query,
            objective=objective,
            mode=mode,
            excerpts=excerpts,
            alive=alive,
            as_of=as_of,
            cursor=cursor,
            kind=kind,
            lang=lang,
            limit=limit,
            network=network,
            since=since,
            site_id=site_id,
            until=until,
        )
        response = await self._request("POST", "/v1/search", idempotent=True, json=body)
        return _parse_json_model(response, SearchResponse)

    async def fetch(
        self,
        url: str,
        *,
        as_of: datetime | str | None = None,
    ) -> FetchResult:
        body = build_fetch_body(url, as_of=as_of)
        response = await self._request("POST", "/v1/fetch", idempotent=True, json=body)
        return _parse_json_model(response, FetchResult)

    async def extract(
        self,
        *,
        url: str | None = None,
        version_id: int | None = None,
        as_of: datetime | str | None = None,
        types: Sequence[ExtractType | str] | None = None,
    ) -> ExtractResponse:
        body = build_extract_body(
            url=url,
            version_id=version_id,
            as_of=as_of,
            types=types,
        )
        response = await self._request("POST", "/v1/extract", idempotent=True, json=body)
        return _parse_json_model(response, ExtractResponse)

    async def get_version(self, version_id: int) -> VersionDetail:
        response = await self._request(
            "GET",
            f"/v1/versions/{version_id}",
            idempotent=True,
            headers={"Accept": "application/json"},
        )
        return _parse_json_model(response, VersionDetail)

    async def get_version_markdown(self, version_id: int) -> str:
        response = await self._request(
            "GET",
            f"/v1/versions/{version_id}",
            idempotent=True,
            headers={"Accept": "text/markdown"},
        )
        return response.text

    async def create_monitor(
        self,
        *,
        kind: MonitorKind | str,
        pattern: str,
        name: str | None = None,
        filters: MonitorFilters | dict[str, Any] | None = None,
        webhook_url: str | None = None,
        backfill_days: int | None = None,
    ) -> CreateMonitorResponse:
        body = build_create_monitor_body(
            kind=kind,
            pattern=pattern,
            name=name,
            filters=filters,
            webhook_url=webhook_url,
            backfill_days=backfill_days,
        )
        response = await self._request("POST", "/v1/monitors", idempotent=False, json=body)
        return _parse_json_model(response, CreateMonitorResponse)

    async def list_monitors(self) -> MonitorsResponse:
        response = await self._request("GET", "/v1/monitors", idempotent=True)
        return _parse_json_model(response, MonitorsResponse)

    async def update_monitor(
        self,
        monitor_id: str | UUID,
        *,
        status: MutableMonitorStatus | str | None = None,
        webhook_url: str | None = None,
    ) -> UpdateMonitorResponse:
        body = build_update_monitor_body(status=status, webhook_url=webhook_url)
        response = await self._request(
            "PATCH",
            f"/v1/monitors/{monitor_id}",
            idempotent=False,
            json=body,
        )
        return _parse_json_model(response, UpdateMonitorResponse)

    async def delete_monitor(self, monitor_id: str | UUID) -> None:
        response = await self._request("DELETE", f"/v1/monitors/{monitor_id}", idempotent=True)
        _expect_no_content(response)

    async def rotate_monitor_secret(self, monitor_id: str | UUID) -> RotateSecretResponse:
        response = await self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/rotate-secret",
            idempotent=False,
        )
        return _parse_json_model(response, RotateSecretResponse)

    async def test_monitor_webhook(self, monitor_id: str | UUID) -> TestWebhookResponse:
        response = await self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/test",
            idempotent=False,
        )
        return _parse_json_model(response, TestWebhookResponse)

    async def list_monitor_hits(
        self,
        monitor_id: str | UUID,
        *,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> HitsResponse:
        params = build_hits_query(limit=limit, delivery_status=delivery_status, cursor=cursor)
        response = await self._request(
            "GET",
            f"/v1/monitors/{monitor_id}/hits",
            idempotent=True,
            params=params or None,
        )
        return _parse_json_model(response, HitsResponse)

    async def list_hits(
        self,
        *,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> HitsResponse:
        params = build_hits_query(limit=limit, delivery_status=delivery_status, cursor=cursor)
        response = await self._request(
            "GET",
            "/v1/hits",
            idempotent=True,
            params=params or None,
        )
        return _parse_json_model(response, HitsResponse)

    async def redeliver_hit(self, monitor_id: str | UUID, hit_id: str | UUID) -> Hit:
        response = await self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/hits/{hit_id}/redeliver",
            idempotent=False,
        )
        return _parse_json_model(response, Hit)

    async def search_iter(
        self,
        query: str | None = None,
        *,
        max_items: int,
        objective: str | None = None,
        mode: SearchMode | str | None = None,
        excerpts: ExcerptsConfig | dict[str, Any] | bool | None = None,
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
    ) -> AsyncIterator[SearchResult]:
        async def fetch_page(
            page_limit: int, next_cursor: str | None
        ) -> tuple[Sequence[SearchResult], str | None]:
            page = await self.search(
                query,
                objective=objective,
                mode=mode,
                excerpts=excerpts,
                alive=alive,
                as_of=as_of,
                cursor=next_cursor,
                kind=kind,
                lang=lang,
                limit=page_limit,
                network=network,
                since=since,
                site_id=site_id,
                until=until,
            )
            return page.results, page.cursor

        async for item in _paginate_async(
            max_items=max_items,
            limit=limit,
            cursor=cursor,
            fetch_page=fetch_page,
        ):
            yield item

    async def list_hits_iter(
        self,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> AsyncIterator[Hit]:
        async def fetch_page(
            page_limit: int, next_cursor: str | None
        ) -> tuple[Sequence[Hit], str | None]:
            page = await self.list_hits(
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            return page.hits, page.cursor

        async for hit in _paginate_async(
            max_items=max_items,
            limit=limit,
            cursor=cursor,
            fetch_page=fetch_page,
        ):
            yield hit

    async def list_monitor_hits_iter(
        self,
        monitor_id: str | UUID,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> AsyncIterator[Hit]:
        async def fetch_page(
            page_limit: int, next_cursor: str | None
        ) -> tuple[Sequence[Hit], str | None]:
            page = await self.list_monitor_hits(
                monitor_id,
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            return page.hits, page.cursor

        async for hit in _paginate_async(
            max_items=max_items,
            limit=limit,
            cursor=cursor,
            fetch_page=fetch_page,
        ):
            yield hit

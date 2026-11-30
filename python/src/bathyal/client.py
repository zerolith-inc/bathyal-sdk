from __future__ import annotations

import asyncio
import time
from collections.abc import AsyncIterator, Iterator, Sequence
from datetime import datetime
from typing import Any
from uuid import UUID

import httpx

from ._generated.models import (
    CreateMonitorResponse,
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
        http_client: httpx.Client | None = None,
    ) -> None:
        resolved_key = resolve_api_key(api_key)
        validate_client_options(timeout, max_retries)
        self._base_url = base_url.rstrip("/")
        self._max_retries = max_retries
        self._default_headers = build_default_headers(resolved_key)
        self._owns_client = http_client is None
        if http_client is not None:
            self._client = http_client
        else:
            self._client = httpx.Client(
                base_url=self._base_url,
                headers=self._default_headers,
                timeout=timeout,
                transport=transport,
            )

    def close(self) -> None:
        if self._owns_client:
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
        merged_headers = {**self._default_headers, **(headers or {})}
        url = path if str(self._client.base_url) else f"{self._base_url}{path}"
        for attempt in range(self._max_retries + 1):
            try:
                response = self._client.request(
                    method,
                    url,
                    json=json,
                    params=params,
                    headers=merged_headers,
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
        query: str,
        *,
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
        return SearchResponse.model_validate_json(response.content)

    def fetch(
        self,
        url: str,
        *,
        as_of: datetime | str | None = None,
    ) -> FetchResult:
        body = build_fetch_body(url, as_of=as_of)
        response = self._request("POST", "/v1/fetch", idempotent=True, json=body)
        return FetchResult.model_validate_json(response.content)

    def get_version(self, version_id: int) -> VersionDetail:
        response = self._request(
            "GET",
            f"/v1/versions/{version_id}",
            idempotent=True,
            headers={"Accept": "application/json"},
        )
        return VersionDetail.model_validate_json(response.content)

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
        return CreateMonitorResponse.model_validate_json(response.content)

    def list_monitors(self) -> MonitorsResponse:
        response = self._request("GET", "/v1/monitors", idempotent=True)
        return MonitorsResponse.model_validate_json(response.content)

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
        return UpdateMonitorResponse.model_validate_json(response.content)

    def delete_monitor(self, monitor_id: str | UUID) -> None:
        self._request("DELETE", f"/v1/monitors/{monitor_id}", idempotent=True)

    def rotate_monitor_secret(self, monitor_id: str | UUID) -> RotateSecretResponse:
        response = self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/rotate-secret",
            idempotent=False,
        )
        return RotateSecretResponse.model_validate_json(response.content)

    def test_monitor_webhook(self, monitor_id: str | UUID) -> TestWebhookResponse:
        response = self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/test",
            idempotent=False,
        )
        return TestWebhookResponse.model_validate_json(response.content)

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
        return HitsResponse.model_validate_json(response.content)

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
        return HitsResponse.model_validate_json(response.content)

    def redeliver_hit(self, monitor_id: str | UUID, hit_id: str | UUID) -> Hit:
        response = self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/hits/{hit_id}/redeliver",
            idempotent=False,
        )
        return Hit.model_validate_json(response.content)

    def search_iter(
        self,
        query: str,
        *,
        max_items: int,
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
        validate_max_items(max_items)
        if max_items == 0:
            return

        yielded = 0
        next_cursor = cursor
        while yielded < max_items:
            remaining = max_items - yielded
            page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
            page = self.search(
                query,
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
            if not page.results:
                return
            for item in page.results:
                yield item
                yielded += 1
                if yielded >= max_items:
                    return
            if not page.cursor:
                return
            next_cursor = page.cursor

    def list_hits_iter(
        self,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> Iterator[Hit]:
        validate_max_items(max_items)
        if max_items == 0:
            return

        yielded = 0
        next_cursor = cursor
        while yielded < max_items:
            remaining = max_items - yielded
            page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
            page = self.list_hits(
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            if not page.hits:
                return
            for hit in page.hits:
                yield hit
                yielded += 1
                if yielded >= max_items:
                    return
            if not page.cursor:
                return
            next_cursor = page.cursor

    def list_monitor_hits_iter(
        self,
        monitor_id: str | UUID,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> Iterator[Hit]:
        validate_max_items(max_items)
        if max_items == 0:
            return

        yielded = 0
        next_cursor = cursor
        while yielded < max_items:
            remaining = max_items - yielded
            page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
            page = self.list_monitor_hits(
                monitor_id,
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            if not page.hits:
                return
            for hit in page.hits:
                yield hit
                yielded += 1
                if yielded >= max_items:
                    return
            if not page.cursor:
                return
            next_cursor = page.cursor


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
        http_client: httpx.AsyncClient | None = None,
    ) -> None:
        resolved_key = resolve_api_key(api_key)
        validate_client_options(timeout, max_retries)
        self._base_url = base_url.rstrip("/")
        self._max_retries = max_retries
        self._default_headers = build_default_headers(resolved_key)
        self._owns_client = http_client is None
        if http_client is not None:
            self._client = http_client
        else:
            self._client = httpx.AsyncClient(
                base_url=self._base_url,
                headers=self._default_headers,
                timeout=timeout,
                transport=transport,
            )

    async def aclose(self) -> None:
        if self._owns_client:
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
        merged_headers = {**self._default_headers, **(headers or {})}
        url = path if str(self._client.base_url) else f"{self._base_url}{path}"
        for attempt in range(self._max_retries + 1):
            try:
                response = await self._client.request(
                    method,
                    url,
                    json=json,
                    params=params,
                    headers=merged_headers,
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
        query: str,
        *,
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
        return SearchResponse.model_validate_json(response.content)

    async def fetch(
        self,
        url: str,
        *,
        as_of: datetime | str | None = None,
    ) -> FetchResult:
        body = build_fetch_body(url, as_of=as_of)
        response = await self._request("POST", "/v1/fetch", idempotent=True, json=body)
        return FetchResult.model_validate_json(response.content)

    async def get_version(self, version_id: int) -> VersionDetail:
        response = await self._request(
            "GET",
            f"/v1/versions/{version_id}",
            idempotent=True,
            headers={"Accept": "application/json"},
        )
        return VersionDetail.model_validate_json(response.content)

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
        return CreateMonitorResponse.model_validate_json(response.content)

    async def list_monitors(self) -> MonitorsResponse:
        response = await self._request("GET", "/v1/monitors", idempotent=True)
        return MonitorsResponse.model_validate_json(response.content)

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
        return UpdateMonitorResponse.model_validate_json(response.content)

    async def delete_monitor(self, monitor_id: str | UUID) -> None:
        await self._request("DELETE", f"/v1/monitors/{monitor_id}", idempotent=True)

    async def rotate_monitor_secret(self, monitor_id: str | UUID) -> RotateSecretResponse:
        response = await self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/rotate-secret",
            idempotent=False,
        )
        return RotateSecretResponse.model_validate_json(response.content)

    async def test_monitor_webhook(self, monitor_id: str | UUID) -> TestWebhookResponse:
        response = await self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/test",
            idempotent=False,
        )
        return TestWebhookResponse.model_validate_json(response.content)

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
        return HitsResponse.model_validate_json(response.content)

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
        return HitsResponse.model_validate_json(response.content)

    async def redeliver_hit(self, monitor_id: str | UUID, hit_id: str | UUID) -> Hit:
        response = await self._request(
            "POST",
            f"/v1/monitors/{monitor_id}/hits/{hit_id}/redeliver",
            idempotent=False,
        )
        return Hit.model_validate_json(response.content)

    async def search_iter(
        self,
        query: str,
        *,
        max_items: int,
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
        validate_max_items(max_items)
        if max_items == 0:
            return

        yielded = 0
        next_cursor = cursor
        while yielded < max_items:
            remaining = max_items - yielded
            page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
            page = await self.search(
                query,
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
            if not page.results:
                return
            for item in page.results:
                yield item
                yielded += 1
                if yielded >= max_items:
                    return
            if not page.cursor:
                return
            next_cursor = page.cursor

    async def list_hits_iter(
        self,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> AsyncIterator[Hit]:
        validate_max_items(max_items)
        if max_items == 0:
            return

        yielded = 0
        next_cursor = cursor
        while yielded < max_items:
            remaining = max_items - yielded
            page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
            page = await self.list_hits(
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            if not page.hits:
                return
            for hit in page.hits:
                yield hit
                yielded += 1
                if yielded >= max_items:
                    return
            if not page.cursor:
                return
            next_cursor = page.cursor

    async def list_monitor_hits_iter(
        self,
        monitor_id: str | UUID,
        *,
        max_items: int,
        limit: int | None = None,
        delivery_status: HitDeliveryStatus | str | None = None,
        cursor: str | None = None,
    ) -> AsyncIterator[Hit]:
        validate_max_items(max_items)
        if max_items == 0:
            return

        yielded = 0
        next_cursor = cursor
        while yielded < max_items:
            remaining = max_items - yielded
            page_limit = min(limit if limit is not None else remaining, remaining, MAX_PAGE_LIMIT)
            page = await self.list_monitor_hits(
                monitor_id,
                limit=page_limit,
                delivery_status=delivery_status,
                cursor=next_cursor,
            )
            if not page.hits:
                return
            for hit in page.hits:
                yield hit
                yielded += 1
                if yielded >= max_items:
                    return
            if not page.cursor:
                return
            next_cursor = page.cursor

from __future__ import annotations

import asyncio
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import httpx
import pytest

from bathyal import (
    AsyncBathyal,
    AuthenticationError,
    Bathyal,
    BathyalConnectionError,
    BathyalError,
    BathyalTimeoutError,
    ConflictError,
    CreateMonitorResponse,
    ExcerptsConfig,
    ExtractResponse,
    FetchResult,
    ForbiddenError,
    Hit,
    HitsResponse,
    InsufficientBalanceError,
    InvalidRequestError,
    MonitorsResponse,
    NotFoundError,
    RateLimitError,
    RotateSecretResponse,
    SearchResponse,
    ServerError,
    UpdateMonitorResponse,
    VersionDetail,
    __version__,
)
from bathyal import TestWebhookResponse as WebhookTestResult

SAMPLE_SEARCH_PLAN = {
    "mode": "keyword",
    "queries": ["example.com"],
    "identifiers": [{"kind": "domain", "value": "example.com"}],
    "reranked": False,
}

SAMPLE_SEARCH_RESULT = {
    "site_id": 42,
    "network": "onion",
    "source": "example.onion",
    "mirrors": 1,
    "alive": True,
    "url": "http://example.onion/post/1",
    "version_id": 101,
    "title": "Leak",
    "snippet": "snippet",
    "excerpts": [],
    "first_seen": "2026-04-01T00:00:00Z",
    "last_seen": "2026-04-02T00:00:00Z",
    "published_at": None,
    "deleted_at": None,
    "lang": "en",
    "kind": "leak_site",
    "score": 1.25,
}

SAMPLE_EXTRACT_RESPONSE = {
    "version_id": 101,
    "url": "http://example.onion/post/1",
    "network": "onion",
    "source": "example.onion",
    "site_id": 42,
    "kind": "leak_site",
    "title": "Leak",
    "lang": "en",
    "event_at": "2026-04-01T00:00:00Z",
    "deleted_at": None,
    "victims": [
        {
            "name": "Acme Corp",
            "domain": "acme.example",
            "country": "US",
            "industry": "Healthcare",
            "data_size": "420 GB",
            "published": "2026-04-01",
            "deadline": None,
            "description": "Internal files exposed.",
            "method": "model",
        }
    ],
    "listings": [],
    "posts": [
        {
            "author": "operator",
            "title": "Acme update",
            "date": "2026-04-01",
            "posted_at": None,
            "text": "Sample leak post.",
            "method": "rules",
        }
    ],
    "identifiers": [{"kind": "domain", "value": "acme.example"}],
    "indicators": [{"kind": "cve", "value": "CVE-2026-0001"}],
    "credential_exposure": {"detected": False, "count": 0},
    "extraction": {
        "types": ["victims", "posts"],
        "complete": True,
        "truncated": False,
    },
}

SAMPLE_MONITOR = {
    "id": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    "name": "example",
    "kind": "domain",
    "pattern": "example.com",
    "filters": {"lang": ["en"]},
    "webhook_url": "https://hooks.example.com/bathyal",
    "status": "active",
    "backfill_days": 7,
    "created_at": "2026-04-01T00:00:00Z",
    "next_bill_at": "2026-05-01T00:00:00Z",
    "last_hit_at": None,
    "hits_7d": 0,
    "hits_total": 0,
    "delivery": {
        "undelivered": 0,
        "last_http_status": 200,
        "last_tried_at": "2026-04-01T01:00:00Z",
    },
}

SAMPLE_HIT = {
    "id": "11111111-2222-4333-8444-555555555555",
    "monitor_id": SAMPLE_MONITOR["id"],
    "monitor_name": "example",
    "version_id": 101,
    "url": "http://example.onion/post/1",
    "network": "onion",
    "source": "example.onion",
    "site_id": 42,
    "title": "Leak",
    "snippet": "matched example.com",
    "kind": "leak_site",
    "lang": "en",
    "first_seen": "2026-04-01T00:00:00Z",
    "published_at": None,
    "deleted_at": None,
    "alive": True,
    "backfill": False,
    "created_at": "2026-04-01T00:00:00Z",
    "delivery_status": "delivered",
    "attempts": 1,
    "last_http_status": 200,
    "last_error": None,
    "last_tried_at": "2026-04-01T00:01:00Z",
    "delivered_at": "2026-04-01T00:01:00Z",
    "next_try_at": None,
}

SAMPLE_VERSION_DETAIL = {
    "version_id": 101,
    "url": "http://example.onion/post/1",
    "network": "onion",
    "source": "example.onion",
    "site_id": 42,
    "kind": "leak_site",
    "lang": "en",
    "mirrors": 1,
    "alive": True,
    "dead_since": None,
    "deleted_at": None,
    "title": "Leak",
    "first_seen": "2026-04-01T00:00:00Z",
    "last_seen": "2026-04-02T00:00:00Z",
    "published_at": None,
    "event_at": "2026-04-01T00:00:00Z",
    "previous_version_id": None,
    "identifiers": [{"kind": "domain", "value": "example.com"}],
    "versions": [{"version_id": 101, "title": "Leak", "event_at": "2026-04-01T00:00:00Z"}],
    "version_count": 1,
    "markdown": "# Leak\n\nBody text.",
}

SAMPLE_FETCH_RESULT = {
    "url": "http://example.onion/post/1",
    "final_url": "http://example.onion/post/1",
    "status": 200,
    "fetched_at": "2026-04-01T00:00:00Z",
    "content_type": "text/html",
    "title": "Leak",
    "markdown": "# Leak",
}


def _make_router_handler(recorded: list[httpx.Request]):
    def handler(request: httpx.Request) -> httpx.Response:
        recorded.append(request)
        path = request.url.path
        method = request.method
        if method == "POST" and path == "/v1/search":
            return httpx.Response(
                200,
                json={
                    "results": [SAMPLE_SEARCH_RESULT],
                    "cursor": None,
                    "plan": SAMPLE_SEARCH_PLAN,
                },
            )
        if method == "POST" and path == "/v1/fetch":
            return httpx.Response(200, json=SAMPLE_FETCH_RESULT)
        if method == "POST" and path == "/v1/extract":
            return httpx.Response(200, json=SAMPLE_EXTRACT_RESPONSE)
        if method == "GET" and path == "/v1/versions/101":
            if request.headers.get("accept") == "application/json":
                return httpx.Response(200, json=SAMPLE_VERSION_DETAIL)
            return httpx.Response(
                200,
                text="# Leak\n\nBody text.",
                headers={"content-type": "text/markdown; charset=utf-8"},
            )
        if method == "POST" and path == "/v1/monitors":
            return httpx.Response(201, json={**SAMPLE_MONITOR, "secret": "sec_123"})
        if method == "GET" and path == "/v1/monitors":
            return httpx.Response(200, json={"monitors": [SAMPLE_MONITOR]})
        if method == "PATCH" and path == f"/v1/monitors/{SAMPLE_MONITOR['id']}":
            return httpx.Response(200, json={**SAMPLE_MONITOR, "status": "paused"})
        if method == "DELETE" and path == f"/v1/monitors/{SAMPLE_MONITOR['id']}":
            return httpx.Response(204)
        if method == "POST" and path == f"/v1/monitors/{SAMPLE_MONITOR['id']}/rotate-secret":
            return httpx.Response(200, json={"secret": "sec_rotated"})
        if method == "POST" and path == f"/v1/monitors/{SAMPLE_MONITOR['id']}/test":
            return httpx.Response(
                200, json={"ok": True, "http_status": 200, "error": None, "duration_ms": 15}
            )
        if method == "GET" and path == f"/v1/monitors/{SAMPLE_MONITOR['id']}/hits":
            return httpx.Response(200, json={"hits": [SAMPLE_HIT], "cursor": None})
        if method == "GET" and path == "/v1/hits":
            return httpx.Response(200, json={"hits": [SAMPLE_HIT], "cursor": None})
        if (
            method == "POST"
            and path == f"/v1/monitors/{SAMPLE_MONITOR['id']}/hits/{SAMPLE_HIT['id']}/redeliver"
        ):
            return httpx.Response(200, json=SAMPLE_HIT)
        return httpx.Response(404, json={"error": "not found"})

    return handler


def test_constructor_env_and_missing_key(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("BATHYAL_API_KEY", raising=False)
    with pytest.raises(AuthenticationError):
        Bathyal()
    with pytest.raises(AuthenticationError):
        AsyncBathyal()

    monkeypatch.setenv("BATHYAL_API_KEY", "bth_env_key")
    with Bathyal() as client:
        assert isinstance(client, Bathyal)


def test_sync_all_operations() -> None:
    recorded: list[httpx.Request] = []
    transport = httpx.MockTransport(_make_router_handler(recorded))
    with Bathyal(api_key="bth_test_key", transport=transport) as client:
        search_res = client.search("example.com", limit=10)
        assert isinstance(search_res, SearchResponse)
        assert len(search_res.results) == 1
        assert recorded[0].headers["authorization"] == "Bearer bth_test_key"
        assert recorded[0].headers["user-agent"] == f"bathyal-python/{__version__}"

        fetch_res = client.fetch("http://example.onion/post/1")
        assert isinstance(fetch_res, FetchResult)
        assert fetch_res.status == 200

        extract_res = client.extract(version_id=101, types=["victims", "posts"])
        assert isinstance(extract_res, ExtractResponse)
        assert len(extract_res.victims) == 1
        assert extract_res.extraction.complete is True
        assert json.loads(recorded[2].content) == {
            "version_id": 101,
            "types": ["victims", "posts"],
        }

        version_detail = client.get_version(101)
        assert isinstance(version_detail, VersionDetail)
        assert version_detail.version_id == 101
        assert recorded[3].headers["accept"] == "application/json"

        version_md = client.get_version_markdown(101)
        assert version_md == "# Leak\n\nBody text."
        assert recorded[4].headers["accept"] == "text/markdown"

        created = client.create_monitor(
            kind="domain",
            pattern="example.com",
            webhook_url="https://hooks.example.com/bathyal",
        )
        assert isinstance(created, CreateMonitorResponse)
        assert created.secret == "sec_123"

        monitors = client.list_monitors()
        assert isinstance(monitors, MonitorsResponse)
        assert len(monitors.monitors) == 1

        updated = client.update_monitor(SAMPLE_MONITOR["id"], status="paused")
        assert isinstance(updated, UpdateMonitorResponse)
        assert updated.status.value == "paused"

        assert client.delete_monitor(SAMPLE_MONITOR["id"]) is None

        rotated = client.rotate_monitor_secret(SAMPLE_MONITOR["id"])
        assert isinstance(rotated, RotateSecretResponse)
        assert rotated.secret == "sec_rotated"

        tested = client.test_monitor_webhook(SAMPLE_MONITOR["id"])
        assert isinstance(tested, WebhookTestResult)
        assert tested.ok is True

        mon_hits = client.list_monitor_hits(
            SAMPLE_MONITOR["id"], limit=5, delivery_status="delivered"
        )
        assert isinstance(mon_hits, HitsResponse)
        assert recorded[11].url.params["limit"] == "5"
        assert recorded[11].url.params["delivery_status"] == "delivered"

        org_hits = client.list_hits(limit=10, delivery_status="failed")
        assert isinstance(org_hits, HitsResponse)
        assert recorded[12].url.params["delivery_status"] == "failed"

        redelivered = client.redeliver_hit(SAMPLE_MONITOR["id"], SAMPLE_HIT["id"])
        assert isinstance(redelivered, Hit)
        assert str(redelivered.id) == SAMPLE_HIT["id"]


async def test_async_all_operations() -> None:
    recorded: list[httpx.Request] = []
    transport = httpx.MockTransport(_make_router_handler(recorded))
    async with AsyncBathyal(api_key="bth_async_key", transport=transport) as client:
        assert len((await client.search("example.com")).results) == 1
        assert (await client.fetch("http://example.onion/post/1")).status == 200
        extract_res = await client.extract(
            url="http://example.onion/post/1",
            as_of="2026-04-01T00:00:00Z",
            types=["victims"],
        )
        assert isinstance(extract_res, ExtractResponse)
        assert extract_res.version_id == 101
        assert json.loads(recorded[2].content) == {
            "url": "http://example.onion/post/1",
            "as_of": "2026-04-01T00:00:00Z",
            "types": ["victims"],
        }
        assert (await client.get_version(101)).version_id == 101
        assert recorded[3].headers["accept"] == "application/json"
        assert await client.get_version_markdown(101) == "# Leak\n\nBody text."
        assert recorded[4].headers["accept"] == "text/markdown"
        assert (await client.create_monitor(kind="domain", pattern="example.com")).secret == (
            "sec_123"
        )
        assert len((await client.list_monitors()).monitors) == 1
        assert (
            await client.update_monitor(SAMPLE_MONITOR["id"], status="paused")
        ).status.value == "paused"
        assert await client.delete_monitor(SAMPLE_MONITOR["id"]) is None
        assert (await client.rotate_monitor_secret(SAMPLE_MONITOR["id"])).secret == "sec_rotated"
        assert (await client.test_monitor_webhook(SAMPLE_MONITOR["id"])).ok is True
        assert len((await client.list_monitor_hits(SAMPLE_MONITOR["id"])).hits) == 1
        assert len((await client.list_hits()).hits) == 1
        assert (
            str((await client.redeliver_hit(SAMPLE_MONITOR["id"], SAMPLE_HIT["id"])).id)
            == (SAMPLE_HIT["id"])
        )


def test_semantic_search_sync() -> None:
    seen: list[dict] = []

    def handler(req: httpx.Request) -> httpx.Response:
        seen.append(json.loads(req.content))
        return httpx.Response(
            200,
            json={
                "results": [{**SAMPLE_SEARCH_RESULT, "excerpts": ["Acme healthcare leak."]}],
                "cursor": None,
                "plan": {
                    "mode": "hybrid",
                    "queries": ["healthcare ransomware"],
                    "identifiers": [],
                    "reranked": True,
                },
            },
        )

    with Bathyal(api_key="bth_key", transport=httpx.MockTransport(handler)) as client:
        res = client.search(
            objective="Find healthcare ransomware victims",
            mode="hybrid",
            excerpts={},
        )
        assert res.plan.mode.value == "hybrid"
        assert res.plan.reranked is True
        assert res.results[0].excerpts == ["Acme healthcare leak."]
        assert seen[0] == {
            "objective": "Find healthcare ransomware victims",
            "mode": "hybrid",
            "excerpts": {},
        }

        client.search(
            objective="Find healthcare ransomware victims",
            mode="hybrid",
            excerpts=ExcerptsConfig(max_chars_per_result=1500),
        )
        assert seen[1]["excerpts"] == {"max_chars_per_result": 1500}


async def test_semantic_search_async() -> None:
    seen: list[dict] = []

    def handler(req: httpx.Request) -> httpx.Response:
        seen.append(json.loads(req.content))
        return httpx.Response(
            200,
            json={
                "results": [{**SAMPLE_SEARCH_RESULT, "excerpts": ["Acme healthcare leak."]}],
                "cursor": None,
                "plan": {
                    "mode": "hybrid",
                    "queries": ["healthcare ransomware"],
                    "identifiers": [],
                    "reranked": True,
                },
            },
        )

    async with AsyncBathyal(api_key="bth_key", transport=httpx.MockTransport(handler)) as client:
        res = await client.search(
            objective="Find healthcare ransomware victims",
            mode="hybrid",
            excerpts={"max_chars_per_result": 2000},
        )
        assert res.plan.mode.value == "hybrid"
        assert seen[0] == {
            "objective": "Find healthcare ransomware victims",
            "mode": "hybrid",
            "excerpts": {"max_chars_per_result": 2000},
        }


@pytest.mark.parametrize(
    ("status", "exc_cls"),
    [
        (400, InvalidRequestError),
        (413, InvalidRequestError),
        (415, InvalidRequestError),
        (422, InvalidRequestError),
        (401, AuthenticationError),
        (402, InsufficientBalanceError),
        (403, ForbiddenError),
        (404, NotFoundError),
        (409, ConflictError),
        (429, RateLimitError),
        (500, ServerError),
        (502, ServerError),
        (504, ServerError),
    ],
)
def test_error_mapping_and_request_id(status: int, exc_cls: type[BathyalError]) -> None:
    headers = {"x-request-id": f"req-{status}"}
    if status == 429:
        headers["retry-after"] = "4"
    transport = httpx.MockTransport(
        lambda _req: httpx.Response(status, json={"error": f"err-{status}"}, headers=headers)
    )
    with Bathyal(api_key="bth_key", max_retries=0, transport=transport) as client:
        with pytest.raises(exc_cls) as exc_info:
            client.list_monitors()
        err = exc_info.value
        assert err.status == status
        assert err.message == f"err-{status}"
        assert err.request_id == f"req-{status}"
        if isinstance(err, RateLimitError):
            assert err.retry_after == 4.0


def test_non_json_error_fallback_and_real_http_timeout() -> None:
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: object) -> None:  # noqa: A002
            return

        def do_GET(self) -> None:
            if self.path == "/v1/monitors":
                self.send_response(502)
                self.send_header("Content-Type", "text/plain")
                self.send_header("X-Request-Id", "req-plain-502")
                self.end_headers()
                self.wfile.write(b"upstream onion failed")
            elif self.path == "/v1/hits":
                time.sleep(0.2)
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(json.dumps({"hits": [], "cursor": None}).encode())

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        base_url = f"http://127.0.0.1:{server.server_address[1]}"
        with Bathyal(api_key="bth_key", base_url=base_url, max_retries=2) as client:
            with pytest.raises(ServerError) as exc_info:
                client.list_monitors()
            assert exc_info.value.status == 502
            assert exc_info.value.message == "upstream onion failed"
            assert exc_info.value.request_id == "req-plain-502"

        with Bathyal(api_key="bth_key", base_url=base_url, timeout=0.05, max_retries=0) as client:
            with pytest.raises(BathyalTimeoutError):
                client.list_hits()
    finally:
        server.shutdown()
        server.server_close()


def test_retry_invariants_sync(monkeypatch: pytest.MonkeyPatch) -> None:
    slept: list[float] = []
    monkeypatch.setattr(time, "sleep", lambda s: slept.append(s))

    # 1. 429 retries for EVERY operation including create_monitor, honoring Retry-After
    attempts = 0

    def handler_429(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        if attempts <= 2:
            return httpx.Response(429, json={"error": "rate limit"}, headers={"retry-after": "1.5"})
        return httpx.Response(201, json={**SAMPLE_MONITOR, "secret": "sec_ok"})

    with Bathyal(
        api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler_429)
    ) as client:
        res = client.create_monitor(kind="domain", pattern="example.com")
        assert res.secret == "sec_ok"
        assert attempts == 3
        assert slept == [1.5, 1.5]

    # 2. 500 and 503 retry for idempotent ops (search, fetch, extract, GET, DELETE)
    for status in (500, 503):
        for op in ("search", "fetch", "extract", "get_version", "delete_monitor"):
            attempts = 0

            def handler_5xx(_req: httpx.Request, status: int = status, op: str = op):
                nonlocal attempts
                attempts += 1
                if attempts == 1:
                    return httpx.Response(status, json={"error": "transient"})
                if op == "delete_monitor":
                    return httpx.Response(204)
                if op == "search":
                    return httpx.Response(
                        200,
                        json={"results": [], "cursor": None, "plan": SAMPLE_SEARCH_PLAN},
                    )
                if op == "fetch":
                    return httpx.Response(200, json=SAMPLE_FETCH_RESULT)
                if op == "extract":
                    return httpx.Response(200, json=SAMPLE_EXTRACT_RESPONSE)
                return httpx.Response(200, json=SAMPLE_VERSION_DETAIL)

            with Bathyal(
                api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler_5xx)
            ) as client:
                if op == "search":
                    client.search("test")
                elif op == "fetch":
                    client.fetch("http://example.onion")
                elif op == "extract":
                    client.extract(version_id=101)
                elif op == "get_version":
                    client.get_version(101)
                else:
                    client.delete_monitor(SAMPLE_MONITOR["id"])
                assert attempts == 2

    # 3. 502 and 504 are NEVER retried
    for status in (502, 504):
        attempts = 0

        def handler_upstream(_req: httpx.Request, status: int = status) -> httpx.Response:
            nonlocal attempts
            attempts += 1
            return httpx.Response(status, json={"error": "upstream error"})

        with Bathyal(
            api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler_upstream)
        ) as client:
            with pytest.raises(ServerError):
                client.fetch("http://example.onion")
            assert attempts == 1

            attempts = 0
            with pytest.raises(ServerError):
                client.extract(url="http://example.onion")
            assert attempts == 1

            attempts = 0
            with pytest.raises(ServerError):
                client.search("test")
            assert attempts == 1

    # 4. Non-idempotent POST/PATCH NEVER retry on 500, 503, or connection errors
    non_idempotent = [
        lambda c: c.create_monitor(kind="domain", pattern="example.com"),
        lambda c: c.update_monitor(SAMPLE_MONITOR["id"], status="paused"),
        lambda c: c.rotate_monitor_secret(SAMPLE_MONITOR["id"]),
        lambda c: c.test_monitor_webhook(SAMPLE_MONITOR["id"]),
        lambda c: c.redeliver_hit(SAMPLE_MONITOR["id"], SAMPLE_HIT["id"]),
    ]
    for call in non_idempotent:
        attempts = 0

        def fail_500(_req: httpx.Request) -> httpx.Response:
            nonlocal attempts
            attempts += 1
            return httpx.Response(500, json={"error": "boom"})

        with Bathyal(
            api_key="bth_key", max_retries=2, transport=httpx.MockTransport(fail_500)
        ) as client:
            with pytest.raises(ServerError):
                call(client)
            assert attempts == 1

        attempts = 0

        def fail_conn(req: httpx.Request) -> httpx.Response:
            nonlocal attempts
            attempts += 1
            raise httpx.ConnectError("connection refused", request=req)

        with Bathyal(
            api_key="bth_key", max_retries=2, transport=httpx.MockTransport(fail_conn)
        ) as client:
            with pytest.raises(BathyalConnectionError):
                call(client)
            assert attempts == 1


async def test_retry_invariants_async(monkeypatch: pytest.MonkeyPatch) -> None:
    slept: list[float] = []

    async def fake_sleep(s: float) -> None:
        slept.append(s)

    monkeypatch.setattr(asyncio, "sleep", fake_sleep)

    # 429 retried on create_monitor
    attempts = 0

    def handler_429(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        if attempts == 1:
            return httpx.Response(429, json={"error": "rate limit"}, headers={"retry-after": "2"})
        return httpx.Response(201, json={**SAMPLE_MONITOR, "secret": "sec_ok"})

    async with AsyncBathyal(
        api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler_429)
    ) as client:
        res = await client.create_monitor(kind="domain", pattern="example.com")
        assert res.secret == "sec_ok"
        assert attempts == 2
        assert slept == [2.0]

    # Connection error retried on idempotent GET
    attempts = 0

    def handler_conn(req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        if attempts == 1:
            raise httpx.ConnectError("reset", request=req)
        return httpx.Response(200, json={"monitors": []})

    async with AsyncBathyal(
        api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler_conn)
    ) as client:
        res = await client.list_monitors()
        assert res.monitors == []
        assert attempts == 2

    # 500/503 retried on extract, 502/504 never retried on extract
    for status in (500, 503):
        attempts = 0

        def handler_extract_retry(_req: httpx.Request, status: int = status) -> httpx.Response:
            nonlocal attempts
            attempts += 1
            if attempts == 1:
                return httpx.Response(status, json={"error": "transient"})
            return httpx.Response(200, json=SAMPLE_EXTRACT_RESPONSE)

        async with AsyncBathyal(
            api_key="bth_key",
            max_retries=2,
            transport=httpx.MockTransport(handler_extract_retry),
        ) as client:
            res = await client.extract(version_id=101)
            assert res.version_id == 101
            assert attempts == 2

    # 502/504 never retried
    for status in (502, 504):
        attempts = 0

        def handler_no_retry(_req: httpx.Request, status: int = status) -> httpx.Response:
            nonlocal attempts
            attempts += 1
            return httpx.Response(status, json={"error": "upstream error"})

        async with AsyncBathyal(
            api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler_no_retry)
        ) as client:
            with pytest.raises(ServerError):
                await client.fetch("http://example.onion")
            assert attempts == 1

            attempts = 0
            with pytest.raises(ServerError):
                await client.extract(url="http://example.onion")
            assert attempts == 1


def test_retry_after_120_not_capped_sync(monkeypatch: pytest.MonkeyPatch) -> None:
    slept: list[float] = []
    monkeypatch.setattr(time, "sleep", lambda s: slept.append(s))
    attempts = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        if attempts == 1:
            return httpx.Response(429, json={"error": "rate limit"}, headers={"retry-after": "120"})
        return httpx.Response(200, json={"monitors": []})

    with Bathyal(
        api_key="bth_key", max_retries=1, transport=httpx.MockTransport(handler)
    ) as client:
        res = client.list_monitors()
        assert res.monitors == []
        assert attempts == 2
        assert slept == [120.0]


async def test_retry_after_120_not_capped_async(monkeypatch: pytest.MonkeyPatch) -> None:
    slept: list[float] = []

    async def fake_sleep(s: float) -> None:
        slept.append(s)

    monkeypatch.setattr(asyncio, "sleep", fake_sleep)
    attempts = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        if attempts == 1:
            return httpx.Response(429, json={"error": "rate limit"}, headers={"retry-after": "120"})
        return httpx.Response(200, json={"monitors": []})

    async with AsyncBathyal(
        api_key="bth_key", max_retries=1, transport=httpx.MockTransport(handler)
    ) as client:
        res = await client.list_monitors()
        assert res.monitors == []
        assert attempts == 2
        assert slept == [120.0]


def test_retry_after_120_on_503_not_capped_sync(monkeypatch: pytest.MonkeyPatch) -> None:
    slept: list[float] = []
    monkeypatch.setattr(time, "sleep", lambda s: slept.append(s))
    attempts = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        if attempts == 1:
            return httpx.Response(
                503, json={"error": "temporarily unavailable"}, headers={"retry-after": "120"}
            )
        return httpx.Response(200, json=SAMPLE_EXTRACT_RESPONSE)

    with Bathyal(
        api_key="bth_key", max_retries=1, transport=httpx.MockTransport(handler)
    ) as client:
        res = client.extract(version_id=101)
        assert res.version_id == 101
        assert attempts == 2
        assert slept == [120.0]


async def test_retry_after_120_on_503_not_capped_async(monkeypatch: pytest.MonkeyPatch) -> None:
    slept: list[float] = []

    async def fake_sleep(s: float) -> None:
        slept.append(s)

    monkeypatch.setattr(asyncio, "sleep", fake_sleep)
    attempts = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        if attempts == 1:
            return httpx.Response(
                503, json={"error": "temporarily unavailable"}, headers={"retry-after": "120"}
            )
        return httpx.Response(200, json=SAMPLE_EXTRACT_RESPONSE)

    async with AsyncBathyal(
        api_key="bth_key", max_retries=1, transport=httpx.MockTransport(handler)
    ) as client:
        res = await client.extract(version_id=101)
        assert res.version_id == 101
        assert attempts == 2
        assert slept == [120.0]


def test_non_json_200_never_retried_sync() -> None:
    attempts = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        return httpx.Response(
            200,
            text="<html><body>Service Maintenance</body></html>",
            headers={"content-type": "text/html", "x-request-id": "req-html-200"},
        )

    with Bathyal(
        api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler)
    ) as client:
        with pytest.raises(BathyalError) as exc_info:
            client.search("example.com")
        err = exc_info.value
        assert not isinstance(err, BathyalConnectionError)
        assert err.status == 200
        assert err.request_id == "req-html-200"
        assert "Service Maintenance" in err.message
        assert attempts == 1


async def test_non_json_200_never_retried_async() -> None:
    attempts = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal attempts
        attempts += 1
        return httpx.Response(
            200,
            text="<html><body>Service Maintenance</body></html>",
            headers={"content-type": "text/html", "x-request-id": "req-html-200"},
        )

    async with AsyncBathyal(
        api_key="bth_key", max_retries=2, transport=httpx.MockTransport(handler)
    ) as client:
        with pytest.raises(BathyalError) as exc_info:
            await client.search("example.com")
        err = exc_info.value
        assert not isinstance(err, BathyalConnectionError)
        assert err.status == 200
        assert err.request_id == "req-html-200"
        assert "Service Maintenance" in err.message
        assert attempts == 1


def test_pagination_sync() -> None:
    seen_bodies: list[dict] = []

    def handler(req: httpx.Request) -> httpx.Response:
        if req.url.path == "/v1/search":
            body = json.loads(req.content)
            seen_bodies.append(body)
            cursor = body.get("cursor")
            if cursor is None:
                return httpx.Response(
                    200,
                    json={
                        "results": [
                            {**SAMPLE_SEARCH_RESULT, "version_id": 1},
                            {**SAMPLE_SEARCH_RESULT, "version_id": 2},
                        ],
                        "cursor": "p2",
                        "plan": SAMPLE_SEARCH_PLAN,
                    },
                )
            if cursor == "p2":
                return httpx.Response(
                    200,
                    json={
                        "results": [
                            {**SAMPLE_SEARCH_RESULT, "version_id": 3},
                            {**SAMPLE_SEARCH_RESULT, "version_id": 4},
                        ],
                        "cursor": "p3",
                        "plan": SAMPLE_SEARCH_PLAN,
                    },
                )
            raise AssertionError("over-fetched page 3")
        cursor = req.url.params.get("cursor")
        if cursor is None:
            return httpx.Response(
                200,
                json={"hits": [{**SAMPLE_HIT, "version_id": 10}], "cursor": "c2"},
            )
        return httpx.Response(
            200,
            json={"hits": [{**SAMPLE_HIT, "version_id": 20}], "cursor": None},
        )

    with Bathyal(api_key="bth_key", transport=httpx.MockTransport(handler)) as client:
        ids = [r.version_id for r in client.search_iter("leak", max_items=3, limit=2)]
        assert ids == [1, 2, 3]
        assert len(seen_bodies) == 2
        assert seen_bodies[0]["limit"] == 2
        assert seen_bodies[1]["cursor"] == "p2"
        assert seen_bodies[1]["limit"] == 1

        # Lazy early stop
        seen_bodies.clear()
        for item in client.search_iter("leak", max_items=10):
            assert item.version_id == 1
            break
        assert len(seen_bodies) == 1

        # max_items = 0 makes zero requests
        seen_bodies.clear()
        assert list(client.search_iter("leak", max_items=0)) == []
        assert len(seen_bodies) == 0

        with pytest.raises(ValueError):
            list(client.search_iter("leak", max_items=-1))

        assert [h.version_id for h in client.list_hits_iter(max_items=5)] == [10, 20]
        assert [
            h.version_id for h in client.list_monitor_hits_iter(SAMPLE_MONITOR["id"], max_items=1)
        ] == [10]


async def test_pagination_async() -> None:
    calls = 0

    def handler(req: httpx.Request) -> httpx.Response:
        nonlocal calls
        calls += 1
        if req.url.path == "/v1/search":
            body = json.loads(req.content)
            if body.get("cursor") is None:
                return httpx.Response(
                    200,
                    json={
                        "results": [{**SAMPLE_SEARCH_RESULT, "version_id": 1}],
                        "cursor": "p2",
                        "plan": SAMPLE_SEARCH_PLAN,
                    },
                )
            return httpx.Response(
                200,
                json={
                    "results": [{**SAMPLE_SEARCH_RESULT, "version_id": 2}],
                    "cursor": None,
                    "plan": SAMPLE_SEARCH_PLAN,
                },
            )
        cursor = req.url.params.get("cursor")
        if cursor is None:
            return httpx.Response(
                200, json={"hits": [{**SAMPLE_HIT, "version_id": 10}], "cursor": "c2"}
            )
        return httpx.Response(
            200, json={"hits": [{**SAMPLE_HIT, "version_id": 20}], "cursor": None}
        )

    async with AsyncBathyal(api_key="bth_key", transport=httpx.MockTransport(handler)) as client:
        ids = [item.version_id async for item in client.search_iter("leak", max_items=2)]
        assert ids == [1, 2]
        assert calls == 2

        calls = 0
        hits = [h.version_id async for h in client.list_hits_iter(max_items=1)]
        assert hits == [10]
        assert calls == 1

        calls = 0
        mon_hits = [
            h.version_id
            async for h in client.list_monitor_hits_iter(SAMPLE_MONITOR["id"], max_items=5)
        ]
        assert mon_hits == [10, 20]
        assert calls == 2


def test_delete_monitor_rejects_unexpected_200_html_without_retry() -> None:
    calls = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal calls
        calls += 1
        return httpx.Response(
            200,
            text="<html>maintenance</html>",
            headers={"content-type": "text/html", "x-request-id": "req-del-200"},
        )

    with Bathyal(api_key="bth_key", transport=httpx.MockTransport(handler)) as client:
        with pytest.raises(BathyalError) as exc_info:
            client.delete_monitor(SAMPLE_MONITOR["id"])
        assert exc_info.value.status == 200
        assert exc_info.value.request_id == "req-del-200"
        assert calls == 1


@pytest.mark.asyncio
async def test_async_delete_monitor_rejects_unexpected_200_html_without_retry() -> None:
    calls = 0

    def handler(_req: httpx.Request) -> httpx.Response:
        nonlocal calls
        calls += 1
        return httpx.Response(
            200,
            text="<html>maintenance</html>",
            headers={"content-type": "text/html", "x-request-id": "req-adel-200"},
        )

    async with AsyncBathyal(api_key="bth_key", transport=httpx.MockTransport(handler)) as client:
        with pytest.raises(BathyalError) as exc_info:
            await client.delete_monitor(SAMPLE_MONITOR["id"])
        assert exc_info.value.status == 200
        assert exc_info.value.request_id == "req-adel-200"
        assert calls == 1

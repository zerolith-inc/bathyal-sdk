use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use bathyal::models::{
    CreateMonitorRequest, ExcerptsConfig, ExtractRequest, ExtractType, FetchRequest,
    HitDeliveryStatus, MonitorKind, MutableMonitorStatus, Network, SearchMode, SearchRequest,
    SiteKind, UpdateMonitorRequest,
};
use bathyal::{
    parse_webhook_hit, verify_webhook_signature, Bathyal, BathyalError, ListHitsParams, SDK_VERSION,
};
use futures_util::StreamExt;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpListener;

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: String,
    path_and_query: String,
    headers: HeaderMap,
    body: String,
}

#[derive(Clone)]
struct MockReply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    delay: Option<Duration>,
}

impl MockReply {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: value.to_string(),
            delay: None,
        }
    }

    fn text(status: u16, content_type: &str, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), content_type.into())],
            body: body.into(),
            delay: None,
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }
}

struct MockServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    _task: tokio::task::JoinHandle<()>,
}

impl MockServer {
    async fn start(replies: Vec<MockReply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let requests_bg = Arc::clone(&requests);

        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let queue = Arc::clone(&queue);
                let requests = Arc::clone(&requests_bg);
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let service = service_fn(move |req: Request<Incoming>| {
                        let queue = Arc::clone(&queue);
                        let requests = Arc::clone(&requests);
                        async move {
                            let method = req.method().to_string();
                            let path_and_query = req
                                .uri()
                                .path_and_query()
                                .map(|pq| pq.as_str().to_string())
                                .unwrap_or_else(|| req.uri().path().to_string());
                            let headers = req.headers().clone();
                            let body_bytes = req
                                .into_body()
                                .collect()
                                .await
                                .map(|c| c.to_bytes())
                                .unwrap_or_default();
                            let body = String::from_utf8_lossy(&body_bytes).into_owned();

                            requests.lock().unwrap().push(RecordedRequest {
                                method,
                                path_and_query,
                                headers,
                                body,
                            });

                            let reply = queue.lock().unwrap().pop_front().unwrap_or_else(|| {
                                MockReply::json(500, json!({"error": "unexpected request"}))
                            });

                            if let Some(delay) = reply.delay {
                                tokio::time::sleep(delay).await;
                            }

                            let mut builder = Response::builder()
                                .status(StatusCode::from_u16(reply.status).unwrap());
                            for (k, v) in reply.headers {
                                builder = builder.header(
                                    HeaderName::from_bytes(k.as_bytes()).unwrap(),
                                    HeaderValue::from_str(&v).unwrap(),
                                );
                            }
                            Ok::<_, hyper::Error>(
                                builder
                                    .body(Full::new(Bytes::from(reply.body)))
                                    .expect("build response"),
                            )
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(io, service)
                        .await;
                });
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            requests,
            _task: task,
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

fn recording_sleeper() -> (
    Arc<Mutex<Vec<Duration>>>,
    impl Fn(Duration) -> std::future::Ready<()> + Send + Sync + 'static,
) {
    let sleeps = Arc::new(Mutex::new(Vec::new()));
    let sleeps_clone = Arc::clone(&sleeps);
    let sleeper = move |d: Duration| {
        sleeps_clone.lock().unwrap().push(d);
        std::future::ready(())
    };
    (sleeps, sleeper)
}

fn sample_search_plan() -> Value {
    json!({
        "mode": "keyword",
        "queries": ["acme"],
        "identifiers": [],
        "reranked": false
    })
}

fn sample_search_result(version_id: i64) -> Value {
    json!({
        "site_id": 42,
        "network": "onion",
        "source": "example.onion",
        "mirrors": 1,
        "alive": true,
        "url": format!("http://example.onion/posts/{version_id}"),
        "version_id": version_id,
        "title": format!("Result {version_id}"),
        "snippet": "matched <b>acme</b>",
        "excerpts": [],
        "first_seen": "2026-04-01T00:00:00Z",
        "last_seen": "2026-04-01T01:00:00Z",
        "published_at": null,
        "deleted_at": null,
        "lang": "en",
        "kind": "leak_site",
        "score": 1.25
    })
}

fn sample_extract_response() -> Value {
    json!({
        "version_id": 99,
        "url": "http://example.onion/p",
        "network": "onion",
        "source": "example.onion",
        "site_id": 42,
        "kind": "leak_site",
        "title": "Leak",
        "lang": "en",
        "event_at": "2026-04-01T00:00:00Z",
        "deleted_at": null,
        "victims": [
            {
                "name": "Acme Corp",
                "domain": "acme.example",
                "country": "US",
                "industry": "Healthcare",
                "data_size": "420 GB",
                "published": "2026-04-01",
                "deadline": null,
                "description": "Internal files exposed.",
                "method": "model"
            }
        ],
        "listings": [],
        "posts": [
            {
                "author": "operator",
                "title": "Acme update",
                "date": "2026-04-01",
                "posted_at": null,
                "text": "Sample leak post.",
                "method": "rules"
            }
        ],
        "identifiers": [{"kind": "domain", "value": "acme.example"}],
        "indicators": [{"kind": "cve", "value": "CVE-2026-0001"}],
        "credential_exposure": {"detected": false, "count": 0},
        "extraction": {
            "types": ["victims", "posts"],
            "complete": true,
            "truncated": false
        }
    })
}

fn sample_hit(hit_id: &str, version_id: i64) -> Value {
    json!({
        "id": hit_id,
        "monitor_id": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
        "monitor_name": "acme-monitor",
        "version_id": version_id,
        "url": format!("http://example.onion/posts/{version_id}"),
        "network": "onion",
        "source": "example.onion",
        "site_id": 42,
        "title": "Leak",
        "snippet": "acme mentioned",
        "kind": "leak_site",
        "lang": "en",
        "first_seen": "2026-04-01T00:00:00Z",
        "published_at": null,
        "deleted_at": null,
        "alive": true,
        "backfill": false,
        "created_at": "2026-04-01T00:05:00Z",
        "delivery_status": "delivered",
        "attempts": 1,
        "last_http_status": 200,
        "last_error": null,
        "last_tried_at": "2026-04-01T00:05:01Z",
        "delivered_at": "2026-04-01T00:05:01Z",
        "next_try_at": null
    })
}

fn sample_monitor(webhook_url: Option<&str>) -> Value {
    json!({
        "id": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
        "name": "acme-monitor",
        "kind": "keyword",
        "pattern": "acme",
        "filters": {},
        "webhook_url": webhook_url,
        "status": "active",
        "backfill_days": 0,
        "created_at": "2026-04-01T00:00:00Z",
        "next_bill_at": "2026-05-01T00:00:00Z",
        "last_hit_at": null,
        "hits_7d": 0,
        "hits_total": 0,
        "delivery": null
    })
}

#[test]
fn builder_rejects_missing_api_key_and_bad_config() {
    let err = Bathyal::builder().api_key("   ").build().unwrap_err();
    assert!(matches!(err, BathyalError::Authentication { .. }));
    assert_eq!(err.status(), None);

    let err = Bathyal::builder()
        .api_key("bth_live_test_123456")
        .timeout(Duration::ZERO)
        .build()
        .unwrap_err();
    assert!(matches!(err, BathyalError::Config { .. }));

    let err = Bathyal::builder()
        .api_key("bth_live_test_123456")
        .base_url("not-a-url")
        .build()
        .unwrap_err();
    assert!(matches!(err, BathyalError::Config { .. }));
}

#[tokio::test]
async fn all_13_operations_headers_and_nullable_monitor_responses() {
    let mut created_monitor = sample_monitor(None);
    created_monitor
        .as_object_mut()
        .unwrap()
        .insert("secret".into(), Value::Null);

    let mut updated_monitor = sample_monitor(Some("https://hooks.example.com/bathyal"));
    updated_monitor
        .as_object_mut()
        .unwrap()
        .insert("status".into(), json!("paused"));
    updated_monitor
        .as_object_mut()
        .unwrap()
        .insert("secret".into(), json!("new_secret_hex"));

    let server = MockServer::start(vec![
        MockReply::json(
            200,
            json!({"results": [sample_search_result(10)], "cursor": null, "plan": sample_search_plan()}),
        ),
        MockReply::json(
            200,
            json!({
                "url": "http://example.onion/",
                "final_url": "http://example.onion/",
                "status": 200,
                "fetched_at": "2026-04-01T00:00:00Z",
                "content_type": "text/html",
                "title": "Home",
                "markdown": "# Hello"
            }),
        ),
        MockReply::json(200, sample_extract_response()),
        MockReply::json(
            200,
            json!({
                "version_id": 99,
                "url": "http://example.onion/p",
                "network": "onion",
                "source": "example.onion",
                "site_id": 42,
                "kind": "forum",
                "lang": "en",
                "mirrors": 0,
                "alive": true,
                "dead_since": null,
                "deleted_at": null,
                "title": "Post",
                "first_seen": "2026-04-01T00:00:00Z",
                "last_seen": "2026-04-01T00:00:00Z",
                "published_at": null,
                "event_at": "2026-04-01T00:00:00Z",
                "previous_version_id": null,
                "identifiers": [],
                "versions": [],
                "version_count": 1,
                "markdown": "# Archived"
            }),
        ),
        MockReply::text(200, "text/markdown; charset=utf-8", "# Raw Markdown"),
        MockReply::json(201, created_monitor),
        MockReply::json(200, json!({"monitors": [sample_monitor(None)]})),
        MockReply::json(200, updated_monitor),
        MockReply::text(204, "text/plain", ""),
        MockReply::json(200, json!({"secret": "rotated_secret"})),
        MockReply::json(
            200,
            json!({"ok": true, "http_status": 200, "error": null, "duration_ms": 42}),
        ),
        MockReply::json(
            200,
            json!({"hits": [sample_hit("11111111-2222-4333-8444-555555555555", 10)], "cursor": null}),
        ),
        MockReply::json(
            200,
            json!({"hits": [sample_hit("22222222-3333-4444-8555-666666666666", 11)], "cursor": null}),
        ),
        MockReply::json(200, sample_hit("11111111-2222-4333-8444-555555555555", 10)),
    ])
    .await;

    let client = Bathyal::builder()
        .api_key("bth_live_testkey12345")
        .base_url(&server.base_url)
        .build()
        .expect("build client");

    let mut search_req = SearchRequest::from_query("acme");
    search_req.network = Some(vec![Network::Onion]);
    search_req.kind = Some(vec![SiteKind::LeakSite]);
    let search_res = client.search(&search_req).await.expect("search");
    assert_eq!(search_res.results.len(), 1);
    assert_eq!(search_res.plan.mode, SearchMode::Keyword);

    let fetch_res = client
        .fetch(&FetchRequest::new("http://example.onion/".into()))
        .await
        .expect("fetch");
    assert_eq!(fetch_res.markdown, "# Hello");

    let mut extract_req = ExtractRequest::from_version_id(99);
    extract_req.types = Some(vec![ExtractType::Victims, ExtractType::Posts]);
    let extract_res = client.extract(&extract_req).await.expect("extract");
    assert_eq!(extract_res.victims.len(), 1);
    assert!(extract_res.extraction.complete);

    let version_json = client.get_version(99).await.expect("get_version");
    assert_eq!(version_json.version_id, 99);

    let version_md = client
        .get_version_markdown(99)
        .await
        .expect("get_version_markdown");
    assert_eq!(version_md, "# Raw Markdown");

    let created = client
        .create_monitor(&CreateMonitorRequest::new(
            MonitorKind::Keyword,
            "acme".into(),
        ))
        .await
        .expect("create_monitor with null last_hit_at/webhook_url/delivery/secret");
    assert_eq!(created.secret, None);
    assert_eq!(created.monitor.last_hit_at, None);
    assert_eq!(created.monitor.webhook_url, None);
    assert_eq!(created.monitor.delivery, None);

    let monitors = client.list_monitors().await.expect("list_monitors");
    assert_eq!(monitors.monitors.len(), 1);

    let mut update_req = UpdateMonitorRequest::new();
    update_req.status = Some(MutableMonitorStatus::Paused);
    let updated = client
        .update_monitor("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee", &update_req)
        .await
        .expect("update_monitor");
    assert_eq!(updated.secret.as_deref(), Some("new_secret_hex"));

    client
        .delete_monitor("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")
        .await
        .expect("delete_monitor");

    let rotated = client
        .rotate_monitor_secret("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")
        .await
        .expect("rotate_monitor_secret");
    assert_eq!(rotated.secret, "rotated_secret");

    let tested = client
        .test_monitor_webhook("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")
        .await
        .expect("test_monitor_webhook");
    assert!(tested.ok);

    let mon_hits = client
        .list_monitor_hits(
            "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
            &ListHitsParams {
                limit: Some(10),
                delivery_status: Some(HitDeliveryStatus::Delivered),
                cursor: None,
            },
        )
        .await
        .expect("list_monitor_hits");
    assert_eq!(mon_hits.hits.len(), 1);

    let org_hits = client
        .list_hits(&ListHitsParams {
            limit: Some(5),
            ..Default::default()
        })
        .await
        .expect("list_hits");
    assert_eq!(org_hits.hits.len(), 1);

    let redelivered = client
        .redeliver_hit(
            "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
            "11111111-2222-4333-8444-555555555555",
        )
        .await
        .expect("redeliver_hit");
    assert_eq!(redelivered.version_id, 10);

    let reqs = server.requests();
    assert_eq!(reqs.len(), 14);
    let expected_ua = format!("bathyal-rust/{SDK_VERSION}");
    for req in &reqs {
        assert_eq!(
            req.headers.get("authorization").unwrap(),
            "Bearer bth_live_testkey12345"
        );
        assert_eq!(req.headers.get("user-agent").unwrap(), expected_ua.as_str());
    }
    assert_eq!(reqs[2].path_and_query, "/v1/extract");
    let extract_body: Value = serde_json::from_str(&reqs[2].body).unwrap();
    assert_eq!(extract_body["version_id"], 99);
    assert_eq!(extract_body["types"], json!(["victims", "posts"]));
    assert_eq!(reqs[3].path_and_query, "/v1/versions/99");
    assert_eq!(reqs[3].headers.get("accept").unwrap(), "application/json");
    assert_eq!(reqs[4].path_and_query, "/v1/versions/99");
    assert_eq!(reqs[4].headers.get("accept").unwrap(), "text/markdown");
    assert_eq!(reqs[8].method, "DELETE");
    assert_eq!(
        reqs[11].path_and_query,
        "/v1/monitors/aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee/hits?limit=10&delivery_status=delivered"
    );
    assert_eq!(reqs[12].path_and_query, "/v1/hits?limit=5");
}

#[tokio::test]
async fn semantic_search_with_objective_mode_and_excerpts() {
    let mut item = sample_search_result(101);
    item.as_object_mut()
        .unwrap()
        .insert("excerpts".into(), json!(["Acme Corp healthcare breach."]));
    let server = MockServer::start(vec![MockReply::json(
        200,
        json!({
            "results": [item],
            "cursor": null,
            "plan": {
                "mode": "hybrid",
                "queries": ["healthcare ransomware victims"],
                "identifiers": [],
                "reranked": true
            }
        }),
    )])
    .await;

    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .build()
        .unwrap();

    let mut req = SearchRequest::from_objective("Find healthcare ransomware victims");
    req.mode = Some(SearchMode::Hybrid);
    req.excerpts = Some(ExcerptsConfig {
        max_chars_per_result: Some(1500),
    });
    let res = client.search(&req).await.expect("semantic search");
    assert_eq!(res.plan.mode, SearchMode::Hybrid);
    assert!(res.plan.reranked);
    assert_eq!(
        res.results[0].excerpts,
        vec!["Acme Corp healthcare breach.".to_string()]
    );

    let reqs = server.requests();
    assert_eq!(reqs.len(), 1);
    let body: Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "objective": "Find healthcare ransomware victims",
            "mode": "hybrid",
            "excerpts": {"max_chars_per_result": 1500}
        })
    );
}

#[tokio::test]
async fn status_error_mapping_request_id_and_non_json_fallback() {
    let cases = vec![
        (400, "bad input", "invalid"),
        (401, "invalid key", "auth"),
        (402, "top up balance", "balance"),
        (403, "missing scope", "forbidden"),
        (404, "not found", "not_found"),
        (409, "monitor limit", "conflict"),
        (413, "too big", "invalid"),
        (415, "bad mime", "invalid"),
        (422, "unprocessable", "invalid"),
        (429, "slow down", "rate_limit"),
        (500, "internal", "server"),
        (502, "upstream failed", "server"),
        (504, "gateway timeout", "server"),
    ];

    let replies = cases
        .iter()
        .map(|(status, msg, _)| {
            MockReply::json(*status, json!({"error": msg}))
                .with_header("x-request-id", &format!("req-{status}"))
        })
        .chain(std::iter::once(
            MockReply::text(500, "text/html", "<html>Gateway Explosion</html>")
                .with_header("x-request-id", "req-html"),
        ))
        .collect();

    let server = MockServer::start(replies).await;
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(0)
        .build()
        .unwrap();

    for (status, msg, kind) in cases {
        let err = client.list_monitors().await.unwrap_err();
        assert_eq!(err.status(), Some(status));
        assert_eq!(err.request_id(), Some(format!("req-{status}").as_str()));
        assert!(err.to_string().contains(msg), "err={err} msg={msg}");
        match kind {
            "invalid" => assert!(matches!(err, BathyalError::InvalidRequest { .. })),
            "auth" => assert!(matches!(err, BathyalError::Authentication { .. })),
            "balance" => assert!(matches!(err, BathyalError::InsufficientBalance { .. })),
            "forbidden" => assert!(matches!(err, BathyalError::Forbidden { .. })),
            "not_found" => assert!(matches!(err, BathyalError::NotFound { .. })),
            "conflict" => assert!(matches!(err, BathyalError::Conflict { .. })),
            "rate_limit" => assert!(matches!(err, BathyalError::RateLimit { .. })),
            "server" => assert!(matches!(err, BathyalError::Server { .. })),
            _ => unreachable!(),
        }
    }

    let html_err = client.list_monitors().await.unwrap_err();
    assert!(matches!(html_err, BathyalError::Server { status: 500, .. }));
    assert_eq!(html_err.request_id(), Some("req-html"));
    assert!(html_err.to_string().contains("Gateway Explosion"));
}

#[tokio::test]
async fn retry_429_honors_retry_after_120_without_60s_cap_and_http_date() {
    let future_date = httpdate::fmt_http_date(SystemTime::now() + Duration::from_secs(90));
    let server = MockServer::start(vec![
        MockReply::json(429, json!({"error": "rate limited"})).with_header("retry-after", "120"),
        MockReply::json(429, json!({"error": "rate limited again"}))
            .with_header("retry-after", &future_date),
        MockReply::json(200, json!({"monitors": []})),
    ])
    .await;

    let (sleeps, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();

    let res = client
        .list_monitors()
        .await
        .expect("succeeds after retries");
    assert!(res.monitors.is_empty());
    assert_eq!(server.requests().len(), 3);

    let recorded = sleeps.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(
        recorded[0],
        Duration::from_secs(120),
        "Retry-After: 120 must not be capped at 60s"
    );
    assert!(
        recorded[1] >= Duration::from_secs(75) && recorded[1] <= Duration::from_secs(95),
        "HTTP-date Retry-After should be ~90s, got {:?}",
        recorded[1]
    );
}

#[tokio::test]
async fn retry_503_honors_retry_after_120_without_cap() {
    let server = MockServer::start(vec![
        MockReply::json(503, json!({"error": "service unavailable"}))
            .with_header("retry-after", "120"),
        MockReply::json(200, sample_extract_response()),
    ])
    .await;

    let (sleeps, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(1)
        .sleeper(sleeper)
        .build()
        .unwrap();

    let res = client
        .extract(&ExtractRequest::from_version_id(99))
        .await
        .expect("503 with Retry-After should succeed after retry");
    assert_eq!(res.version_id, Some(99));
    assert_eq!(server.requests().len(), 2);
    assert_eq!(*sleeps.lock().unwrap(), vec![Duration::from_secs(120)]);
}

#[tokio::test]
async fn retry_policy_strict_rules() {
    // 1. 429 is retried even for non-idempotent create_monitor
    let mut created = sample_monitor(None);
    created
        .as_object_mut()
        .unwrap()
        .insert("secret".into(), Value::Null);
    let server = MockServer::start(vec![
        MockReply::json(429, json!({"error": "slow down"})).with_header("retry-after", "1"),
        MockReply::json(201, created),
    ])
    .await;
    let (sleeps, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    client
        .create_monitor(&CreateMonitorRequest::new(
            MonitorKind::Keyword,
            "acme".into(),
        ))
        .await
        .expect("429 on create_monitor must retry");
    assert_eq!(server.requests().len(), 2);
    assert_eq!(sleeps.lock().unwrap().len(), 1);

    // 2. 500 on non-idempotent create_monitor is NEVER retried
    let server = MockServer::start(vec![
        MockReply::json(500, json!({"error": "boom"})),
        MockReply::json(201, json!({})),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let err = client
        .create_monitor(&CreateMonitorRequest::new(
            MonitorKind::Keyword,
            "acme".into(),
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, BathyalError::Server { status: 500, .. }));
    assert_eq!(server.requests().len(), 1);

    // 3. 500 and 503 on idempotent search and extract ARE retried with exponential backoff
    let server = MockServer::start(vec![
        MockReply::json(500, json!({"error": "transient"})),
        MockReply::json(503, json!({"error": "unavailable"})),
        MockReply::json(
            200,
            json!({"results": [], "cursor": null, "plan": sample_search_plan()}),
        ),
    ])
    .await;
    let (sleeps, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let res = client
        .search(&SearchRequest::from_query("acme"))
        .await
        .expect("500/503 on search should retry");
    assert!(res.results.is_empty());
    assert_eq!(server.requests().len(), 3);
    assert_eq!(
        *sleeps.lock().unwrap(),
        vec![Duration::from_millis(500), Duration::from_millis(1000)]
    );

    let server = MockServer::start(vec![
        MockReply::json(500, json!({"error": "transient"})),
        MockReply::json(503, json!({"error": "model unavailable"})),
        MockReply::json(200, sample_extract_response()),
    ])
    .await;
    let (sleeps, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let extract_res = client
        .extract(&ExtractRequest::from_version_id(99))
        .await
        .expect("500/503 on extract should retry");
    assert_eq!(extract_res.version_id, Some(99));
    assert_eq!(server.requests().len(), 3);
    assert_eq!(
        *sleeps.lock().unwrap(),
        vec![Duration::from_millis(500), Duration::from_millis(1000)]
    );

    // 4. 502 and 504 are NEVER retried (even on fetch or extract)
    for status in [502u16, 504u16] {
        let server = MockServer::start(vec![
            MockReply::json(status, json!({"error": "onion unreachable"})),
            MockReply::json(200, json!({})),
        ])
        .await;
        let (_, sleeper) = recording_sleeper();
        let client = Bathyal::builder()
            .api_key("bth_live_test")
            .base_url(&server.base_url)
            .max_retries(2)
            .sleeper(sleeper)
            .build()
            .unwrap();
        let err = client
            .fetch(&FetchRequest::new("http://example.onion/".into()))
            .await
            .unwrap_err();
        assert_eq!(err.status(), Some(status));
        assert_eq!(
            server.requests().len(),
            1,
            "HTTP {status} must never be retried"
        );

        let server = MockServer::start(vec![
            MockReply::json(status, json!({"error": "extract upstream error"})),
            MockReply::json(200, sample_extract_response()),
        ])
        .await;
        let (_, sleeper) = recording_sleeper();
        let client = Bathyal::builder()
            .api_key("bth_live_test")
            .base_url(&server.base_url)
            .max_retries(2)
            .sleeper(sleeper)
            .build()
            .unwrap();
        let err = client
            .extract(&ExtractRequest::from_url("http://example.onion/"))
            .await
            .unwrap_err();
        assert_eq!(err.status(), Some(status));
        assert_eq!(
            server.requests().len(),
            1,
            "HTTP {status} on extract must never be retried"
        );
    }

    // 5. 200 non-JSON is NEVER retried
    let server = MockServer::start(vec![
        MockReply::text(200, "text/html", "<html>login page</html>")
            .with_header("x-request-id", "req-bad-json"),
        MockReply::json(200, json!({"monitors": []})),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let err = client.list_monitors().await.unwrap_err();
    assert!(matches!(
        err,
        BathyalError::BadResponse {
            status: Some(200),
            ..
        }
    ));
    assert_eq!(err.request_id(), Some("req-bad-json"));
    assert_eq!(server.requests().len(), 1);

    // 6. delete_monitor rejects 200 text/html WITHOUT retrying
    let server = MockServer::start(vec![
        MockReply::text(200, "text/html", "<html>not deleted</html>"),
        MockReply::text(204, "text/plain", ""),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let err = client
        .delete_monitor("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        BathyalError::BadResponse {
            status: Some(200),
            ..
        }
    ));
    assert_eq!(server.requests().len(), 1);

    // 7. Timeout is retried on idempotent GET, never retried on non-idempotent POST
    let server = MockServer::start(vec![
        MockReply::json(200, json!({"monitors": []})).with_delay(Duration::from_millis(200)),
        MockReply::json(200, json!({"monitors": []})),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .timeout(Duration::from_millis(50))
        .max_retries(1)
        .sleeper(sleeper)
        .build()
        .unwrap();
    client
        .list_monitors()
        .await
        .expect("idempotent timeout should retry");
    assert_eq!(server.requests().len(), 2);

    let server = MockServer::start(vec![
        MockReply::json(201, json!({})).with_delay(Duration::from_millis(200)),
        MockReply::json(201, json!({})),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .timeout(Duration::from_millis(50))
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let err = client
        .create_monitor(&CreateMonitorRequest::new(
            MonitorKind::Keyword,
            "acme".into(),
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, BathyalError::Timeout { .. }));
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn pagination_respects_max_items_and_streams() {
    let server = MockServer::start(vec![
        MockReply::json(
            200,
            json!({
                "results": [sample_search_result(1), sample_search_result(2)],
                "cursor": "c1",
                "plan": sample_search_plan()
            }),
        ),
        MockReply::json(
            200,
            json!({
                "results": [sample_search_result(3), sample_search_result(4)],
                "cursor": "c2",
                "plan": sample_search_plan()
            }),
        ),
    ])
    .await;

    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .build()
        .unwrap();

    // max_items = 0 makes zero requests
    let zero_items = client
        .search_iter(SearchRequest::from_query("acme"), 0)
        .collect_all()
        .await
        .expect("zero max_items");
    assert!(zero_items.is_empty());
    assert!(server.requests().is_empty());

    // max_items = 3 with page limit = 2 requests limit=2 then limit=1 and stops at 3 items
    let mut req = SearchRequest::from_query("acme");
    req.limit = Some(2);
    let mut stream = client.search_iter(req, 3);
    let mut ids = Vec::new();
    while let Some(item) = StreamExt::next(&mut stream).await {
        ids.push(item.expect("item").version_id);
    }
    assert_eq!(ids, vec![1, 2, 3]);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 2);
    let body0: Value = serde_json::from_str(&reqs[0].body).unwrap();
    let body1: Value = serde_json::from_str(&reqs[1].body).unwrap();
    assert_eq!(body0["limit"], 2);
    assert!(body0.get("cursor").is_none());
    assert_eq!(body1["limit"], 1);
    assert_eq!(body1["cursor"], "c1");
}

#[tokio::test]
async fn hits_pagination_works_for_org_and_monitor() {
    let server = MockServer::start(vec![
        MockReply::json(
            200,
            json!({
                "hits": [sample_hit("11111111-2222-4333-8444-555555555555", 1)],
                "cursor": "h1"
            }),
        ),
        MockReply::json(
            200,
            json!({
                "hits": [sample_hit("22222222-3333-4444-8555-666666666666", 2)],
                "cursor": null
            }),
        ),
        MockReply::json(
            200,
            json!({
                "hits": [sample_hit("33333333-4444-4555-8666-777777777777", 3)],
                "cursor": "ignored"
            }),
        ),
    ])
    .await;

    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .build()
        .unwrap();

    let org_hits = client
        .list_hits_iter(ListHitsParams::default(), 5)
        .collect_all()
        .await
        .expect("list_hits_iter");
    assert_eq!(org_hits.len(), 2);

    let mon_hits = client
        .list_monitor_hits_iter(
            "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
            ListHitsParams::default(),
            1,
        )
        .collect_all()
        .await
        .expect("list_monitor_hits_iter");
    assert_eq!(mon_hits.len(), 1);
    assert_eq!(mon_hits[0].version_id, 3);
}

#[derive(Deserialize)]
struct WebhookFixtures {
    vectors: Vec<WebhookVector>,
}

#[derive(Deserialize)]
struct WebhookVector {
    name: String,
    kind: String,
    valid: bool,
    secret: String,
    body: String,
    signature: String,
}

#[test]
fn webhook_helpers_match_shared_fixtures_and_reject_invalid_before_parse() {
    let fixture_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/webhook.json");
    let raw = std::fs::read_to_string(&fixture_path).expect("read fixtures/webhook.json");
    let fixtures: WebhookFixtures =
        serde_json::from_str(&raw).expect("parse fixtures/webhook.json");

    for v in &fixtures.vectors {
        assert_eq!(
            verify_webhook_signature(v.body.as_bytes(), &v.signature, &v.secret),
            v.valid,
            "vector {} failed verify_webhook_signature",
            v.name
        );

        if v.kind == "hit" {
            let parsed = parse_webhook_hit(v.body.as_bytes(), &v.signature, &v.secret);
            if v.valid {
                let hit = parsed.unwrap_or_else(|e| panic!("vector {} failed: {e}", v.name));
                assert_eq!(hit.matched, "example.com");
            } else {
                assert!(
                    matches!(parsed, Err(BathyalError::WebhookSignature { .. })),
                    "vector {} expected WebhookSignature, got {:?}",
                    v.name,
                    parsed
                );
            }
        }
    }

    // Uppercase hex must be rejected
    let first = &fixtures.vectors[0];
    let upper = format!(
        "sha256={}",
        first
            .signature
            .strip_prefix("sha256=")
            .unwrap()
            .to_ascii_uppercase()
    );
    assert!(!verify_webhook_signature(
        first.body.as_bytes(),
        &upper,
        &first.secret
    ));

    // Signature is verified BEFORE deserializing JSON
    let err = parse_webhook_hit(b"not json at all", "sha256=deadbeef", "secret").unwrap_err();
    assert!(matches!(err, BathyalError::WebhookSignature { .. }));
}

#[tokio::test]
async fn raw_request_classifies_idempotent_post_paths_and_never_retries_502_504() {
    // 1. POST /v1/search retries 503 -> 200 even if caller passed idempotent=false
    let server = MockServer::start(vec![
        MockReply::json(503, json!({"error": "unavailable"})),
        MockReply::json(200, json!({"results": [], "cursor": null})),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let res = client
        .raw_request(
            bathyal::Method::POST,
            "v1/search/",
            &[],
            Some(&json!({"query": "acme"})),
            None,
            false,
        )
        .await
        .expect("POST /v1/search should retry 503");
    assert_eq!(res.status, 200);
    assert_eq!(server.requests().len(), 2);

    // 2. POST /v1/fetch retries 503 -> 200, but never retries 504
    let server = MockServer::start(vec![
        MockReply::json(503, json!({"error": "unavailable"})),
        MockReply::json(200, json!({"ok": true})),
        MockReply::json(504, json!({"error": "upstream timeout"})),
        MockReply::json(200, json!({"unexpected": true})),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let res = client
        .raw_request(
            bathyal::Method::POST,
            "/v1/fetch?as_of=2026-04-01",
            &[],
            Some(&json!({"url": "http://ex.onion/"})),
            None,
            false,
        )
        .await
        .expect("POST /v1/fetch should retry 503");
    assert_eq!(res.status, 200);
    let err = client
        .raw_request(
            bathyal::Method::POST,
            "/v1/fetch",
            &[],
            Some(&json!({"url": "http://ex.onion/"})),
            None,
            false,
        )
        .await
        .unwrap_err();
    assert_eq!(err.status(), Some(504));
    assert_eq!(server.requests().len(), 3);

    // 3. POST /v1/extract retries 503 -> 200
    let server = MockServer::start(vec![
        MockReply::json(503, json!({"error": "unavailable"})),
        MockReply::json(200, json!({"extracted": true})),
    ])
    .await;
    let (_, sleeper) = recording_sleeper();
    let client = Bathyal::builder()
        .api_key("bth_live_test")
        .base_url(&server.base_url)
        .max_retries(2)
        .sleeper(sleeper)
        .build()
        .unwrap();
    let res = client
        .raw_request(
            bathyal::Method::POST,
            "/v1/extract",
            &[],
            Some(&json!({"url": "http://ex.onion/"})),
            None,
            false,
        )
        .await
        .expect("POST /v1/extract should retry 503");
    assert_eq!(res.status, 200);
    assert_eq!(server.requests().len(), 2);
}

use std::collections::VecDeque;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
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
}

impl MockReply {
    fn json(status: u16, body: Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: body.to_string(),
        }
    }

    fn text(status: u16, content_type: &str, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), content_type.into())],
            body: body.into(),
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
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
                                MockReply::json(500, json!({"error": "unexpected"}))
                            });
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

struct CmdOutput {
    code: i32,
    stdout: String,
    stderr: String,
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bathyal-cli-test-{}-{}-{}",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_cli(
    args: &[&str],
    envs: &[(&str, &str)],
    stdin_data: Option<&str>,
    config_home: &std::path::Path,
) -> CmdOutput {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bathyal"));
    cmd.args(args)
        .env_remove("BATHYAL_API_KEY")
        .env_remove("BATHYAL_BASE_URL")
        .env("XDG_CONFIG_HOME", config_home)
        .env("HOME", config_home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn().expect("spawn bathyal");
    if let Some(input) = stdin_data {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().expect("wait bathyal");
    CmdOutput {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn sample_monitor(status: &str) -> Value {
    json!({
        "id": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
        "name": "acme",
        "kind": "keyword",
        "pattern": "acme",
        "filters": {},
        "webhook_url": null,
        "status": status,
        "backfill_days": 0,
        "created_at": "2026-04-01T00:00:00Z",
        "next_bill_at": "2026-05-01T00:00:00Z",
        "last_hit_at": null,
        "hits_7d": 2,
        "hits_total": 5,
        "delivery": null
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_search_fetch_versions_and_api_commands() {
    let config_dir = temp_dir("core");
    let raw_search_json = r#"{"results":[{"site_id":42,"network":"onion","source":"ex.onion","mirrors":0,"alive":true,"url":"http://ex.onion/1","version_id":101,"title":"Leak","snippet":"<b>acme</b>","first_seen":"2026-04-01T00:00:00Z","last_seen":"2026-04-01T00:00:00Z","published_at":null,"deleted_at":null,"lang":"en","kind":"leak_site","score":2.5}],"cursor":"next1"}"#;
    let raw_version_json = r##"{"version_id":101,"url":"http://ex.onion/1","network":"onion","source":"ex.onion","site_id":42,"kind":"leak_site","lang":"en","mirrors":0,"alive":true,"dead_since":null,"deleted_at":null,"title":"Leak","first_seen":"2026-04-01T00:00:00Z","last_seen":"2026-04-01T00:00:00Z","published_at":null,"event_at":"2026-04-01T00:00:00Z","previous_version_id":null,"identifiers":[],"versions":[],"version_count":1,"markdown":"# Stored"}"##;
    let raw_fetch_json = r##"{"url":"http://ex.onion/1","final_url":"http://ex.onion/1","status":200,"fetched_at":"2026-04-01T00:00:00Z","content_type":"text/html","title":"Leak","markdown":"# Live Page"}"##;

    let server = MockServer::start(vec![
        MockReply::text(200, "application/json", raw_search_json),
        MockReply::text(200, "application/json", raw_fetch_json),
        MockReply::text(200, "text/markdown; charset=utf-8", "# Stored Markdown"),
        MockReply::text(200, "application/json", raw_version_json),
        MockReply::text(200, "application/json", raw_search_json),
    ])
    .await;

    let envs = [("BATHYAL_API_KEY", "bth_live_abcdef1234567890")];

    // 1. search --json prints verbatim response body
    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "--json",
            "search",
            "acme",
            "--lang",
            "en,ru",
            "--network",
            "onion",
            "--alive",
            "--limit",
            "5",
        ],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.trim(), raw_search_json);

    // 2. fetch - reads URL from stdin and prints Markdown by default
    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "fetch",
            "-",
            "--as-of",
            "2026-04-01T00:00:00Z",
        ],
        &envs,
        Some("http://ex.onion/1\n"),
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.trim(), "# Live Page");

    // 3. versions get <id> prints Markdown by default, sends Accept: text/markdown
    let out = run_cli(
        &["--base-url", &server.base_url, "versions", "get", "101"],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.trim(), "# Stored Markdown");

    // 4. versions get <id> --json prints verbatim JSON, sends Accept: application/json
    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "--json",
            "versions",
            "get",
            "101",
        ],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.trim(), raw_version_json);

    // 5. api POST /v1/search -d @- reads JSON from stdin and prints verbatim JSON
    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "api",
            "POST",
            "/v1/search",
            "-d",
            "@-",
        ],
        &envs,
        Some(r#"{"query":"acme","limit":1}"#),
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.trim(), raw_search_json);

    let reqs = server.requests();
    assert_eq!(reqs.len(), 5);
    let search_body: Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert_eq!(search_body["query"], "acme");
    assert_eq!(search_body["lang"], json!(["en", "ru"]));
    assert_eq!(search_body["alive"], true);
    let fetch_body: Value = serde_json::from_str(&reqs[1].body).unwrap();
    assert_eq!(fetch_body["url"], "http://ex.onion/1");
    assert_eq!(fetch_body["as_of"], "2026-04-01T00:00:00Z");
    assert_eq!(reqs[2].headers.get("accept").unwrap(), "text/markdown");
    assert_eq!(reqs[3].headers.get("accept").unwrap(), "application/json");
    assert_eq!(reqs[4].method, "POST");
    assert_eq!(reqs[4].path_and_query, "/v1/search");

    let _ = std::fs::remove_dir_all(&config_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_monitors_lifecycle() {
    let config_dir = temp_dir("monitors");
    let mut created = sample_monitor("active");
    created
        .as_object_mut()
        .unwrap()
        .insert("secret".into(), json!("sec_once_123"));
    let paused = sample_monitor("paused");
    let active = sample_monitor("active");

    let server = MockServer::start(vec![
        MockReply::json(200, json!({"monitors": [sample_monitor("active")]})),
        MockReply::json(201, created),
        MockReply::json(200, paused),
        MockReply::json(200, active),
        MockReply::text(204, "text/plain", ""),
    ])
    .await;

    let envs = [("BATHYAL_API_KEY", "bth_live_abcdef1234567890")];

    let out = run_cli(
        &["--base-url", &server.base_url, "monitors", "list"],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("acme"));

    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "monitors",
            "create",
            "--kind",
            "keyword",
            "--pattern",
            "acme",
        ],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("sec_once_123"));

    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "monitors",
            "pause",
            "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
        ],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "monitors",
            "resume",
            "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
        ],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let out = run_cli(
        &[
            "--base-url",
            &server.base_url,
            "monitors",
            "delete",
            "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
        ],
        &envs,
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let reqs = server.requests();
    assert_eq!(reqs.len(), 5);
    assert_eq!(reqs[2].method, "PATCH");
    assert_eq!(
        serde_json::from_str::<Value>(&reqs[2].body).unwrap()["status"],
        "paused"
    );
    assert_eq!(reqs[3].method, "PATCH");
    assert_eq!(
        serde_json::from_str::<Value>(&reqs[3].body).unwrap()["status"],
        "active"
    );
    assert_eq!(reqs[4].method, "DELETE");

    let _ = std::fs::remove_dir_all(&config_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_auth_login_status_and_logout_with_masking_and_permissions() {
    let config_dir = temp_dir("auth");
    let secret_key = "bth_live_abcdSUPERSECRET9999";

    let server = MockServer::start(vec![
        MockReply::json(200, json!({"hits": [], "cursor": null})),
        MockReply::json(200, json!({"hits": [], "cursor": null})),
        MockReply::json(403, json!({"error": "scope monitors:read required"})),
        MockReply::json(401, json!({"error": "invalid api key"})),
    ])
    .await;

    // 1. login via stdin saves config with mode 0600 on Unix and masks output
    let out = run_cli(
        &["auth", "login", "--api-key-stdin"],
        &[],
        Some(&format!("{secret_key}\n")),
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("bth_live_abcd..."));
    assert!(!out.stdout.contains("SUPERSECRET"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let cfg_path = config_dir.join("bathyal").join("config.toml");
        let mode = std::fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "config.toml must have 0600 permissions");
    }

    // 2. status with 200 -> valid (exit 0), masked key
    let out = run_cli(
        &["--base-url", &server.base_url, "auth", "status"],
        &[],
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("bth_live_abcd..."));
    assert!(!out.stdout.contains("SUPERSECRET"));

    // 2b. BATHYAL_API_KEY env var takes precedence over stored config.toml
    let out = run_cli(
        &["--base-url", &server.base_url, "auth", "status"],
        &[("BATHYAL_API_KEY", "bth_live_envkOVERRIDE9999")],
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("bth_live_envk..."));
    assert!(!out.stdout.contains("OVERRIDE9999"));

    // 3. status with 403 -> still valid (exit 0)
    let out = run_cli(
        &["--base-url", &server.base_url, "auth", "status"],
        &[],
        None,
        &config_dir,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    // 4. status with 401 -> invalid (exit 3)
    let out = run_cli(
        &["--base-url", &server.base_url, "auth", "status"],
        &[],
        None,
        &config_dir,
    );
    assert_eq!(out.code, 3, "stdout: {} stderr: {}", out.stdout, out.stderr);

    // 5. logout removes stored key -> next status fails with exit 3
    let out = run_cli(&["auth", "logout"], &[], None, &config_dir);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let out = run_cli(
        &["--base-url", &server.base_url, "auth", "status"],
        &[],
        None,
        &config_dir,
    );
    assert_eq!(out.code, 3);

    let reqs = server.requests();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs[0].path_and_query, "/v1/hits?limit=1");
    assert_eq!(
        reqs[0].headers.get("authorization").unwrap(),
        "Bearer bth_live_abcdSUPERSECRET9999"
    );
    assert_eq!(
        reqs[1].headers.get("authorization").unwrap(),
        "Bearer bth_live_envkOVERRIDE9999"
    );

    let _ = std::fs::remove_dir_all(&config_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_exact_exit_codes_0_through_8_and_json_stderr() {
    let config_dir = temp_dir("exit-codes");

    // Exit 2: CLI usage error
    let out = run_cli(&["--definitely-invalid-flag"], &[], None, &config_dir);
    assert_eq!(out.code, 2);

    // Exit 3: missing API key
    let out = run_cli(&["--json", "monitors", "list"], &[], None, &config_dir);
    assert_eq!(out.code, 3);
    let err_json: Value = serde_json::from_str(out.stderr.trim()).expect("json stderr");
    assert!(err_json["error"].as_str().is_some());

    // HTTP error codes tested via mock server (use 3 replies for retryable 500/429 since default max_retries=2)
    let server = MockServer::start(vec![
        // exit 1: 500 (retried 2 times -> 3 attempts)
        MockReply::json(500, json!({"error": "boom"})).with_header("x-request-id", "r500"),
        MockReply::json(500, json!({"error": "boom"})).with_header("x-request-id", "r500"),
        MockReply::json(500, json!({"error": "boom"})).with_header("x-request-id", "r500"),
        // exit 3: 401
        MockReply::json(401, json!({"error": "bad key"})).with_header("x-request-id", "r401"),
        // exit 3: 403
        MockReply::json(403, json!({"error": "no scope"})).with_header("x-request-id", "r403"),
        // exit 4: 402
        MockReply::json(402, json!({"error": "no funds"})).with_header("x-request-id", "r402"),
        // exit 5: 404
        MockReply::json(404, json!({"error": "missing"})).with_header("x-request-id", "r404"),
        // exit 6: 400
        MockReply::json(400, json!({"error": "bad query"})).with_header("x-request-id", "r400"),
        // exit 6: 409
        MockReply::json(409, json!({"error": "conflict"})).with_header("x-request-id", "r409"),
        // exit 7: 429 (with Retry-After: 0 so test is instant, 3 attempts)
        MockReply::json(429, json!({"error": "slow"})).with_header("retry-after", "0"),
        MockReply::json(429, json!({"error": "slow"})).with_header("retry-after", "0"),
        MockReply::json(429, json!({"error": "slow"})).with_header("retry-after", "0"),
        // exit 8: 502 from fetch (never retried)
        MockReply::json(502, json!({"error": "upstream bad gateway"}))
            .with_header("x-request-id", "r502"),
        // exit 8: 504 from fetch (never retried)
        MockReply::json(504, json!({"error": "upstream timeout"}))
            .with_header("x-request-id", "r504"),
        // exit 1: 502 from non-fetch (monitors list)
        MockReply::json(502, json!({"error": "bad gateway"})),
    ])
    .await;

    let envs = [("BATHYAL_API_KEY", "bth_live_abcdef1234567890")];

    type ExitCheck<'a> = (&'a [&'a str], i32, Option<u64>, Option<&'a str>);
    let checks: Vec<ExitCheck<'_>> = vec![
        (&["monitors", "list"], 1, Some(500), Some("r500")),
        (&["monitors", "list"], 3, Some(401), Some("r401")),
        (&["monitors", "list"], 3, Some(403), Some("r403")),
        (&["search", "acme"], 4, Some(402), Some("r402")),
        (&["versions", "get", "999"], 5, Some(404), Some("r404")),
        (&["search", "acme"], 6, Some(400), Some("r400")),
        (&["monitors", "list"], 6, Some(409), Some("r409")),
        (&["monitors", "list"], 7, Some(429), None),
        (&["fetch", "http://ex.onion/"], 8, Some(502), Some("r502")),
        (&["fetch", "http://ex.onion/"], 8, Some(504), Some("r504")),
        (&["monitors", "list"], 1, Some(502), None),
    ];

    for (cmd_args, expected_code, expected_status, expected_req_id) in checks {
        let mut args = vec!["--base-url", server.base_url.as_str(), "--json"];
        args.extend_from_slice(cmd_args);
        let out = run_cli(&args, &envs, None, &config_dir);
        assert_eq!(
            out.code, expected_code,
            "cmd={cmd_args:?} expected={expected_code} got={} stderr={}",
            out.code, out.stderr
        );
        let err_json: Value = serde_json::from_str(out.stderr.trim()).unwrap_or_else(|e| {
            panic!("invalid JSON stderr for {cmd_args:?}: {e}: {}", out.stderr)
        });
        if let Some(st) = expected_status {
            assert_eq!(err_json["status"].as_u64(), Some(st));
        }
        if let Some(rid) = expected_req_id {
            assert_eq!(err_json["request_id"].as_str(), Some(rid));
        }
    }

    let _ = std::fs::remove_dir_all(&config_dir);
}

use std::fmt::Display;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, USER_AGENT};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{error_from_response, extract_request_id, format_body_preview, BathyalError};
use crate::models;
use crate::pagination::{paginate, Paginator};
use crate::SDK_VERSION;

/// Default Bathyal API base URL.
pub const DEFAULT_BASE_URL: &str = "https://api.bathyal.ai";
/// Default per-request HTTP timeout (70 seconds).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(70);
/// Default maximum number of retry attempts.
pub const DEFAULT_MAX_RETRIES: u32 = 2;

const INITIAL_BACKOFF_MS: u64 = 500;
const MAX_BACKOFF_MS: u64 = 8_000;

type SleepFuture = Pin<Box<dyn Future<Output = ()> + Send>>;
type SleepFn = Arc<dyn Fn(Duration) -> SleepFuture + Send + Sync>;

/// Query parameters for listing organization or monitor hits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListHitsParams {
    pub limit: Option<i64>,
    pub delivery_status: Option<models::HitDeliveryStatus>,
    pub cursor: Option<String>,
}

impl models::SearchRequest {
    /// Builds a keyword or identifier search request.
    pub fn from_query(query: impl Into<String>) -> Self {
        Self {
            query: Some(query.into()),
            ..Self::new()
        }
    }

    /// Builds a natural-language semantic search request.
    pub fn from_objective(objective: impl Into<String>) -> Self {
        Self {
            objective: Some(objective.into()),
            ..Self::new()
        }
    }

    /// Sets the retrieval mode (`auto`, `keyword`, or `hybrid`).
    pub fn with_mode(mut self, mode: models::SearchMode) -> Self {
        self.mode = Some(mode);
        self
    }

    /// Configures plain Markdown excerpts returned per result.
    pub fn with_excerpts(mut self, excerpts: models::ExcerptsConfig) -> Self {
        self.excerpts = Some(excerpts);
        self
    }

    /// Enables plain Markdown excerpts with the server's default character budget.
    pub fn with_default_excerpts(mut self) -> Self {
        self.excerpts = Some(models::ExcerptsConfig::new());
        self
    }

    /// Sets the maximum number of results to return per page.
    pub fn with_limit(mut self, limit: i64) -> Self {
        self.limit = Some(limit);
        self
    }
}

impl models::ExtractRequest {
    /// Builds an extraction request for an archived version ID.
    pub fn from_version_id(version_id: i64) -> Self {
        Self {
            version_id: Some(version_id),
            ..Self::new()
        }
    }

    /// Builds an extraction request for a target URL.
    pub fn from_url(url: impl Into<String>) -> Self {
        Self {
            url: Some(url.into()),
            ..Self::new()
        }
    }

    /// Sets an RFC 3339 point-in-time snapshot timestamp for `url` lookups.
    pub fn with_as_of(mut self, as_of: impl Into<String>) -> Self {
        self.as_of = Some(as_of.into());
        self
    }

    /// Restricts structured extraction to the specified record types.
    pub fn with_types(mut self, types: Vec<models::ExtractType>) -> Self {
        self.types = Some(types);
        self
    }
}

/// Response returned when creating a monitor, including the one-time webhook signing secret
/// when a webhook URL was provided.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CreateMonitorResponse {
    #[serde(flatten)]
    pub monitor: models::Monitor,
    #[serde(default)]
    pub secret: Option<String>,
}

/// Response returned when updating a monitor, including a new signing secret only when
/// `webhook_url` was set or changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UpdateMonitorResponse {
    #[serde(flatten)]
    pub monitor: models::Monitor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

/// Raw HTTP response returned by [`Bathyal::raw_request`].
#[derive(Clone, Debug)]
pub struct RawResponse {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

struct BathyalInner {
    http: reqwest::Client,
    base_url: Url,
    max_retries: u32,
    sleeper: SleepFn,
}

/// Builder for configuring a [`Bathyal`] API client.
pub struct BathyalBuilder {
    api_key: Option<String>,
    base_url: Option<String>,
    timeout: Duration,
    max_retries: u32,
    sleeper: Option<SleepFn>,
}

impl Default for BathyalBuilder {
    fn default() -> Self {
        Self {
            api_key: None,
            base_url: None,
            timeout: DEFAULT_TIMEOUT,
            max_retries: DEFAULT_MAX_RETRIES,
            sleeper: None,
        }
    }
}

impl BathyalBuilder {
    /// Sets the Bathyal API key. When omitted, falls back to `BATHYAL_API_KEY`.
    pub fn api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    /// Overrides the Bathyal API base URL (default: `https://api.bathyal.ai`).
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    /// Overrides the per-request HTTP timeout (default: 70 seconds).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Overrides the maximum number of retry attempts (default: 2).
    pub fn max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Injects a custom async sleep function used between retries.
    pub fn sleeper<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Duration) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.sleeper = Some(Arc::new(move |d| Box::pin(f(d))));
        self
    }

    /// Builds the configured [`Bathyal`] client.
    pub fn build(self) -> Result<Bathyal, BathyalError> {
        let api_key = match self.api_key {
            Some(key) => key,
            None => std::env::var("BATHYAL_API_KEY").unwrap_or_default(),
        };
        let api_key = api_key.trim().to_string();
        if api_key.is_empty() {
            return Err(BathyalError::Authentication {
                status: None,
                message: "Missing Bathyal API key. Pass api_key or set BATHYAL_API_KEY.".into(),
                request_id: None,
            });
        }

        if self.timeout.is_zero() {
            return Err(BathyalError::Config {
                message: "timeout must be greater than zero".into(),
            });
        }

        let raw_base = self
            .base_url
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
        let trimmed_base = raw_base.trim().trim_end_matches('/');
        let base_url = Url::parse(trimmed_base).map_err(|err| BathyalError::Config {
            message: format!("Invalid base_url '{raw_base}': {err}"),
        })?;
        if !matches!(base_url.scheme(), "http" | "https") {
            return Err(BathyalError::Config {
                message: format!("base_url must use http or https scheme: '{raw_base}'"),
            });
        }

        let mut default_headers = HeaderMap::new();
        let auth_value = HeaderValue::from_str(&format!("Bearer {api_key}")).map_err(|err| {
            BathyalError::Config {
                message: format!("Invalid API key header value: {err}"),
            }
        })?;
        default_headers.insert(AUTHORIZATION, auth_value);
        let ua_value =
            HeaderValue::from_str(&format!("bathyal-rust/{SDK_VERSION}")).map_err(|err| {
                BathyalError::Config {
                    message: format!("Invalid User-Agent header value: {err}"),
                }
            })?;
        default_headers.insert(USER_AGENT, ua_value);

        let http = reqwest::Client::builder()
            .timeout(self.timeout)
            .default_headers(default_headers)
            .build()
            .map_err(|err| BathyalError::Config {
                message: format!("Failed to construct HTTP client: {err}"),
            })?;

        let sleeper: SleepFn = self
            .sleeper
            .unwrap_or_else(|| Arc::new(|d| Box::pin(tokio::time::sleep(d))));

        Ok(Bathyal {
            inner: Arc::new(BathyalInner {
                http,
                base_url,
                max_retries: self.max_retries,
                sleeper,
            }),
        })
    }
}

/// Ergonomic async client for the Bathyal API.
#[derive(Clone)]
pub struct Bathyal {
    inner: Arc<BathyalInner>,
}

impl std::fmt::Debug for Bathyal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bathyal")
            .field("base_url", &self.inner.base_url.as_str())
            .field("max_retries", &self.inner.max_retries)
            .finish()
    }
}

impl Bathyal {
    /// Returns a [`BathyalBuilder`] with default settings.
    pub fn builder() -> BathyalBuilder {
        BathyalBuilder::default()
    }

    /// Creates a client using the given API key and default settings.
    pub fn new(api_key: impl Into<String>) -> Result<Self, BathyalError> {
        Self::builder().api_key(api_key).build()
    }

    /// Searches indexed Tor v3 onion pages and Telegram posts (`POST /v1/search`).
    pub async fn search(
        &self,
        request: &models::SearchRequest,
    ) -> Result<models::SearchResponse, BathyalError> {
        let raw = self
            .send_json_body(
                Method::POST,
                &["v1", "search"],
                &[],
                Some(request),
                None,
                true,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Fetches a live `.onion` page or archived snapshot (`POST /v1/fetch`).
    pub async fn fetch(
        &self,
        request: &models::FetchRequest,
    ) -> Result<models::FetchResult, BathyalError> {
        let raw = self
            .send_json_body(
                Method::POST,
                &["v1", "fetch"],
                &[],
                Some(request),
                None,
                true,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Extracts structured intelligence from an archived version or live URL (`POST /v1/extract`).
    pub async fn extract(
        &self,
        request: &models::ExtractRequest,
    ) -> Result<models::ExtractResponse, BathyalError> {
        let raw = self
            .send_json_body(
                Method::POST,
                &["v1", "extract"],
                &[],
                Some(request),
                None,
                true,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Retrieves full structured metadata and Markdown for an archived version (`GET /v1/versions/{id}`
    /// with `Accept: application/json`).
    pub async fn get_version(&self, id: i64) -> Result<models::VersionDetail, BathyalError> {
        let id_str = id.to_string();
        let raw = self
            .send_no_body(
                Method::GET,
                &["v1", "versions", &id_str],
                &[],
                Some("application/json"),
                true,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Retrieves raw Markdown for an archived version (`GET /v1/versions/{id}` with
    /// `Accept: text/markdown`).
    pub async fn get_version_markdown(&self, id: i64) -> Result<String, BathyalError> {
        let id_str = id.to_string();
        let raw = self
            .send_no_body(
                Method::GET,
                &["v1", "versions", &id_str],
                &[],
                Some("text/markdown"),
                true,
            )
            .await?;
        String::from_utf8(raw.body.to_vec()).map_err(|err| BathyalError::BadResponse {
            status: Some(raw.status),
            message: format!(
                "Response body is not valid UTF-8 (HTTP {}): {err}",
                raw.status
            ),
            request_id: extract_request_id(&raw.headers),
        })
    }

    /// Creates a new monitor (`POST /v1/monitors`).
    pub async fn create_monitor(
        &self,
        request: &models::CreateMonitorRequest,
    ) -> Result<CreateMonitorResponse, BathyalError> {
        let raw = self
            .send_json_body(
                Method::POST,
                &["v1", "monitors"],
                &[],
                Some(request),
                None,
                false,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Lists all non-deleted monitors belonging to the organization (`GET /v1/monitors`).
    pub async fn list_monitors(&self) -> Result<models::MonitorsResponse, BathyalError> {
        let raw = self
            .send_no_body(Method::GET, &["v1", "monitors"], &[], None, true)
            .await?;
        parse_json_response(raw)
    }

    /// Updates a monitor's status or webhook URL (`PATCH /v1/monitors/{id}`).
    pub async fn update_monitor(
        &self,
        id: impl Display,
        request: &models::UpdateMonitorRequest,
    ) -> Result<UpdateMonitorResponse, BathyalError> {
        let id_str = id.to_string();
        let raw = self
            .send_json_body(
                Method::PATCH,
                &["v1", "monitors", &id_str],
                &[],
                Some(request),
                None,
                false,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Soft-deletes a monitor (`DELETE /v1/monitors/{id}`), verifying HTTP `204 No Content`.
    pub async fn delete_monitor(&self, id: impl Display) -> Result<(), BathyalError> {
        let id_str = id.to_string();
        let raw = self
            .send_no_body(
                Method::DELETE,
                &["v1", "monitors", &id_str],
                &[],
                None,
                true,
            )
            .await?;
        if raw.status != 204 {
            let preview = format_body_preview(&raw.body);
            let suffix = if preview.is_empty() {
                String::new()
            } else {
                format!(": {preview}")
            };
            return Err(BathyalError::BadResponse {
                status: Some(raw.status),
                message: format!(
                    "Expected HTTP 204 No Content, got HTTP {}{suffix}",
                    raw.status
                ),
                request_id: extract_request_id(&raw.headers),
            });
        }
        Ok(())
    }

    /// Rotates a monitor's webhook signing secret (`POST /v1/monitors/{id}/rotate-secret`).
    pub async fn rotate_monitor_secret(
        &self,
        id: impl Display,
    ) -> Result<models::RotateSecretResponse, BathyalError> {
        let id_str = id.to_string();
        let raw = self
            .send_no_body(
                Method::POST,
                &["v1", "monitors", &id_str, "rotate-secret"],
                &[],
                None,
                false,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Sends a signed test webhook for a monitor (`POST /v1/monitors/{id}/test`).
    pub async fn test_monitor_webhook(
        &self,
        id: impl Display,
    ) -> Result<models::TestWebhookResponse, BathyalError> {
        let id_str = id.to_string();
        let raw = self
            .send_no_body(
                Method::POST,
                &["v1", "monitors", &id_str, "test"],
                &[],
                None,
                false,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Lists hits for a single monitor (`GET /v1/monitors/{id}/hits`).
    pub async fn list_monitor_hits(
        &self,
        id: impl Display,
        params: &ListHitsParams,
    ) -> Result<models::HitsResponse, BathyalError> {
        let id_str = id.to_string();
        let query = build_hits_query(params);
        let raw = self
            .send_no_body(
                Method::GET,
                &["v1", "monitors", &id_str, "hits"],
                &query,
                None,
                true,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Lists recent hits across all organization monitors (`GET /v1/hits`).
    pub async fn list_hits(
        &self,
        params: &ListHitsParams,
    ) -> Result<models::HitsResponse, BathyalError> {
        let query = build_hits_query(params);
        let raw = self
            .send_no_body(Method::GET, &["v1", "hits"], &query, None, true)
            .await?;
        parse_json_response(raw)
    }

    /// Attempts immediate redelivery of a pending or failed monitor hit
    /// (`POST /v1/monitors/{id}/hits/{hit_id}/redeliver`).
    pub async fn redeliver_hit(
        &self,
        monitor_id: impl Display,
        hit_id: impl Display,
    ) -> Result<models::Hit, BathyalError> {
        let monitor_str = monitor_id.to_string();
        let hit_str = hit_id.to_string();
        let raw = self
            .send_no_body(
                Method::POST,
                &[
                    "v1",
                    "monitors",
                    &monitor_str,
                    "hits",
                    &hit_str,
                    "redeliver",
                ],
                &[],
                None,
                false,
            )
            .await?;
        parse_json_response(raw)
    }

    /// Paginates search results up to `max_items` total items.
    pub fn search_iter(
        &self,
        request: models::SearchRequest,
        max_items: usize,
    ) -> Paginator<models::SearchResult> {
        let client = self.clone();
        let requested_limit = request.limit;
        let initial_cursor = request.cursor.clone();
        paginate(
            max_items,
            requested_limit,
            initial_cursor,
            move |limit, cursor| {
                let client = client.clone();
                let mut req = request.clone();
                req.limit = Some(limit);
                req.cursor = cursor;
                async move {
                    let page = client.search(&req).await?;
                    Ok((page.results, page.cursor))
                }
            },
        )
    }

    /// Paginates organization hits up to `max_items` total items.
    pub fn list_hits_iter(
        &self,
        params: ListHitsParams,
        max_items: usize,
    ) -> Paginator<models::Hit> {
        let client = self.clone();
        let requested_limit = params.limit;
        let initial_cursor = params.cursor.clone();
        paginate(
            max_items,
            requested_limit,
            initial_cursor,
            move |limit, cursor| {
                let client = client.clone();
                let mut p = params.clone();
                p.limit = Some(limit);
                p.cursor = cursor;
                async move {
                    let page = client.list_hits(&p).await?;
                    Ok((page.hits, page.cursor))
                }
            },
        )
    }

    /// Paginates hits for a single monitor up to `max_items` total items.
    pub fn list_monitor_hits_iter(
        &self,
        monitor_id: impl Display,
        params: ListHitsParams,
        max_items: usize,
    ) -> Paginator<models::Hit> {
        let client = self.clone();
        let monitor_id = monitor_id.to_string();
        let requested_limit = params.limit;
        let initial_cursor = params.cursor.clone();
        paginate(
            max_items,
            requested_limit,
            initial_cursor,
            move |limit, cursor| {
                let client = client.clone();
                let monitor_id = monitor_id.clone();
                let mut p = params.clone();
                p.limit = Some(limit);
                p.cursor = cursor;
                async move {
                    let page = client.list_monitor_hits(&monitor_id, &p).await?;
                    Ok((page.hits, page.cursor))
                }
            },
        )
    }

    /// Sends a raw authenticated HTTP request against the configured base URL with the SDK's
    /// retry and error-mapping rules, returning the verbatim response bytes on 2xx.
    pub async fn raw_request(
        &self,
        method: Method,
        path_and_query: &str,
        query: &[(&str, String)],
        json_body: Option<&serde_json::Value>,
        accept: Option<&str>,
        idempotent: bool,
    ) -> Result<RawResponse, BathyalError> {
        let url = self.build_raw_url(path_and_query, query)?;
        let body_bytes = match json_body {
            Some(val) => Some(serde_json::to_vec(val).map_err(|err| BathyalError::Config {
                message: format!("Failed to serialize request JSON: {err}"),
            })?),
            None => None,
        };
        let effective_idempotent = idempotent || is_idempotent_api_request(&method, path_and_query);
        self.execute(method, url, body_bytes, accept, effective_idempotent)
            .await
    }

    fn build_segments_url(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<Url, BathyalError> {
        let mut url = self.inner.base_url.clone();
        {
            let mut path_segments = url.path_segments_mut().map_err(|()| BathyalError::Config {
                message: "base_url cannot be a base".into(),
            })?;
            path_segments.pop_if_empty();
            for seg in segments {
                path_segments.push(seg);
            }
        }
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    fn build_raw_url(
        &self,
        path_and_query: &str,
        query: &[(&str, String)],
    ) -> Result<Url, BathyalError> {
        let trimmed = path_and_query.trim();
        let normalized = if trimmed.starts_with('/') {
            trimmed.to_string()
        } else {
            format!("/{trimmed}")
        };
        let joined = format!(
            "{}{}",
            self.inner.base_url.as_str().trim_end_matches('/'),
            normalized
        );
        let mut url = Url::parse(&joined).map_err(|err| BathyalError::Config {
            message: format!("Invalid API path '{path_and_query}': {err}"),
        })?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    async fn send_no_body(
        &self,
        method: Method,
        segments: &[&str],
        query: &[(&str, String)],
        accept: Option<&str>,
        idempotent: bool,
    ) -> Result<RawResponse, BathyalError> {
        let url = self.build_segments_url(segments, query)?;
        self.execute(method, url, None, accept, idempotent).await
    }

    async fn send_json_body<T: Serialize>(
        &self,
        method: Method,
        segments: &[&str],
        query: &[(&str, String)],
        body: Option<&T>,
        accept: Option<&str>,
        idempotent: bool,
    ) -> Result<RawResponse, BathyalError> {
        let url = self.build_segments_url(segments, query)?;
        let body_bytes = match body {
            Some(payload) => {
                Some(
                    serde_json::to_vec(payload).map_err(|err| BathyalError::Config {
                        message: format!("Failed to serialize request JSON: {err}"),
                    })?,
                )
            }
            None => None,
        };
        self.execute(method, url, body_bytes, accept, idempotent)
            .await
    }

    async fn execute(
        &self,
        method: Method,
        url: Url,
        body: Option<Vec<u8>>,
        accept: Option<&str>,
        idempotent: bool,
    ) -> Result<RawResponse, BathyalError> {
        let max_retries = self.inner.max_retries;
        let accept_header = match accept {
            Some(val) => Some(
                HeaderValue::from_str(val).map_err(|err| BathyalError::Config {
                    message: format!("Invalid Accept header '{val}': {err}"),
                })?,
            ),
            None => None,
        };

        for attempt in 0..=max_retries {
            let mut req = self.inner.http.request(method.clone(), url.clone());
            if let Some(ref accept_val) = accept_header {
                req = req.header(ACCEPT, accept_val.clone());
            }
            if let Some(ref bytes) = body {
                req = req
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(bytes.clone());
            }

            let response = match req.send().await {
                Ok(resp) => resp,
                Err(err) => {
                    let wrapped = classify_transport_error(err);
                    if idempotent && attempt < max_retries {
                        (self.inner.sleeper)(backoff_delay(attempt)).await;
                        continue;
                    }
                    return Err(wrapped);
                }
            };

            let status = response.status().as_u16();
            let headers = response.headers().clone();

            if response.status().is_success() {
                let bytes = match response.bytes().await {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        let wrapped = classify_transport_error(err);
                        if idempotent && attempt < max_retries {
                            (self.inner.sleeper)(backoff_delay(attempt)).await;
                            continue;
                        }
                        return Err(wrapped);
                    }
                };
                return Ok(RawResponse {
                    status,
                    headers,
                    body: bytes,
                });
            }

            let bytes = response.bytes().await.unwrap_or_default();
            let err = error_from_response(status, &headers, &bytes);
            if attempt < max_retries && should_retry_status(status, idempotent) {
                let delay = err.retry_after().unwrap_or_else(|| backoff_delay(attempt));
                (self.inner.sleeper)(delay).await;
                continue;
            }
            return Err(err);
        }

        Err(BathyalError::BadResponse {
            status: None,
            message: "Request failed after retries".into(),
            request_id: None,
        })
    }
}

pub fn normalize_api_path(path_and_query: &str) -> String {
    let trimmed = path_and_query.trim();
    let without_leading = trimmed.trim_start_matches('/');
    let parsed_path = Url::parse(&format!("http://bathyal.invalid/{without_leading}"))
        .map(|u| u.path().to_string())
        .unwrap_or_else(|_| "/".to_string());
    let collapsed: Vec<&str> = parsed_path.split('/').filter(|s| !s.is_empty()).collect();
    if collapsed.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", collapsed.join("/"))
    }
}

fn is_idempotent_api_request(method: &Method, path_and_query: &str) -> bool {
    matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::DELETE
    ) || (*method == Method::POST
        && matches!(
            normalize_api_path(path_and_query).as_str(),
            "/v1/search" | "/v1/fetch" | "/v1/extract"
        ))
}

fn should_retry_status(status: u16, idempotent: bool) -> bool {
    match status {
        429 => true,
        502 | 504 => false,
        500 | 503 => idempotent,
        _ => false,
    }
}

fn backoff_delay(attempt: u32) -> Duration {
    let shift = attempt.min(16);
    let ms = INITIAL_BACKOFF_MS.saturating_mul(1u64 << shift);
    Duration::from_millis(ms.min(MAX_BACKOFF_MS))
}

fn classify_transport_error(err: reqwest::Error) -> BathyalError {
    if err.is_timeout() {
        BathyalError::Timeout {
            message: format!("Request timed out: {err}"),
            source: Some(err),
        }
    } else {
        BathyalError::Connection {
            message: format!("Network request failed: {err}"),
            source: Some(err),
        }
    }
}

fn parse_json_response<T: DeserializeOwned>(raw: RawResponse) -> Result<T, BathyalError> {
    serde_json::from_slice::<T>(&raw.body).map_err(|err| {
        let preview = format_body_preview(&raw.body);
        let suffix = if preview.is_empty() {
            String::new()
        } else {
            format!(": {preview}")
        };
        BathyalError::BadResponse {
            status: Some(raw.status),
            message: format!(
                "Failed to parse JSON response (HTTP {}): {err}{suffix}",
                raw.status
            ),
            request_id: extract_request_id(&raw.headers),
        }
    })
}

fn build_hits_query(params: &ListHitsParams) -> Vec<(&'static str, String)> {
    let mut query = Vec::new();
    if let Some(limit) = params.limit {
        query.push(("limit", limit.to_string()));
    }
    if let Some(status) = params.delivery_status {
        query.push(("delivery_status", status.to_string()));
    }
    if let Some(ref cursor) = params.cursor {
        query.push(("cursor", cursor.clone()));
    }
    query
}

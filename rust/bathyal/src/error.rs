use std::time::{Duration, SystemTime};

use reqwest::header::HeaderMap;
use thiserror::Error;

use crate::models::ErrorResponse;

const MAX_BODY_PREVIEW_CHARS: usize = 200;

/// Typed errors returned by the Bathyal SDK.
#[derive(Debug, Error)]
pub enum BathyalError {
    /// Missing API key or HTTP 401 Unauthorized.
    #[error("{message}")]
    Authentication {
        status: Option<u16>,
        message: String,
        request_id: Option<String>,
    },
    /// HTTP 402 Payment Required (insufficient balance).
    #[error("{message}")]
    InsufficientBalance {
        status: u16,
        message: String,
        request_id: Option<String>,
    },
    /// HTTP 403 Forbidden (API key lacks required scope).
    #[error("{message}")]
    Forbidden {
        status: u16,
        message: String,
        request_id: Option<String>,
    },
    /// HTTP 404 Not Found.
    #[error("{message}")]
    NotFound {
        status: u16,
        message: String,
        request_id: Option<String>,
    },
    /// HTTP 409 Conflict.
    #[error("{message}")]
    Conflict {
        status: u16,
        message: String,
        request_id: Option<String>,
    },
    /// HTTP 429 Too Many Requests.
    #[error("{message}")]
    RateLimit {
        status: u16,
        message: String,
        request_id: Option<String>,
        retry_after: Option<Duration>,
    },
    /// HTTP 400, 413, 415, or 422 invalid request.
    #[error("{message}")]
    InvalidRequest {
        status: u16,
        message: String,
        request_id: Option<String>,
    },
    /// HTTP 5xx server or upstream error.
    #[error("{message}")]
    Server {
        status: u16,
        message: String,
        request_id: Option<String>,
    },
    /// Unexpected HTTP response status or unparseable response body (never retried).
    #[error("{message}")]
    BadResponse {
        status: Option<u16>,
        message: String,
        request_id: Option<String>,
    },
    /// Network or transport failure.
    #[error("{message}")]
    Connection {
        message: String,
        #[source]
        source: Option<reqwest::Error>,
    },
    /// Request timed out.
    #[error("{message}")]
    Timeout {
        message: String,
        #[source]
        source: Option<reqwest::Error>,
    },
    /// Invalid SDK configuration.
    #[error("{message}")]
    Config { message: String },
    /// Webhook signature verification failed.
    #[error("{message}")]
    WebhookSignature { message: String },
}

impl BathyalError {
    /// Returns the HTTP status code associated with this error, if any.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Authentication { status, .. } | Self::BadResponse { status, .. } => *status,
            Self::InsufficientBalance { status, .. }
            | Self::Forbidden { status, .. }
            | Self::NotFound { status, .. }
            | Self::Conflict { status, .. }
            | Self::RateLimit { status, .. }
            | Self::InvalidRequest { status, .. }
            | Self::Server { status, .. } => Some(*status),
            Self::Connection { .. }
            | Self::Timeout { .. }
            | Self::Config { .. }
            | Self::WebhookSignature { .. } => None,
        }
    }

    /// Returns the server `X-Request-Id` header value, if present.
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Authentication { request_id, .. }
            | Self::InsufficientBalance { request_id, .. }
            | Self::Forbidden { request_id, .. }
            | Self::NotFound { request_id, .. }
            | Self::Conflict { request_id, .. }
            | Self::RateLimit { request_id, .. }
            | Self::InvalidRequest { request_id, .. }
            | Self::Server { request_id, .. }
            | Self::BadResponse { request_id, .. } => request_id.as_deref(),
            Self::Connection { .. }
            | Self::Timeout { .. }
            | Self::Config { .. }
            | Self::WebhookSignature { .. } => None,
        }
    }

    /// Returns the parsed `Retry-After` duration for rate-limit errors, if present.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimit { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// Returns the human-readable error message.
    pub fn message(&self) -> &str {
        match self {
            Self::Authentication { message, .. }
            | Self::InsufficientBalance { message, .. }
            | Self::Forbidden { message, .. }
            | Self::NotFound { message, .. }
            | Self::Conflict { message, .. }
            | Self::RateLimit { message, .. }
            | Self::InvalidRequest { message, .. }
            | Self::Server { message, .. }
            | Self::BadResponse { message, .. }
            | Self::Connection { message, .. }
            | Self::Timeout { message, .. }
            | Self::Config { message }
            | Self::WebhookSignature { message } => message,
        }
    }
}

pub(crate) fn extract_request_id(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn format_body_preview(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    if trimmed.chars().count() <= MAX_BODY_PREVIEW_CHARS {
        return trimmed.to_string();
    }
    let prefix: String = trimmed.chars().take(MAX_BODY_PREVIEW_CHARS).collect();
    format!("{prefix}...")
}

pub(crate) fn parse_retry_after(header_value: &str) -> Option<Duration> {
    let trimmed = header_value.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(seconds) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }

    if let Ok(seconds) = trimmed.parse::<f64>() {
        if seconds.is_finite() && seconds >= 0.0 {
            return Some(Duration::from_secs_f64(seconds));
        }
        return None;
    }

    if let Ok(target) = httpdate::parse_http_date(trimmed) {
        let now = SystemTime::now();
        return Some(target.duration_since(now).unwrap_or(Duration::ZERO));
    }

    None
}

fn extract_error_message(status: u16, body: &[u8]) -> String {
    if let Ok(parsed) = serde_json::from_slice::<ErrorResponse>(body) {
        let trimmed = parsed.error.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let preview = format_body_preview(body);
    if !preview.is_empty() {
        return preview;
    }
    format!("HTTP {status}")
}

pub(crate) fn error_from_response(status: u16, headers: &HeaderMap, body: &[u8]) -> BathyalError {
    let message = extract_error_message(status, body);
    let request_id = extract_request_id(headers);

    match status {
        400 | 413 | 415 | 422 => BathyalError::InvalidRequest {
            status,
            message,
            request_id,
        },
        401 => BathyalError::Authentication {
            status: Some(status),
            message,
            request_id,
        },
        402 => BathyalError::InsufficientBalance {
            status,
            message,
            request_id,
        },
        403 => BathyalError::Forbidden {
            status,
            message,
            request_id,
        },
        404 => BathyalError::NotFound {
            status,
            message,
            request_id,
        },
        409 => BathyalError::Conflict {
            status,
            message,
            request_id,
        },
        429 => {
            let retry_after = headers
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(parse_retry_after);
            BathyalError::RateLimit {
                status,
                message,
                request_id,
                retry_after,
            }
        }
        500..=599 => BathyalError::Server {
            status,
            message,
            request_id,
        },
        _ => BathyalError::BadResponse {
            status: Some(status),
            message,
            request_id,
        },
    }
}

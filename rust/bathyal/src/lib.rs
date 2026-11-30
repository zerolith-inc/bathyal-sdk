//! Official Rust SDK for the Bathyal API.

#[allow(clippy::all, dead_code, unused_imports)]
pub mod apis;
#[allow(clippy::all, dead_code, unused_imports)]
pub mod models;

pub mod client;
pub mod error;
pub mod pagination;
pub mod webhook;

pub use crate::client::{
    Bathyal, BathyalBuilder, CreateMonitorResponse, ListHitsParams, RawResponse,
    UpdateMonitorResponse, DEFAULT_BASE_URL, DEFAULT_MAX_RETRIES, DEFAULT_TIMEOUT,
};
pub use crate::error::BathyalError;
pub use crate::pagination::Paginator;
pub use crate::webhook::{parse_webhook_hit, verify_webhook_signature};
pub use reqwest::Method;

pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme_doctests {}

//! Official Rust SDK for the Bathyal API.

#[allow(clippy::all, dead_code, unused_imports)]
pub mod apis;
#[allow(clippy::all, dead_code, unused_imports)]
pub mod models;

pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");

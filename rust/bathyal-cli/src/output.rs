use std::io::{self, IsTerminal, Write};

use bathyal::models::{
    ExtractResponse, Hit, HitsResponse, Monitor, MonitorsResponse, RotateSecretResponse,
    SearchResponse, TestWebhookResponse,
};
use bathyal::{BathyalError, CreateMonitorResponse, UpdateMonitorResponse};
use serde_json::json;

pub enum CliError {
    Usage(String),
    AuthMissing(String),
    Sdk { error: BathyalError, is_fetch: bool },
    Io(String),
}

impl CliError {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Usage(_) => 2,
            Self::AuthMissing(_) => 3,
            Self::Io(_) => 1,
            Self::Sdk { error, is_fetch } => exit_code_for_sdk_error(error, *is_fetch),
        }
    }

    pub fn print_stderr(&self, json_mode: bool) {
        let (message, status, request_id): (&str, Option<u16>, Option<&str>) = match self {
            Self::Usage(msg) | Self::AuthMissing(msg) | Self::Io(msg) => (msg.as_str(), None, None),
            Self::Sdk { error, .. } => (error.message(), error.status(), error.request_id()),
        };

        if json_mode {
            let payload = json!({
                "error": message,
                "status": status,
                "request_id": request_id,
            });
            let _ = writeln!(io::stderr(), "{payload}");
            return;
        }

        let styled = style_stderr("error:", "1;31");
        match (status, request_id) {
            (Some(st), Some(rid)) => {
                let _ = writeln!(
                    io::stderr(),
                    "{styled} {message} (HTTP {st}, request_id={rid})"
                );
            }
            (Some(st), None) => {
                let _ = writeln!(io::stderr(), "{styled} {message} (HTTP {st})");
            }
            (None, Some(rid)) => {
                let _ = writeln!(io::stderr(), "{styled} {message} (request_id={rid})");
            }
            (None, None) => {
                let _ = writeln!(io::stderr(), "{styled} {message}");
            }
        }
    }
}

pub fn exit_code_for_sdk_error(error: &BathyalError, is_fetch: bool) -> i32 {
    match error {
        BathyalError::Authentication { .. } | BathyalError::Forbidden { .. } => 3,
        BathyalError::InsufficientBalance { .. } => 4,
        BathyalError::NotFound { .. } => 5,
        BathyalError::InvalidRequest { .. } | BathyalError::Conflict { .. } => 6,
        BathyalError::RateLimit { .. } => 7,
        BathyalError::Server { status, .. } => {
            if is_fetch && matches!(status, 502 | 504) {
                8
            } else {
                1
            }
        }
        BathyalError::Connection { .. }
        | BathyalError::Timeout { .. }
        | BathyalError::BadResponse { .. }
        | BathyalError::Config { .. }
        | BathyalError::WebhookSignature { .. } => 1,
    }
}

fn color_allowed(is_tty: bool) -> bool {
    is_tty
        && std::env::var_os("NO_COLOR")
            .map(|v| v.is_empty())
            .unwrap_or(true)
}

fn style_stdout(text: &str, code: &str) -> String {
    if color_allowed(io::stdout().is_terminal()) {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn style_stderr(text: &str, code: &str) -> String {
    if color_allowed(io::stderr().is_terminal()) {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

pub fn write_verbatim(bytes: &[u8]) -> Result<(), CliError> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(bytes)
        .map_err(|err| CliError::Io(format!("Failed to write stdout: {err}")))?;
    stdout
        .flush()
        .map_err(|err| CliError::Io(format!("Failed to flush stdout: {err}")))?;
    Ok(())
}

pub fn write_text(text: &str) -> Result<(), CliError> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .map_err(|err| CliError::Io(format!("Failed to write stdout: {err}")))?;
    if !text.ends_with('\n') {
        stdout
            .write_all(b"\n")
            .map_err(|err| CliError::Io(format!("Failed to write stdout: {err}")))?;
    }
    Ok(())
}

pub fn print_search_results(res: &SearchResponse) -> Result<(), CliError> {
    if res.results.is_empty() {
        return write_text("No results.");
    }
    let mut out = String::new();
    for item in &res.results {
        let title = item.title.as_deref().unwrap_or("(untitled)");
        let header = style_stdout(title, "1");
        let meta = style_stdout(
            &format!(
                "[{}] version={} source={} score={:.2}",
                item.network, item.version_id, item.source, item.score
            ),
            "2",
        );
        out.push_str(&format!("{header}\n{meta}\n{}\n", item.url));
        if !item.excerpts.is_empty() {
            for excerpt in &item.excerpts {
                out.push_str(&format!("{excerpt}\n"));
            }
        } else if !item.snippet.is_empty() {
            out.push_str(&format!("{}\n", item.snippet));
        }
        out.push('\n');
    }
    if let Some(ref cursor) = res.cursor {
        out.push_str(&format!("next_cursor: {cursor}\n"));
    }
    write_text(&out)
}

pub fn print_extract_response(res: &ExtractResponse) -> Result<(), CliError> {
    let title = res.title.as_deref().unwrap_or("(untitled)");
    let header = style_stdout(title, "1");
    let version = res
        .version_id
        .map(|v| v.to_string())
        .unwrap_or_else(|| "live".to_string());
    let kind = res
        .kind
        .map(|k| k.to_string())
        .unwrap_or_else(|| "-".to_string());
    let meta = style_stdout(
        &format!(
            "[{}] version={} source={} kind={} complete={} truncated={}",
            res.network,
            version,
            res.source,
            kind,
            res.extraction.complete,
            res.extraction.truncated
        ),
        "2",
    );

    let mut out = format!("{header}\n{meta}\n{}\n", res.url);
    out.push_str(&format!(
        "victims={} listings={} posts={} identifiers={} indicators={} credential_exposure={}\n",
        res.victims.len(),
        res.listings.len(),
        res.posts.len(),
        res.identifiers.len(),
        res.indicators.len(),
        if res.credential_exposure.detected {
            format!("detected({})", res.credential_exposure.count)
        } else {
            "none".to_string()
        }
    ));

    if !res.victims.is_empty() {
        out.push_str("\nVictims:\n");
        for v in &res.victims {
            out.push_str(&format!("- {}", v.name));
            if let Some(ref domain) = v.domain {
                out.push_str(&format!(" ({domain})"));
            }
            if let Some(ref country) = v.country {
                out.push_str(&format!(" [{country}]"));
            }
            if let Some(ref size) = v.data_size {
                out.push_str(&format!(" size={size}"));
            }
            out.push('\n');
        }
    }

    if !res.listings.is_empty() {
        out.push_str("\nListings:\n");
        for l in &res.listings {
            out.push_str(&format!("- {}", l.title));
            if let Some(ref price) = l.price {
                out.push_str(&format!(" ({price})"));
            }
            if let Some(ref vendor) = l.vendor {
                out.push_str(&format!(" by {vendor}"));
            }
            out.push('\n');
        }
    }

    if !res.posts.is_empty() {
        out.push_str("\nPosts:\n");
        for p in &res.posts {
            let author = p.author.as_deref().unwrap_or("unknown");
            let post_title = p.title.as_deref().unwrap_or("(no title)");
            out.push_str(&format!("- {post_title} [author={author}]\n"));
        }
    }

    if !res.identifiers.is_empty() {
        out.push_str("\nIdentifiers:\n");
        for id in &res.identifiers {
            out.push_str(&format!("- {}: {}\n", id.kind, id.value));
        }
    }

    if !res.indicators.is_empty() {
        out.push_str("\nIndicators:\n");
        for ioc in &res.indicators {
            out.push_str(&format!("- {}: {}\n", ioc.kind, ioc.value));
        }
    }

    write_text(&out)
}

pub fn print_monitors(res: &MonitorsResponse) -> Result<(), CliError> {
    if res.monitors.is_empty() {
        return write_text("No monitors.");
    }
    let mut out = String::new();
    for m in &res.monitors {
        out.push_str(&format_monitor_line(m));
        out.push('\n');
    }
    write_text(&out)
}

pub fn print_created_monitor(res: &CreateMonitorResponse) -> Result<(), CliError> {
    let mut out = format!("{}\n", format_monitor_line(&res.monitor));
    if let Some(ref secret) = res.secret {
        out.push_str(&format!("secret: {secret}\n"));
    }
    write_text(&out)
}

pub fn print_updated_monitor(res: &UpdateMonitorResponse) -> Result<(), CliError> {
    let mut out = format!("{}\n", format_monitor_line(&res.monitor));
    if let Some(ref secret) = res.secret {
        out.push_str(&format!("secret: {secret}\n"));
    }
    write_text(&out)
}

pub fn print_rotated_secret(res: &RotateSecretResponse) -> Result<(), CliError> {
    write_text(&format!("secret: {}", res.secret))
}

pub fn print_test_webhook(res: &TestWebhookResponse) -> Result<(), CliError> {
    let status = res
        .http_status
        .map(|s| s.to_string())
        .unwrap_or_else(|| "-".to_string());
    let err = res.error.as_deref().unwrap_or("-");
    write_text(&format!(
        "ok={} http_status={} duration_ms={} error={}",
        res.ok, status, res.duration_ms, err
    ))
}

pub fn print_hits(res: &HitsResponse) -> Result<(), CliError> {
    if res.hits.is_empty() {
        return write_text("No hits.");
    }
    let mut out = String::new();
    for hit in &res.hits {
        out.push_str(&format_hit_line(hit));
        out.push('\n');
    }
    if let Some(ref cursor) = res.cursor {
        out.push_str(&format!("next_cursor: {cursor}\n"));
    }
    write_text(&out)
}

pub fn print_hit(hit: &Hit) -> Result<(), CliError> {
    write_text(&format_hit_line(hit))
}

fn format_monitor_line(m: &Monitor) -> String {
    let status = style_stdout(&m.status.to_string(), "1");
    let webhook = m.webhook_url.as_deref().unwrap_or("-");
    format!(
        "{}  {}  {}  {}:{}  hits_total={}  webhook={}",
        m.id, status, m.name, m.kind, m.pattern, m.hits_total, webhook
    )
}

fn format_hit_line(h: &Hit) -> String {
    format!(
        "{}  {}  monitor={}  version={}  [{}]  {}",
        h.id, h.delivery_status, h.monitor_name, h.version_id, h.network, h.url
    )
}

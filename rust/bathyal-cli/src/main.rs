mod config;
mod output;

use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::process::ExitCode;

use bathyal::models::{
    CreateMonitorRequest, ExcerptsConfig, ExtractRequest, ExtractType, FetchRequest,
    HitDeliveryStatus, MonitorFilters, MonitorKind, MutableMonitorStatus, Network, SearchMode,
    SearchRequest, SiteKind, UpdateMonitorRequest,
};
use bathyal::{Bathyal, BathyalError, ListHitsParams, Method};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::json;

use crate::config::{
    config_path, load_config, mask_api_key, resolve_api_key, resolve_base_url, save_config,
};
use crate::output::{
    print_created_monitor, print_extract_response, print_hit, print_hits, print_monitors,
    print_rotated_secret, print_search_results, print_test_webhook, print_updated_monitor,
    write_text, write_verbatim, CliError,
};

#[derive(Debug, Parser)]
#[command(name = "bathyal", version, about = "Official CLI for the Bathyal API")]
struct Cli {
    /// Print raw API JSON responses to stdout and structured JSON errors to stderr
    #[arg(long, global = true)]
    json: bool,

    /// Override the Bathyal API base URL
    #[arg(long, global = true, value_name = "URL")]
    base_url: Option<String>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Search indexed onion pages and Telegram posts
    Search(SearchArgs),
    /// Fetch a live onion page or archived snapshot
    Fetch(FetchArgs),
    /// Extract structured intelligence from an archived version or URL
    Extract(ExtractArgs),
    /// Read archived page or post versions
    Versions {
        #[command(subcommand)]
        command: VersionsCommand,
    },
    /// Manage real-time monitors and webhook hits
    Monitors {
        #[command(subcommand)]
        command: MonitorsCommand,
    },
    /// Send a raw authenticated HTTP request to the Bathyal API
    Api(ApiArgs),
    /// Manage Bathyal API authentication
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliSiteKind {
    #[value(name = "leak_site")]
    LeakSite,
    #[value(name = "market")]
    Market,
    #[value(name = "forum")]
    Forum,
    #[value(name = "paste")]
    Paste,
    #[value(name = "other")]
    Other,
}

impl From<CliSiteKind> for SiteKind {
    fn from(value: CliSiteKind) -> Self {
        match value {
            CliSiteKind::LeakSite => Self::LeakSite,
            CliSiteKind::Market => Self::Market,
            CliSiteKind::Forum => Self::Forum,
            CliSiteKind::Paste => Self::Paste,
            CliSiteKind::Other => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliNetwork {
    #[value(name = "onion")]
    Onion,
    #[value(name = "telegram")]
    Telegram,
}

impl From<CliNetwork> for Network {
    fn from(value: CliNetwork) -> Self {
        match value {
            CliNetwork::Onion => Self::Onion,
            CliNetwork::Telegram => Self::Telegram,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliMonitorKind {
    #[value(name = "keyword")]
    Keyword,
    #[value(name = "identifier")]
    Identifier,
    #[value(name = "domain")]
    Domain,
}

impl From<CliMonitorKind> for MonitorKind {
    fn from(value: CliMonitorKind) -> Self {
        match value {
            CliMonitorKind::Keyword => Self::Keyword,
            CliMonitorKind::Identifier => Self::Identifier,
            CliMonitorKind::Domain => Self::Domain,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliMutableMonitorStatus {
    #[value(name = "active")]
    Active,
    #[value(name = "paused")]
    Paused,
}

impl From<CliMutableMonitorStatus> for MutableMonitorStatus {
    fn from(value: CliMutableMonitorStatus) -> Self {
        match value {
            CliMutableMonitorStatus::Active => Self::Active,
            CliMutableMonitorStatus::Paused => Self::Paused,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliHitDeliveryStatus {
    #[value(name = "pending")]
    Pending,
    #[value(name = "delivered")]
    Delivered,
    #[value(name = "failed")]
    Failed,
    #[value(name = "skipped")]
    Skipped,
}

impl From<CliHitDeliveryStatus> for HitDeliveryStatus {
    fn from(value: CliHitDeliveryStatus) -> Self {
        match value {
            CliHitDeliveryStatus::Pending => Self::Pending,
            CliHitDeliveryStatus::Delivered => Self::Delivered,
            CliHitDeliveryStatus::Failed => Self::Failed,
            CliHitDeliveryStatus::Skipped => Self::Skipped,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliSearchMode {
    #[value(name = "auto")]
    Auto,
    #[value(name = "keyword")]
    Keyword,
    #[value(name = "hybrid")]
    Hybrid,
}

impl From<CliSearchMode> for SearchMode {
    fn from(value: CliSearchMode) -> Self {
        match value {
            CliSearchMode::Auto => Self::Auto,
            CliSearchMode::Keyword => Self::Keyword,
            CliSearchMode::Hybrid => Self::Hybrid,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliExtractType {
    #[value(name = "victims")]
    Victims,
    #[value(name = "listings")]
    Listings,
    #[value(name = "posts")]
    Posts,
}

impl From<CliExtractType> for ExtractType {
    fn from(value: CliExtractType) -> Self {
        match value {
            CliExtractType::Victims => Self::Victims,
            CliExtractType::Listings => Self::Listings,
            CliExtractType::Posts => Self::Posts,
        }
    }
}

#[derive(Debug, Args)]
struct SearchArgs {
    /// Query text, or '-' to read the query from stdin (mutually exclusive with --objective)
    query: Option<String>,
    /// Natural-language research goal, or '-' to read from stdin (mutually exclusive with QUERY)
    #[arg(long)]
    objective: Option<String>,
    /// Retrieval mode (auto, keyword, or hybrid)
    #[arg(long)]
    mode: Option<CliSearchMode>,
    /// Return plain Markdown excerpts per result
    #[arg(long)]
    excerpts: bool,
    /// Maximum total characters of Markdown excerpts per result (200-6000)
    #[arg(long)]
    excerpts_max_chars: Option<i32>,
    #[arg(long)]
    since: Option<String>,
    #[arg(long)]
    until: Option<String>,
    #[arg(long)]
    as_of: Option<String>,
    #[arg(long, value_delimiter = ',')]
    lang: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    kind: Vec<CliSiteKind>,
    #[arg(long, value_delimiter = ',')]
    network: Vec<CliNetwork>,
    #[arg(long, conflicts_with = "dead")]
    alive: bool,
    #[arg(long, conflicts_with = "alive")]
    dead: bool,
    #[arg(long)]
    site_id: Option<i64>,
    #[arg(long)]
    limit: Option<i64>,
    #[arg(long)]
    cursor: Option<String>,
}

#[derive(Debug, Args)]
struct FetchArgs {
    /// Target URL, or '-' to read the URL from stdin
    url: String,
    #[arg(long)]
    as_of: Option<String>,
}

#[derive(Debug, Args)]
struct ExtractArgs {
    /// Archived version ID to extract from (mutually exclusive with --url)
    #[arg(long)]
    version_id: Option<i64>,
    /// Target URL, or '-' to read the URL from stdin (mutually exclusive with --version-id)
    #[arg(long)]
    url: Option<String>,
    /// Structured record types to extract (victims, listings, posts)
    #[arg(long, value_delimiter = ',')]
    types: Vec<CliExtractType>,
    /// RFC 3339 point-in-time snapshot timestamp (valid only with --url)
    #[arg(long)]
    as_of: Option<String>,
}

#[derive(Debug, Subcommand)]
enum VersionsCommand {
    /// Fetch an archived version by ID
    Get { id: i64 },
}

#[derive(Debug, Subcommand)]
enum MonitorsCommand {
    /// List monitors
    List,
    /// Create a monitor
    Create(CreateMonitorArgs),
    /// Update a monitor's status or webhook URL
    Update(UpdateMonitorArgs),
    /// Pause a monitor
    Pause { id: String },
    /// Resume a paused monitor
    Resume { id: String },
    /// Delete a monitor
    Delete { id: String },
    /// Rotate a monitor's webhook signing secret
    RotateSecret { id: String },
    /// Send a synthetic test webhook for a monitor
    Test { id: String },
    /// List hits across all monitors or for one monitor ID
    Hits(HitsArgs),
    /// Redeliver a webhook hit
    Redeliver { id: String, hit_id: String },
}

#[derive(Debug, Args)]
struct CreateMonitorArgs {
    #[arg(long)]
    kind: CliMonitorKind,
    #[arg(long)]
    pattern: String,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    webhook_url: Option<String>,
    #[arg(long)]
    backfill_days: Option<i32>,
    #[arg(long, value_delimiter = ',')]
    lang: Vec<String>,
    #[arg(long = "filter-kind", alias = "site-kind", value_delimiter = ',')]
    filter_kind: Vec<CliSiteKind>,
    #[arg(long, value_delimiter = ',')]
    network: Vec<CliNetwork>,
}

#[derive(Debug, Args)]
struct UpdateMonitorArgs {
    id: String,
    #[arg(long)]
    status: Option<CliMutableMonitorStatus>,
    #[arg(long)]
    webhook_url: Option<String>,
}

#[derive(Debug, Args)]
struct HitsArgs {
    /// Optional monitor ID (omit for organization-wide hits)
    id: Option<String>,
    #[arg(long)]
    limit: Option<i64>,
    #[arg(long)]
    delivery_status: Option<CliHitDeliveryStatus>,
    #[arg(long)]
    cursor: Option<String>,
}

#[derive(Debug, Args)]
struct ApiArgs {
    /// HTTP method (GET, POST, PATCH, DELETE, PUT)
    method: String,
    /// API path (e.g. /v1/search)
    path: String,
    /// JSON request body, @file, or @- for stdin
    #[arg(short = 'd', long = "data")]
    data: Option<String>,
}

#[derive(Debug, Subcommand)]
enum AuthCommand {
    /// Store a Bathyal API key in local configuration
    Login {
        /// Read API key from stdin without prompting
        #[arg(long)]
        api_key_stdin: bool,
    },
    /// Verify the configured Bathyal API key
    Status,
    /// Remove the stored Bathyal API key
    Logout,
}

fn has_json_flag(args: impl IntoIterator<Item = OsString>) -> bool {
    args.into_iter()
        .skip(1)
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--json")
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            if matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                err.exit();
            }
            if has_json_flag(std::env::args_os()) {
                let rendered = err.render().to_string();
                let trimmed = rendered.trim();
                let message = trimmed.strip_prefix("error: ").unwrap_or(trimmed);
                CliError::Usage(message.to_string()).print_stderr(true);
                return ExitCode::from(2);
            }
            err.exit();
        }
    };
    let json_mode = cli.json;

    match run(cli).await {
        Ok(()) => ExitCode::from(0),
        Err(err) => {
            err.print_stderr(json_mode);
            ExitCode::from(err.exit_code() as u8)
        }
    }
}

async fn run(cli: Cli) -> Result<(), CliError> {
    match cli.command {
        Commands::Auth { command } => run_auth(command, cli.base_url.as_deref(), cli.json).await,
        Commands::Search(args) => {
            let req = build_search_request(args)?;
            let client = build_client(cli.base_url.as_deref())?;
            run_search(&client, req, cli.json).await
        }
        Commands::Fetch(args) => {
            let client = build_client(cli.base_url.as_deref())?;
            run_fetch(&client, args, cli.json).await
        }
        Commands::Extract(args) => {
            let req = build_extract_request(args)?;
            let client = build_client(cli.base_url.as_deref())?;
            run_extract(&client, req, cli.json).await
        }
        Commands::Versions {
            command: VersionsCommand::Get { id },
        } => {
            let client = build_client(cli.base_url.as_deref())?;
            run_version_get(&client, id, cli.json).await
        }
        Commands::Monitors { command } => {
            let client = build_client(cli.base_url.as_deref())?;
            run_monitors(&client, command, cli.json).await
        }
        Commands::Api(args) => {
            let client = build_client(cli.base_url.as_deref())?;
            run_api(&client, args).await
        }
    }
}

fn build_client(cli_base_url: Option<&str>) -> Result<Bathyal, CliError> {
    let path = config_path().map_err(CliError::Io)?;
    let stored = load_config(&path).map_err(CliError::Io)?;
    let Some((api_key, _)) = resolve_api_key(&stored) else {
        return Err(CliError::AuthMissing(
            "Missing Bathyal API key. Run `bathyal auth login` or set BATHYAL_API_KEY.".into(),
        ));
    };
    let base_url = resolve_base_url(cli_base_url, &stored);
    Bathyal::builder()
        .api_key(api_key)
        .base_url(base_url)
        .build()
        .map_err(|error| CliError::Sdk {
            error,
            is_fetch: false,
        })
}

fn read_stdin_trimmed(label: &str) -> Result<String, CliError> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|err| CliError::Io(format!("Failed to read {label} from stdin: {err}")))?;
    let trimmed = buf.trim().to_string();
    if trimmed.is_empty() {
        return Err(CliError::Usage(format!(
            "Expected non-empty {label} on stdin"
        )));
    }
    Ok(trimmed)
}

fn build_search_request(args: SearchArgs) -> Result<SearchRequest, CliError> {
    let mut req = match (args.query, args.objective) {
        (Some(_), Some(_)) => {
            return Err(CliError::Usage(
                "Specify either a positional query or --objective, not both".into(),
            ));
        }
        (None, None) => {
            return Err(CliError::Usage(
                "Specify either a positional query or --objective".into(),
            ));
        }
        (Some(raw_query), None) => {
            let query = if raw_query == "-" {
                read_stdin_trimmed("query")?
            } else {
                raw_query
            };
            SearchRequest::from_query(query)
        }
        (None, Some(raw_objective)) => {
            let objective = if raw_objective == "-" {
                read_stdin_trimmed("objective")?
            } else {
                raw_objective
            };
            SearchRequest::from_objective(objective)
        }
    };

    req.mode = args.mode.map(Into::into);
    if args.excerpts || args.excerpts_max_chars.is_some() {
        req.excerpts = Some(ExcerptsConfig {
            max_chars_per_result: args.excerpts_max_chars,
        });
    }
    req.since = args.since;
    req.until = args.until;
    req.as_of = args.as_of;
    if !args.lang.is_empty() {
        req.lang = Some(args.lang);
    }
    if !args.kind.is_empty() {
        req.kind = Some(args.kind.into_iter().map(Into::into).collect());
    }
    if !args.network.is_empty() {
        req.network = Some(args.network.into_iter().map(Into::into).collect());
    }
    if args.alive {
        req.alive = Some(true);
    } else if args.dead {
        req.alive = Some(false);
    }
    req.site_id = args.site_id;
    req.limit = args.limit;
    req.cursor = args.cursor;
    Ok(req)
}

async fn run_search(client: &Bathyal, req: SearchRequest, json_mode: bool) -> Result<(), CliError> {
    if json_mode {
        let body = serde_json::to_value(&req)
            .map_err(|err| CliError::Usage(format!("Invalid search request: {err}")))?;
        let raw = client
            .raw_request(
                Method::POST,
                "/v1/search",
                &[],
                Some(&body),
                Some("application/json"),
                true,
            )
            .await
            .map_err(|error| CliError::Sdk {
                error,
                is_fetch: false,
            })?;
        return write_verbatim(&raw.body);
    }

    let res = client.search(&req).await.map_err(|error| CliError::Sdk {
        error,
        is_fetch: false,
    })?;
    print_search_results(&res)
}

fn build_extract_request(args: ExtractArgs) -> Result<ExtractRequest, CliError> {
    let mut req = match (args.version_id, args.url) {
        (Some(_), Some(_)) => {
            return Err(CliError::Usage(
                "Specify either --version-id or --url, not both".into(),
            ));
        }
        (None, None) => {
            return Err(CliError::Usage(
                "Specify either --version-id or --url".into(),
            ));
        }
        (Some(version_id), None) => {
            if args.as_of.is_some() {
                return Err(CliError::Usage(
                    "--as-of is only valid with --url, not --version-id".into(),
                ));
            }
            ExtractRequest::from_version_id(version_id)
        }
        (None, Some(raw_url)) => {
            let url = if raw_url == "-" {
                read_stdin_trimmed("URL")?
            } else {
                raw_url
            };
            let mut req = ExtractRequest::from_url(url);
            req.as_of = args.as_of;
            req
        }
    };

    if !args.types.is_empty() {
        req.types = Some(args.types.into_iter().map(Into::into).collect());
    }
    Ok(req)
}

async fn run_extract(
    client: &Bathyal,
    req: ExtractRequest,
    json_mode: bool,
) -> Result<(), CliError> {
    if json_mode {
        let body = serde_json::to_value(&req)
            .map_err(|err| CliError::Usage(format!("Invalid extract request: {err}")))?;
        let raw = client
            .raw_request(
                Method::POST,
                "/v1/extract",
                &[],
                Some(&body),
                Some("application/json"),
                true,
            )
            .await
            .map_err(|error| CliError::Sdk {
                error,
                is_fetch: true,
            })?;
        return write_verbatim(&raw.body);
    }

    let res = client.extract(&req).await.map_err(|error| CliError::Sdk {
        error,
        is_fetch: true,
    })?;
    print_extract_response(&res)
}

async fn run_fetch(client: &Bathyal, args: FetchArgs, json_mode: bool) -> Result<(), CliError> {
    let url = if args.url == "-" {
        read_stdin_trimmed("URL")?
    } else {
        args.url
    };

    let mut req = FetchRequest::new(url);
    req.as_of = args.as_of;

    if json_mode {
        let body = serde_json::to_value(&req)
            .map_err(|err| CliError::Usage(format!("Invalid fetch request: {err}")))?;
        let raw = client
            .raw_request(
                Method::POST,
                "/v1/fetch",
                &[],
                Some(&body),
                Some("application/json"),
                true,
            )
            .await
            .map_err(|error| CliError::Sdk {
                error,
                is_fetch: true,
            })?;
        return write_verbatim(&raw.body);
    }

    let res = client.fetch(&req).await.map_err(|error| CliError::Sdk {
        error,
        is_fetch: true,
    })?;
    write_text(&res.markdown)
}

async fn run_version_get(client: &Bathyal, id: i64, json_mode: bool) -> Result<(), CliError> {
    if json_mode {
        let path = format!("/v1/versions/{id}");
        let raw = client
            .raw_request(
                Method::GET,
                &path,
                &[],
                None,
                Some("application/json"),
                true,
            )
            .await
            .map_err(|error| CliError::Sdk {
                error,
                is_fetch: false,
            })?;
        return write_verbatim(&raw.body);
    }

    let md = client
        .get_version_markdown(id)
        .await
        .map_err(|error| CliError::Sdk {
            error,
            is_fetch: false,
        })?;
    write_text(&md)
}

async fn run_monitors(
    client: &Bathyal,
    command: MonitorsCommand,
    json_mode: bool,
) -> Result<(), CliError> {
    match command {
        MonitorsCommand::List => {
            if json_mode {
                let raw = client
                    .raw_request(
                        Method::GET,
                        "/v1/monitors",
                        &[],
                        None,
                        Some("application/json"),
                        true,
                    )
                    .await
                    .map_err(sdk_err)?;
                return write_verbatim(&raw.body);
            }
            let res = client.list_monitors().await.map_err(sdk_err)?;
            print_monitors(&res)
        }
        MonitorsCommand::Create(args) => {
            let mut req = CreateMonitorRequest::new(args.kind.into(), args.pattern);
            req.name = args.name;
            req.webhook_url = args.webhook_url;
            req.backfill_days = args.backfill_days;
            if !args.lang.is_empty() || !args.filter_kind.is_empty() || !args.network.is_empty() {
                let mut filters = MonitorFilters::new();
                if !args.lang.is_empty() {
                    filters.lang = Some(args.lang);
                }
                if !args.filter_kind.is_empty() {
                    filters.kind = Some(args.filter_kind.into_iter().map(Into::into).collect());
                }
                if !args.network.is_empty() {
                    filters.network = Some(args.network.into_iter().map(Into::into).collect());
                }
                req.filters = Some(filters);
            }
            if json_mode {
                let body = serde_json::to_value(&req)
                    .map_err(|err| CliError::Usage(format!("Invalid create request: {err}")))?;
                let raw = client
                    .raw_request(
                        Method::POST,
                        "/v1/monitors",
                        &[],
                        Some(&body),
                        Some("application/json"),
                        false,
                    )
                    .await
                    .map_err(sdk_err)?;
                return write_verbatim(&raw.body);
            }
            let res = client.create_monitor(&req).await.map_err(sdk_err)?;
            print_created_monitor(&res)
        }
        MonitorsCommand::Update(args) => {
            if args.status.is_none() && args.webhook_url.is_none() {
                return Err(CliError::Usage(
                    "Specify at least one of --status or --webhook-url".into(),
                ));
            }
            let mut req = UpdateMonitorRequest::new();
            req.status = args.status.map(Into::into);
            req.webhook_url = args.webhook_url;
            run_update_monitor(client, &args.id, &req, json_mode).await
        }
        MonitorsCommand::Pause { id } => {
            let mut req = UpdateMonitorRequest::new();
            req.status = Some(MutableMonitorStatus::Paused);
            run_update_monitor(client, &id, &req, json_mode).await
        }
        MonitorsCommand::Resume { id } => {
            let mut req = UpdateMonitorRequest::new();
            req.status = Some(MutableMonitorStatus::Active);
            run_update_monitor(client, &id, &req, json_mode).await
        }
        MonitorsCommand::Delete { id } => {
            client.delete_monitor(&id).await.map_err(sdk_err)?;
            if !json_mode {
                write_text(&format!("Deleted monitor {id}"))?;
            }
            Ok(())
        }
        MonitorsCommand::RotateSecret { id } => {
            if json_mode {
                let path = format!("/v1/monitors/{id}/rotate-secret");
                let raw = client
                    .raw_request(
                        Method::POST,
                        &path,
                        &[],
                        None,
                        Some("application/json"),
                        false,
                    )
                    .await
                    .map_err(sdk_err)?;
                return write_verbatim(&raw.body);
            }
            let res = client.rotate_monitor_secret(&id).await.map_err(sdk_err)?;
            print_rotated_secret(&res)
        }
        MonitorsCommand::Test { id } => {
            if json_mode {
                let path = format!("/v1/monitors/{id}/test");
                let raw = client
                    .raw_request(
                        Method::POST,
                        &path,
                        &[],
                        None,
                        Some("application/json"),
                        false,
                    )
                    .await
                    .map_err(sdk_err)?;
                return write_verbatim(&raw.body);
            }
            let res = client.test_monitor_webhook(&id).await.map_err(sdk_err)?;
            print_test_webhook(&res)
        }
        MonitorsCommand::Hits(args) => {
            let params = ListHitsParams {
                limit: args.limit,
                delivery_status: args.delivery_status.map(Into::into),
                cursor: args.cursor,
            };
            if json_mode {
                let path = match args.id {
                    Some(ref id) => format!("/v1/monitors/{id}/hits"),
                    None => "/v1/hits".to_string(),
                };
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
                let raw = client
                    .raw_request(
                        Method::GET,
                        &path,
                        &query,
                        None,
                        Some("application/json"),
                        true,
                    )
                    .await
                    .map_err(sdk_err)?;
                return write_verbatim(&raw.body);
            }
            let res = match args.id {
                Some(ref id) => client
                    .list_monitor_hits(id, &params)
                    .await
                    .map_err(sdk_err)?,
                None => client.list_hits(&params).await.map_err(sdk_err)?,
            };
            print_hits(&res)
        }
        MonitorsCommand::Redeliver { id, hit_id } => {
            if json_mode {
                let path = format!("/v1/monitors/{id}/hits/{hit_id}/redeliver");
                let raw = client
                    .raw_request(
                        Method::POST,
                        &path,
                        &[],
                        None,
                        Some("application/json"),
                        false,
                    )
                    .await
                    .map_err(sdk_err)?;
                return write_verbatim(&raw.body);
            }
            let hit = client.redeliver_hit(&id, &hit_id).await.map_err(sdk_err)?;
            print_hit(&hit)
        }
    }
}

async fn run_update_monitor(
    client: &Bathyal,
    id: &str,
    req: &UpdateMonitorRequest,
    json_mode: bool,
) -> Result<(), CliError> {
    if json_mode {
        let body = serde_json::to_value(req)
            .map_err(|err| CliError::Usage(format!("Invalid update request: {err}")))?;
        let path = format!("/v1/monitors/{id}");
        let raw = client
            .raw_request(
                Method::PATCH,
                &path,
                &[],
                Some(&body),
                Some("application/json"),
                false,
            )
            .await
            .map_err(sdk_err)?;
        return write_verbatim(&raw.body);
    }
    let res = client.update_monitor(id, req).await.map_err(sdk_err)?;
    print_updated_monitor(&res)
}

async fn run_api(client: &Bathyal, args: ApiArgs) -> Result<(), CliError> {
    let method_upper = args.method.trim().to_ascii_uppercase();
    let method = Method::from_bytes(method_upper.as_bytes())
        .map_err(|_| CliError::Usage(format!("Invalid HTTP method '{}'", args.method)))?;

    let json_body = match args.data {
        Some(ref raw) => {
            let text = if raw == "@-" {
                read_stdin_trimmed("JSON body")?
            } else if let Some(file_path) = raw.strip_prefix('@') {
                fs::read_to_string(file_path)
                    .map_err(|err| CliError::Usage(format!("Failed to read {file_path}: {err}")))?
            } else {
                raw.clone()
            };
            let parsed: serde_json::Value = serde_json::from_str(&text)
                .map_err(|err| CliError::Usage(format!("Invalid JSON body: {err}")))?;
            Some(parsed)
        }
        None => None,
    };

    let normalized_path = bathyal::client::normalize_api_path(&args.path);
    let is_fetch = method == Method::POST && normalized_path == "/v1/fetch";
    let raw = client
        .raw_request(method, &args.path, &[], json_body.as_ref(), None, false)
        .await
        .map_err(|error| CliError::Sdk { error, is_fetch })?;
    write_verbatim(&raw.body)
}

async fn run_auth(
    command: AuthCommand,
    cli_base_url: Option<&str>,
    json_mode: bool,
) -> Result<(), CliError> {
    let path = config_path().map_err(CliError::Io)?;

    match command {
        AuthCommand::Login { api_key_stdin } => {
            let key = if api_key_stdin || !io::stdin().is_terminal() {
                read_stdin_trimmed("API key")?
            } else {
                let line = rpassword::prompt_password("Bathyal API key: ")
                    .map_err(|err| CliError::Io(format!("Failed to read API key: {err}")))?;
                let trimmed = line.trim().to_string();
                if trimmed.is_empty() {
                    return Err(CliError::Usage("API key must not be empty".into()));
                }
                trimmed
            };

            let mut stored = load_config(&path).map_err(CliError::Io)?;
            stored.api_key = Some(key.clone());
            if let Some(url) = cli_base_url.map(str::trim).filter(|s| !s.is_empty()) {
                stored.base_url = Some(url.to_string());
            }
            save_config(&path, &stored).map_err(CliError::Io)?;

            let masked = mask_api_key(&key);
            if json_mode {
                let payload = json!({
                    "saved": true,
                    "api_key": masked,
                    "config_path": path.display().to_string(),
                });
                write_text(&payload.to_string())
            } else {
                write_text(&format!("Saved API key ({masked}) to {}", path.display()))
            }
        }
        AuthCommand::Status => {
            let stored = load_config(&path).map_err(CliError::Io)?;
            let Some((api_key, source)) = resolve_api_key(&stored) else {
                return Err(CliError::AuthMissing(
                    "Not authenticated. Run `bathyal auth login` or set BATHYAL_API_KEY.".into(),
                ));
            };
            let base_url = resolve_base_url(cli_base_url, &stored);
            let client = Bathyal::builder()
                .api_key(&api_key)
                .base_url(&base_url)
                .build()
                .map_err(sdk_err)?;

            let check_status = match client
                .raw_request(
                    Method::GET,
                    "/v1/hits",
                    &[("limit", "1".to_string())],
                    None,
                    Some("application/json"),
                    true,
                )
                .await
            {
                Ok(raw) => raw.status,
                Err(BathyalError::Forbidden { status, .. }) => status,
                Err(err) => return Err(sdk_err(err)),
            };

            let masked = mask_api_key(&api_key);
            if json_mode {
                let payload = json!({
                    "valid": true,
                    "api_key": masked,
                    "source": source.as_str(),
                    "base_url": base_url,
                    "status": check_status,
                });
                write_text(&payload.to_string())
            } else {
                write_text(&format!(
                    "Authenticated ({masked}) via {} against {base_url}",
                    source.as_str()
                ))
            }
        }
        AuthCommand::Logout => {
            let mut stored = load_config(&path).map_err(CliError::Io)?;
            stored.api_key = None;
            if stored.base_url.is_none() {
                if path.exists() {
                    fs::remove_file(&path).map_err(|err| {
                        CliError::Io(format!("Failed to remove {}: {err}", path.display()))
                    })?;
                }
            } else {
                save_config(&path, &stored).map_err(CliError::Io)?;
            }

            if json_mode {
                write_text(&json!({"logged_out": true}).to_string())
            } else {
                write_text("Logged out.")
            }
        }
    }
}

fn sdk_err(error: BathyalError) -> CliError {
    CliError::Sdk {
        error,
        is_fetch: false,
    }
}

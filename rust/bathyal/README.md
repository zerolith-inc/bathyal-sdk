# bathyal

Official Rust SDK for the [Bathyal](https://bathyal.ai) API.

## Installation

```sh
cargo add bathyal
```

## Quickstart

```rust,no_run
use bathyal::models::{
    ExcerptsConfig, ExtractRequest, ExtractType, FetchRequest, SearchMode, SearchRequest,
};
use bathyal::Bathyal;

#[tokio::main]
async fn main() -> Result<(), bathyal::BathyalError> {
    // Reads BATHYAL_API_KEY from the environment by default
    let client = Bathyal::builder().build()?;

    // Search indexed onion pages and Telegram posts (keyword or semantic objective)
    let mut query = SearchRequest::from_query("example.com");
    query.limit = Some(20);
    let results = client.search(&query).await?;

    let mut semantic_req =
        SearchRequest::from_objective("Find recent ransomware victims in healthcare");
    semantic_req.mode = Some(SearchMode::Hybrid);
    semantic_req.excerpts = Some(ExcerptsConfig::new());
    let semantic = client.search(&semantic_req).await?;
    println!("Executed mode: {:?}", semantic.plan.mode);

    // Fetch a live v3 onion page or archived snapshot
    let page = client
        .fetch(&FetchRequest::new("http://example...onion/".into()))
        .await?;
    println!("{}", page.markdown);

    // Extract structured intelligence or read archived version Markdown
    if let Some(first) = results.results.first() {
        let mut extract_req = ExtractRequest::from_version_id(first.version_id);
        extract_req.types = Some(vec![ExtractType::Victims, ExtractType::Posts]);
        let extracted = client.extract(&extract_req).await?;
        println!("Extracted {} victims", extracted.victims.len());

        let detail = client.get_version(first.version_id).await?;
        let markdown = client.get_version_markdown(detail.version_id).await?;
        println!("{markdown}");
    }

    Ok(())
}
```

## Verifying Webhooks

```rust,no_run
use bathyal::{parse_webhook_hit, BathyalError};

fn handle_webhook(
    raw_body: &[u8],
    signature_header: &str,
    monitor_secret: &str,
) -> Result<(), BathyalError> {
    let hit = parse_webhook_hit(raw_body, signature_header, monitor_secret)?;
    println!("Monitor {} hit {}", hit.monitor_id, hit.url);
    Ok(())
}
```

See the [repository README](https://github.com/zerolith-inc/bathyal-sdk/blob/main/README.md) for code generation and development commands.

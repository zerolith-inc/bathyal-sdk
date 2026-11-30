# bathyal

Official Rust SDK for the [Bathyal](https://bathyal.ai) API.

## Installation

```sh
cargo add bathyal
```

## Quickstart

```rust,no_run
use bathyal::models::{FetchRequest, SearchRequest};
use bathyal::Bathyal;

#[tokio::main]
async fn main() -> Result<(), bathyal::BathyalError> {
    // Reads BATHYAL_API_KEY from the environment by default
    let client = Bathyal::builder().build()?;

    // Search indexed onion pages and Telegram posts
    let mut query = SearchRequest::new("example.com".into());
    query.limit = Some(20);
    let results = client.search(&query).await?;

    // Fetch a live v3 onion page or archived snapshot
    let page = client
        .fetch(&FetchRequest::new("http://example...onion/".into()))
        .await?;
    println!("{}", page.markdown);

    // Retrieve archived version JSON metadata or raw Markdown
    if let Some(first) = results.results.first() {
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

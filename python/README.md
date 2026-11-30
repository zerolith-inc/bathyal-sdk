# bathyal

Official Python SDK for the [Bathyal](https://bathyal.ai) API.

## Installation

```sh
pip install bathyal
```

## Quickstart

```python
from bathyal import AsyncBathyal, Bathyal, parse_webhook_hit

with Bathyal() as client:  # reads BATHYAL_API_KEY
    results = client.search("example.com", limit=20)
    semantic = client.search(
        objective="Find recent ransomware victims in healthcare",
        mode="hybrid",
        excerpts=True,
    )

    # Lazy pagination (max_items is required because each search page is billed)
    for item in client.search_iter("example.com", max_items=50):
        print(item.version_id, item.url)

    # Fetch a live v3 onion page or archived snapshot
    page = client.fetch("http://example...onion/")

    # Extract structured victims, listings, posts, identifiers, and IOCs
    extracted = client.extract(
        version_id=results.results[0].version_id,
        types=["victims", "posts"],
    )

    # Retrieve archived version JSON metadata or raw Markdown
    detail = client.get_version(results.results[0].version_id)
    markdown = client.get_version_markdown(detail.version_id)

# Verify and parse signed webhook deliveries
hit = parse_webhook_hit(raw_body, signature_header, monitor_secret)
```

Asynchronous usage is identical with `AsyncBathyal`:

```python
async with AsyncBathyal() as client:
    results = await client.search("example.com")
```

See the [repository README](../README.md) for code generation and development commands.

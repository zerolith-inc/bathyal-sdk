# @bathyal/sdk

Official TypeScript/JavaScript SDK for the [Bathyal](https://bathyal.ai) API.

## Installation

```sh
npm install @bathyal/sdk
```

## Quickstart

```ts
import { Bathyal, parseWebhookHit } from "@bathyal/sdk";

const client = new Bathyal({
  apiKey: process.env.BATHYAL_API_KEY, // default
});

// Search indexed onion pages and Telegram posts (keyword or semantic objective)
const results = await client.search({ query: "example.com", limit: 20 });
const semantic = await client.search({
  objective: "Find recent ransomware victims in healthcare",
  mode: "hybrid",
  excerpts: { max_chars_per_result: 1200 },
});

// Lazy pagination (maxItems is required because each search page is billed)
for await (const item of client.searchIter({ query: "example.com", maxItems: 50 })) {
  console.log(item.version_id, item.url);
}

// Fetch a live v3 onion page or archived snapshot
const page = await client.fetch({ url: "http://example...onion/" });

// Extract structured victims, listings, posts, identifiers, and IOCs
const extracted = await client.extract({
  version_id: results.results[0]!.version_id,
  types: ["victims", "posts"],
});

// Retrieve archived version JSON metadata or raw Markdown
const detail = await client.getVersion(results.results[0]!.version_id);
const markdown = await client.getVersionMarkdown(detail.version_id);

// Verify and parse signed webhook deliveries (Web Crypto, works in Node/Deno/Bun/Workers)
const hit = await parseWebhookHit(rawBody, signatureHeader, monitorSecret);
```

See the [repository README](../README.md) for code generation and development commands.

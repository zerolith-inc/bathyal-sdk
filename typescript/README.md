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

// Search indexed onion pages and Telegram posts
const results = await client.search({ query: "example.com", limit: 20 });

// Lazy pagination (maxItems is required because each search page is billed)
for await (const item of client.searchIter({ query: "example.com", maxItems: 50 })) {
  console.log(item.version_id, item.url);
}

// Fetch a live v3 onion page or archived snapshot
const page = await client.fetch({ url: "http://example...onion/" });

// Retrieve archived version JSON metadata or raw Markdown
const detail = await client.getVersion(results.results[0]!.version_id);
const markdown = await client.getVersionMarkdown(detail.version_id);

// Verify and parse signed webhook deliveries (Web Crypto, works in Node/Deno/Bun/Workers)
const hit = await parseWebhookHit(rawBody, signatureHeader, monitorSecret);
```

See the [repository README](../README.md) for code generation and development commands.

# Bathyal SDKs & CLI

Official client libraries and CLI for the [Bathyal](https://bathyal.ai) API (keyword and hybrid semantic search, live/archived fetch, structured extraction, version archive, and real-time monitors), generated from `openapi/bathyal.json`.

## Packages

| Package | Language / Runtime | Path |
| --- | --- | --- |
| [`@bathyal/sdk`](./typescript) | TypeScript / JavaScript (Node >= 20) | `typescript/` |
| [`bathyal`](./python) | Python (>= 3.10) | `python/` |
| [`bathyal`](./rust/bathyal) | Rust (rustls) | `rust/bathyal/` |
| [`bathyal-cli`](./rust/bathyal-cli) (`bathyal` binary) | Rust CLI | `rust/bathyal-cli/` |

## Code Generation

All language bindings are generated deterministically from [`openapi/bathyal.json`](./openapi/bathyal.json).

Using [`just`](https://github.com/casey/just):

```sh
just generate        # Regenerate TypeScript, Python, and Rust bindings
just check-generated # Regenerate and fail if git diff is non-empty
just test            # Run TypeScript, Python, and Rust test suites
```

Without `just`, invoke the POSIX shell entry point directly:

```sh
./scripts/generate.sh all
./scripts/generate.sh ts
./scripts/generate.sh py
./scripts/generate.sh rs
```

### Generation Tools

- **TypeScript**: `openapi-typescript` -> `typescript/src/generated/schema.d.ts`
- **Python**: `datamodel-code-generator` -> `python/src/bathyal/_generated/models.py`
- **Rust**: `openapitools/openapi-generator-cli` (pinned Docker image) -> `rust/bathyal/src/{apis,models}`

## Webhook Fixtures

Shared deterministic HMAC-SHA256 webhook signature test vectors live in [`fixtures/webhook.json`](./fixtures/webhook.json) and are verified across all SDK implementations.

## License

MIT — see [LICENSE](./LICENSE).

set positional-arguments

# Regenerate all language SDKs from openapi/bathyal.json
generate:
    ./scripts/generate.sh all

# Regenerate TypeScript schema types
generate-ts:
    ./scripts/generate.sh ts

# Regenerate Python Pydantic v2 models
generate-py:
    ./scripts/generate.sh py

# Regenerate Rust OpenAPI bindings
generate-rs:
    ./scripts/generate.sh rs

# Regenerate all SDKs and fail if generated files differ from git HEAD
check-generated: generate
    git diff --exit-code
    test -z "$(git ls-files --others --exclude-standard typescript/src/generated python/src/bathyal/_generated rust/bathyal/src/apis rust/bathyal/src/models)"

# Run all language test suites
test: test-ts test-py test-rs

test-ts:
    pnpm --dir typescript test

test-py:
    uv run --directory python pytest

test-rs:
    cargo test --manifest-path rust/Cargo.toml --workspace

# Run linters and type checks across all languages
lint:
    pnpm --dir typescript lint
    pnpm --dir typescript typecheck
    uv run --directory python ruff check
    uv run --directory python ruff format --check
    cargo fmt --manifest-path rust/Cargo.toml --all -- --check
    cargo clippy --manifest-path rust/Cargo.toml --workspace --all-targets -- -D warnings

#!/usr/bin/env sh
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
SPEC="$ROOT/openapi/bathyal.json"
OPENAPI_GENERATOR_VERSION="${OPENAPI_GENERATOR_VERSION:-v7.12.0}"

require_spec() {
  if [ ! -s "$SPEC" ]; then
    echo "error: missing or empty OpenAPI spec at $SPEC" >&2
    exit 1
  fi
}

generate_ts() {
  require_spec
  mkdir -p "$ROOT/typescript/src/generated"
  pnpm --dir "$ROOT/typescript" exec openapi-typescript \
    "$SPEC" \
    -o "$ROOT/typescript/src/generated/schema.d.ts"
}

generate_py() {
  require_spec
  mkdir -p "$ROOT/python/src/bathyal/_generated"
  uv run --project "$ROOT/python" datamodel-code-generator \
    --input "$SPEC" \
    --input-file-type openapi \
    --output "$ROOT/python/src/bathyal/_generated/models.py" \
    --output-model-type pydantic_v2.BaseModel \
    --target-python-version 3.10 \
    --use-standard-collections \
    --use-union-operator \
    --field-constraints \
    --disable-timestamp
}

generate_rs() {
  require_spec
  rm -rf "$ROOT/rust/bathyal/src/apis" "$ROOT/rust/bathyal/src/models"
  docker run --rm \
    --user "$(id -u):$(id -g)" \
    -v "$ROOT:/local" \
    "openapitools/openapi-generator-cli:${OPENAPI_GENERATOR_VERSION}" generate \
    -i /local/openapi/bathyal.json \
    -g rust \
    -o /local/rust/bathyal \
    --skip-validate-spec \
    --additional-properties=library=reqwest,supportMiddleware=true,packageName=bathyal,useSingleRequestParameter=true,avoidBoxedModels=true
  rm -rf "$ROOT/rust/bathyal/.openapi-generator"
  if command -v cargo >/dev/null 2>&1; then
    cargo fmt --manifest-path "$ROOT/rust/Cargo.toml" --all
  fi
}

usage() {
  echo "Usage: $0 [all|ts|py|rs]" >&2
  exit 2
}

target="${1:-all}"
case "$target" in
  all)
    generate_ts
    generate_py
    generate_rs
    ;;
  ts)
    generate_ts
    ;;
  py)
    generate_py
    ;;
  rs)
    generate_rs
    ;;
  *)
    usage
    ;;
esac

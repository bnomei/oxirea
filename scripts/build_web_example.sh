#!/usr/bin/env bash
# Build a static site in target/web/<example>. Serve it over HTTP, not file://.
set -euo pipefail

example="${1:?name an example, such as pond}"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
target=wasm32-unknown-unknown
site="target/web/$example"
cargo build --locked --release --example "$example" --target "$target"
wasm-bindgen --target web --no-typescript --out-dir "$site" --out-name game \
    "target/$target/release/examples/$example.wasm"
cp scripts/web.html "$site/index.html"
cp docs/LICENSE-UNICODE "$site/"

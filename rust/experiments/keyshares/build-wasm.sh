#!/bin/sh
set -eu
cd "$(dirname "$0")"
version=0.2.130
if [ "$(wasm-bindgen --version 2>/dev/null || true)" != "wasm-bindgen $version" ]; then
    cargo install --locked wasm-bindgen-cli --version "$version"
fi
rustup target add wasm32-unknown-unknown
variants="base p256 p256-crate ristretto p256+tables ristretto+tables"
for variant in $variants; do
    features="wasm-${variant%+tables}"
    case "$variant" in *+tables) features="$features,tables" ;; esac
    cargo build --target wasm32-unknown-unknown --release --locked --features "$features"
    wasm-bindgen --target nodejs --out-dir "pkg-$variant" target/wasm32-unknown-unknown/release/keyshares.wasm
done
for variant in $variants; do
    wasm="pkg-$variant/keyshares_bg.wasm"
    printf '%-17s %8d bytes  %8d gzip\n' "$variant" "$(wc -c < "$wasm")" "$(gzip -9 -c "$wasm" | wc -c)"
done

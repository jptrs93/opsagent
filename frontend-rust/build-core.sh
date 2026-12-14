#!/bin/sh
set -eu
cd "$(dirname "$0")/../rust"
version=0.2.130
if [ "$(wasm-bindgen --version 2>/dev/null || true)" != "wasm-bindgen $version" ]; then
    cargo install --locked wasm-bindgen-cli --version "$version"
fi
rustup target add wasm32-unknown-unknown
core=../frontend-rust/core
cargo build --target wasm32-unknown-unknown --release --locked --manifest-path "$core/Cargo.toml"
wasm-bindgen --target web --out-dir ../frontend-rust/src/wasm "$core/target/wasm32-unknown-unknown/release/opendeploy_browser.wasm"

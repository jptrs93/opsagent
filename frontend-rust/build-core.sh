#!/bin/sh
set -eu
cd "$(dirname "$0")/../rust"
version=0.2.130
if [ "$(wasm-bindgen --version 2>/dev/null || true)" != "wasm-bindgen $version" ]; then
    cargo install --locked wasm-bindgen-cli --version "$version"
fi
rustup target add wasm32-unknown-unknown
# ring builds its certificate key parser for WASM. Apple's Clang omits
# that target. Use Homebrew LLVM on macOS unless a compiler was supplied.
if [ "$(uname -s)" = Darwin ] && [ -z "${CC_wasm32_unknown_unknown:-}" ] && command -v brew >/dev/null; then
    llvm="$(brew --prefix llvm)/bin"
    export CC_wasm32_unknown_unknown="$llvm/clang"
    export AR_wasm32_unknown_unknown="$llvm/llvm-ar"
fi
core=../frontend-rust/core
cargo build --target wasm32-unknown-unknown --release --locked --manifest-path "$core/Cargo.toml"
# A build for a release leaves out the names of the functions, which are two
# fifths of the file. A stack trace then gives function numbers.
names=
if [ "${1:-}" = release ]; then
    names="--remove-name-section --remove-producers-section"
fi
# shellcheck disable=SC2086
wasm-bindgen --target web $names --out-dir ../frontend-rust/src/wasm "$core/target/wasm32-unknown-unknown/release/opendeploy_browser.wasm"

#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
fixture=target/fixture.json
cargo run --quiet --release --example fixture > "$fixture"
for variant in p256 p256-crate p256+tables ristretto ristretto+tables; do
    node bench/bench.mjs "$variant" "$fixture"
done

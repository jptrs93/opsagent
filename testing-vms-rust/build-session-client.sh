#!/usr/bin/env bash
# Native probes shared by the extended service-account image and its runner.
set -euo pipefail
cd "$(dirname "$0")"
dest=${OPD_STAGE:-"$PWD/.tmp/stage"}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd)
arch=$(go env GOARCH)
(cd ../rust/reconciler && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" go build -trimpath -ldflags='-s -w' \
  -o "$dest/session" ../../testing-vms-rust/testdata/session.go)
docker run --rm --platform "linux/$arch" -w /tests \
  -v "$(cd ../rust && pwd):/rust:ro" -v "$PWD/Cargo.toml:/tests/Cargo.toml:ro" \
  -v "$PWD/Cargo.lock:/tests/Cargo.lock:ro" -v "$PWD/examples:/tests/examples:ro" \
  -v "$dest:/out" -v opd-rust-vm-cargo:/cargo -v opd-rust-vm-target:/build \
  -v opd-rust-vm-rustup:/usr/local/rustup -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/build \
  -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-false}" \
  "${OPD_RUST_IMAGE:-rust:1.98.1-bookworm}" sh -euc '
    cargo +"$(sed -n "s/^channel = \"\(.*\)\"/\1/p" /rust/rust-toolchain.toml)" build --locked --example sessionclient
    install -m 755 /build/debug/examples/sessionclient /out/sessionclient
    cd /rust
    cargo build --locked -p worker_store --example worker-state
    install -m 755 /build/debug/examples/worker-state /out/worker-state
  '

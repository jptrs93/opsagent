#!/usr/bin/env bash
# Produce one local install bundle and a release directory for Linux guests.
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
profile=${OPD_BUILD_PROFILE:-release}
case $profile in
  dev|release) ;;
  *) echo "Expected OPD_BUILD_PROFILE=dev or release" >&2; exit 1 ;;
esac
version=${OPD_SELF_VERSION:-0.1.0}
arch=$(go env GOARCH)
versions="$version ${OPD_RELEASES:-}"
for v in $versions; do
  [[ $v =~ ^[a-zA-Z0-9][a-zA-Z0-9._+-]*$ ]] || { echo "Invalid version" >&2; exit 1; }
done
dest=${OPD_STAGE:-"$root/rust/target/opendeploy-$version-linux-$arch"}
mkdir -p "$dest/releases"
dest=$(cd "$dest" && pwd)
export PATH="$HOME/.cargo/bin:$PATH"
if [[ ${OPD_BUILD_WEB:-true} == true ]]; then
  (cd "$root/frontend-rust" && pnpm install --frozen-lockfile && pnpm run build)
fi
printf '%s\n' "$version" > "$dest/version"
for v in $versions; do
  (cd "$root/backend" && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" \
    go build -trimpath -ldflags="-s -w -X github.com/jptrs93/opsagent/backend/util/version.Version=$v" \
    -o "$dest/releases/opendeploy-reconciler-$v-linux-$arch" ./cmd/reconciler)
done
install -m 0755 "$dest/releases/opendeploy-reconciler-$version-linux-$arch" "$dest/opendeploy-reconciler"

# Reuse the registry and incremental compiler cache across mock releases.
# No source, manifests, credentials or user configuration are written by Docker.
mounts=(-v "$root/rust:/src:ro" -v "$dest:/out" -v opd-rust-vm-cargo:/cargo -v opd-rust-vm-target:/build -v opd-rust-vm-rustup:/usr/local/rustup)
if [[ -d "$HOME/.cargo/registry/cache" ]]; then
  mounts+=(-v "$HOME/.cargo/registry/cache:/seed/cache:ro" -v "$HOME/.cargo/registry/index:/seed/index:ro")
fi
docker run --rm --platform "linux/$arch" "${mounts[@]}" -w /src \
  -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/build -e CARGO_PROFILE_DEV_DEBUG=0 \
  -e CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-false}" -e ARCH="$arch" \
  -e PROFILE="$profile" -e VERSIONS="$versions" \
  "${OPD_RUST_IMAGE:-rust:1.98.1-bookworm}" sh -euc '
    if [ -d /seed/cache ]; then
      mkdir -p /cargo/registry
      cp -ru /seed/cache /seed/index /cargo/registry/
    fi
    bin=/build/release
    if [ "$PROFILE" = dev ]; then bin=/build/debug; fi
    for v in $VERSIONS; do
      export OPENDEPLOY_VERSION="$v"
      cargo build --profile "$PROFILE" --locked -p node
      for name in opendeploy-node opendeploy-reconciler; do
        file="/out/releases/$name-$v-linux-$ARCH"
        if [ "$name" = opendeploy-node ]; then install -m 755 $bin/opendeploy-node "$file"; fi
        sha256sum "$file" | cut -d " " -f 1 > "$file.sha256"
      done
    done
  '
# Install exactly the bytes advertised to remote workers, including the
# same Cargo feature selection as the versioned download.
install -m 0755 "$dest/releases/opendeploy-node-$version-linux-$arch" "$dest/opendeploy-node"
files=(version opendeploy-node opendeploy-reconciler)
for v in $versions; do
  for name in opendeploy-node opendeploy-reconciler; do
    file="releases/$name-$v-linux-$arch"
    files+=("$file" "$file.sha256")
  done
done
while IFS= read -r -d '' file; do
  files+=("web/${file#./}")
  mkdir -p "$dest/web/$(dirname "$file")"
  cp "$root/frontend-rust/dist/$file" "$dest/web/$file"
done < <(cd "$root/frontend-rust/dist" && find . -type f -print0)
if [[ -n ${OPD_RUNTIME_DIR:-} ]]; then
  mkdir -p "$dest/runtime"
  cp "$OPD_RUNTIME_DIR"/containerd-*-linux-"$arch".tar.gz "$OPD_RUNTIME_DIR/runc.$arch" "$dest/runtime/"
  files+=(runtime)
fi
COPYFILE_DISABLE=1 tar --no-xattrs -C "$dest" -czf "$dest.tar.gz" "${files[@]}"
echo "Linux bundle $dest.tar.gz"

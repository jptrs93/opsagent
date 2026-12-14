#!/usr/bin/env bash
# Installs the Rust worker and its matching Go child as one release.
set -euo pipefail
umask 077
fail() { printf '%s\n' "$*" >&2; exit 1; }
[[ $(id -u) == 0 ]] || fail "Run the installer as root"
base=/usr/local/lib/opendeploy
config=/etc/opendeploy
release_url=${OPENDEPLOY_RELEASE_URL:-}
web_ca=${OPENDEPLOY_WEB_CA:-}
invite=${OPENDEPLOY_NODE_INVITE:-}
data=${OPENDEPLOY_DATA_DIR:-/var/lib/opendeploy}
cluster=${OPENDEPLOY_PRIMARY_CLUSTER_ADDR:-}
address=${OPENDEPLOY_UNDERLAY_ADDRESS:-}
version=${OPENDEPLOY_VERSION:-0.1.0}
worker_hash=
child_hash=
source_dir=
upgrade=false
mode=
if [[ ${0##*/} == upgrade-worker ]]; then
    upgrade=true
    release_url=$(cat "$config/releases")
    [[ ! -f $config/web-ca.pem ]] || web_ca="$config/web-ca.pem"
fi
while (( $# )); do
    case "$1" in
        --version) version=$2; shift 2 ;;
        --sha256) worker_hash=$2; shift 2 ;;
        --reconciler-sha256) child_hash=$2; shift 2 ;;
        --invite) invite=$2; shift 2 ;;
        --release-url) release_url=$2; shift 2 ;;
        --web-ca) web_ca=$2; shift 2 ;;
        --cluster-addr) cluster=$2; shift 2 ;;
        --data-dir) data=$2; shift 2 ;;
        --underlay-address) address=$2; shift 2 ;;
        --binaries) source_dir=$2; shift 2 ;;
        --primary-local) mode=--primary-local; shift ;;
        *) fail "Unknown option $1" ;;
    esac
done
[[ $version =~ ^[a-zA-Z0-9][a-zA-Z0-9._+-]*$ ]] || fail "Invalid version"
case $(uname -m) in
    x86_64) arch=amd64 ;;
    aarch64|arm64) arch=arm64 ;;
    *) fail "Unsupported architecture" ;;
esac
if ! $upgrade; then
    [[ -n $cluster ]] || fail "Provide --cluster-addr HOST:PORT"
    if [[ -z $mode && -z $invite && ! -f $data/member/cert.pem ]]; then
        fail "Provide --invite with the node invite link"
    fi
fi
origin=${invite%%/node-invite/*}
if [[ -z $release_url ]]; then
    if [[ -n $mode ]]; then
        release_url=$base/releases
    elif [[ -n $origin ]]; then
        release_url=$origin/releases
    elif [[ -f $config/releases ]]; then
        release_url=$(cat "$config/releases")
    else
        fail "Provide --release-url for future upgrades"
    fi
fi
install -d -m 0755 "$base/release" "$config"
if [[ -n $web_ca && $web_ca != "$config/web-ca.pem" ]]; then
    install -m 0644 "$web_ca" "$config/web-ca.pem"
    web_ca="$config/web-ca.pem"
fi
download() {
    if [[ $1 == "$base/releases/"* ]]; then
        cp "$1" "$2"
        return
    fi
    local opts=(--fail --silent --show-error --retry 3 --proto '=https,http')
    if [[ -n $web_ca ]]; then opts+=(--cacert "$web_ca"); fi
    curl "${opts[@]}" --output "$2" "$1"
}
stage=$(mktemp -d "$base/release/.stage.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
for name in opendeploy-worker opendeploy-reconciler; do
    hash=$worker_hash
    if [[ $name == opendeploy-reconciler ]]; then hash=$child_hash; fi
    if [[ -n $source_dir ]]; then
        install -m 0755 "$source_dir/$name" "$stage/$name"
    else
        file="$name-$version-linux-$arch"
        download "${release_url%/}/$file" "$stage/$name"
        if [[ -z $hash ]]; then
            download "${release_url%/}/$file.sha256" "$stage/$name.sha256"
            hash=$(awk 'NR==1{print $1}' "$stage/$name.sha256")
        fi
        chmod 0755 "$stage/$name"
        [[ -n $hash ]] || fail "Missing checksum for $name"
    fi
    if [[ -n $hash ]]; then
        [[ $hash =~ ^[A-Fa-f0-9]{64}$ ]] || fail "Invalid checksum for $name"
        printf '%s  %s\n' "$hash" "$stage/$name" | sha256sum --check --status || fail "Checksum mismatch for $name"
    fi
done
for name in opendeploy-worker opendeploy-reconciler; do
    [[ $("$stage/$name" --version) == "$name $version" ]] || fail "Version mismatch for $name"
done
if ! $upgrade; then
    if [[ -n $source_dir && -d $source_dir/runtime ]]; then
        export OPENDEPLOY_RUNTIME_DIR="$source_dir/runtime"
    fi
    "$stage/opendeploy-reconciler" provision
    if [[ -n $source_dir ]]; then
        install -m 0755 "$source_dir/install-worker.sh" "$base/upgrade-worker"
    elif [[ -f ${BASH_SOURCE[0]:-} ]]; then
        install -m 0755 "${BASH_SOURCE[0]}" "$base/upgrade-worker"
    else
        download "$origin/install-worker.sh" "$stage/upgrade-worker"
        install -m 0755 "$stage/upgrade-worker" "$base/upgrade-worker"
    fi
fi
# A single rename selects both binaries. The running executable resolves
# its own path and always starts its sibling from the same directory.
pair=$(cat "$stage/opendeploy-worker" "$stage/opendeploy-reconciler" | sha256sum | cut -c1-24)
target="$base/release/$version-$pair"
chmod 0755 "$stage"
if [[ -d $target ]]; then
    for name in opendeploy-worker opendeploy-reconciler; do
        cmp -s "$stage/$name" "$target/$name" || fail "Damaged existing release $version"
    done
else
    mv "$stage" "$target"
fi
ln -s "$target" "$base/.current.$$"
mv -Tf "$base/.current.$$" "$base/current"
for name in opendeploy-worker opendeploy-reconciler; do
    ln -sfn "current/$name" "$base/$name"
done
if $upgrade; then
    systemctl --no-block restart opendeploy-worker.service
    exit 0
fi
install -d -m 0700 "$data"
printf '%s\n' "$release_url" >"$config/releases"
env_line() {
    local name=$1 value=$2
    if [[ $value =~ [[:space:]] || $value == *\"* || $value == *\\* || $value == *\'* ]]; then
        fail "Invalid $name"
    fi
    if [[ -n $value ]]; then printf '%s=%s\n' "$name" "$value"; fi
}
{
    env_line OPENDEPLOY_PRIMARY_CLUSTER_ADDR "$cluster"
    env_line OPENDEPLOY_DATA_DIR "$data"
    env_line OPENDEPLOY_UNDERLAY_ADDRESS "$address"
    env_line OPENDEPLOY_NODE_INVITE "$invite"
    env_line OPENDEPLOY_WEB_CA "$web_ca"
} >"$config/worker.env.new"
mv "$config/worker.env.new" "$config/worker.env"
after="network-online.target opendeploy-containerd.service"
if [[ -n $mode ]]; then after="$after opendeploy-primary.service"; fi
cat > /etc/systemd/system/opendeploy-worker.service <<UNIT
[Unit]
Description=OpenDeploy worker
Wants=network-online.target opendeploy-containerd.service
After=$after

[Service]
EnvironmentFile=$config/worker.env
ExecStart=$base/opendeploy-worker $mode
Restart=always
RestartSec=3
KillMode=control-group
LimitNOFILE=1048576
Delegate=yes

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable opendeploy-worker.service
systemctl restart opendeploy-worker.service

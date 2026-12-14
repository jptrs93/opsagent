#!/usr/bin/env bash
# Install from a staged Linux bundle. Run --init-only outside the journal
# so the initial root key goes to the operator's terminal.
set -euo pipefail
umask 077
[[ $(id -u) == 0 ]] || { echo "Run the installer as root" >&2; exit 1; }
base=/usr/local/lib/opendeploy
bundle=$(cd "$(dirname "$0")" && pwd)
data=/var/lib/opendeploy
web=
releases=
cluster=0.0.0.0:9443
address=127.0.0.1
origin=
web_ca=
local_worker=true
args=()
proof=()
while (( $# )); do
    case "$1" in
        --binaries) bundle=$2; shift 2 ;;
        --web) web=$2; shift 2 ;;
        --data) data=$2; shift 2 ;;
        --releases) releases=$2; shift 2 ;;
        --cluster) cluster=$2; shift 2 ;;
        --underlay-address) address=$2; shift 2 ;;
        --web-ca) web_ca=$2; args+=("$1" "$2"); shift 2 ;;
        --origin) origin=$2; args+=("$1" "$2"); shift 2 ;;
        --root-key-file) proof+=("$1" "$2"); shift 2 ;;
        --http|--https|--cert|--key|--backup-directory) args+=("$1" "$2"); shift 2 ;;
        --no-local-worker) local_worker=false; shift ;;
        *) echo "Unknown option $1" >&2; exit 1 ;;
    esac
done
web=${web:-$bundle/web}
releases=${releases:-$bundle/releases}
[[ -f $web/index.html ]] || { echo "Missing built frontend in $web" >&2; exit 1; }
install -d -m 0755 "$base" "$base/web" "$base/releases"
install -d -m 0700 "$data"
install -m 0755 "$bundle/opendeploy-primary" "$base/opendeploy-primary.new"
mv "$base/opendeploy-primary.new" "$base/opendeploy-primary"
if [[ -f $bundle/restore ]]; then install -m 0755 "$bundle/restore" "$base/restore"; fi
if [[ $web != "$base/web" ]]; then cp -a "$web/." "$base/web/"; fi
if [[ -d $releases && $releases != "$base/releases" ]]; then cp -a "$releases/." "$base/releases/"; fi
args+=(--data "$data" --web "$base/web" --releases "$base/releases" --cluster "$cluster" --underlay-address "$address")
for arg in "${args[@]}"; do
    [[ $arg =~ ^[a-zA-Z0-9.:/_+=@,-]+$ ]] || { echo "Invalid systemd argument" >&2; exit 1; }
done
if systemctl is-active --quiet opendeploy-primary.service; then
    systemctl stop opendeploy-primary.service
fi
"$base/opendeploy-primary" "${args[@]}" "${proof[@]}" --init-only
cat > /etc/systemd/system/opendeploy-primary.service <<UNIT
[Unit]
Description=OpenDeploy primary
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=$base/opendeploy-primary ${args[*]}
Restart=always
RestartSec=2
LimitNOFILE=1048576

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable --now opendeploy-primary.service
if $local_worker; then
    if [[ $cluster == 0.0.0.0:* || $cluster == :* ]]; then cluster=127.0.0.1:${cluster##*:}; fi
    args=(--primary-local --data-dir "$data" --binaries "$bundle" --cluster-addr "$cluster" --underlay-address "$address")
    if [[ -f $bundle/version ]]; then args+=(--version "$(cat "$bundle/version")"); fi
    if [[ -n $origin ]]; then args+=(--release-url "${origin%/}/releases"); fi
    if [[ -n $web_ca ]]; then args+=(--web-ca "$web_ca"); fi
    bash "$bundle/install-worker.sh" "${args[@]}"
fi

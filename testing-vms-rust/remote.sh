#!/usr/bin/env bash
# One native Rust primary and a throwaway Linux worker. Both services use
# loopback listeners. SSH forwards bytes only, including the real mTLS stream.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
arch=$(go env GOARCH)
case $arch in
  arm64) image_arch=aarch64 ;;
  amd64) image_arch=x86_64 ;;
  *) exit 2 ;;
esac
stage=${OPD_STAGE:-"$PWD/.tmp/stage"}
version=${OPD_SELF_VERSION:-0.1.0}
if [[ ${OPD_PREBUILT:-false} != true ]]; then
  OPD_SELF_VERSION=$version ./build-linux.sh
fi
runtime=${OPD_RUNTIME_DIR:-"$stage/runtime"}
image=${OPD_LIMA_IMAGE:-"$PWD/.mock-artifacts/lima/ubuntu-24.04-server-cloudimg-$arch.img"}
if [[ ! -f $image ]]; then
  image="https://cloud-images.ubuntu.com/releases/24.04/release/ubuntu-24.04-server-cloudimg-$arch.img"
fi
mkdir -p .tmp
work=$(mktemp -d "$PWD/.tmp/remote.XXXXXXXX")
guest="opd-pair-$(openssl rand -hex 6)"
created=false
cleanup(){
  if [[ -n ${primary:-} ]]; then kill "$primary" 2>/dev/null || true; fi
  if [[ -n ${tunnel:-} ]]; then kill "$tunnel" 2>/dev/null || true; fi
  if $created; then
    limactl stop "$guest" || true
    limactl delete "$guest"
  fi
  rm -rf "$work"
}
trap cleanup EXIT
cp -R "$stage/releases" "$work/releases"
(cd ../testexamples/loadgen && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" go build -trimpath -ldflags='-s -w' -o "$work/loadgen" .)
(cd ../backend && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" go build -trimpath -ldflags='-s -w' -o "$work/session" ../testing-vms-rust/testdata/session.go)
cat >"$work/remote.yaml" <<EOF
arch: $image_arch
images:
- location: "$image"
  arch: $image_arch
cpus: 2
memory: 1536MiB
disk: 8GiB
mounts: []
containerd:
  user: false
  system: false
portForwards:
- guestPortRange: [1, 65535]
  ignore: true
EOF
limactl create --tty=false --name="$guest" "$work/remote.yaml"
created=true
limactl start --tty=false --timeout=5m "$guest"
inside(){ limactl shell --tty=false "$guest" sudo "$@"; }
limactl copy fixture-registry.py "$work/loadgen" "$work/session" "$guest:/tmp/"
inside systemd-run --unit=remote-registry /usr/bin/python3 /tmp/fixture-registry.py
if [[ -d $runtime ]]; then
  inside install -d -o "$(limactl shell --tty=false "$guest" id -u)" /tmp/runtime
  limactl copy "$runtime"/containerd-*-linux-"$arch".tar.gz "$runtime/runc.$arch" "$guest:/tmp/runtime/"
fi
(cd ../rust && cargo build --locked -p primary)
toolchain=$(cd ../rust && rustup show active-toolchain | cut -d ' ' -f 1)
CARGO_TARGET_DIR=../rust/target cargo "+$toolchain" build --locked --example remote
../rust/target/debug/opendeploy-primary --data "$work/data" --http 127.0.0.1:0 --cluster 127.0.0.1:0 \
  --web "$stage/web" --releases "$work/releases" >"$work/primary" &
primary=$!
for ((i=0;i<100;i++)); do
  if grep -q '^Listening on http' "$work/primary"; then break; fi
  sleep 0.1
done
web=$(sed -n 's|^Listening on http://||p' "$work/primary")
cluster=$(sed -n 's/^Cluster listening on //p' "$work/primary")
[[ $web && $cluster ]]
ssh -N -o ExitOnForwardFailure=yes -o ControlMaster=no -o ControlPath=none \
  -F "${LIMA_HOME:-$HOME/.lima}/$guest/ssh.config" -R "127.0.0.1:18008:$web" -R "127.0.0.1:19443:$cluster" "lima-$guest" &
tunnel=$!
export OPD_REMOTE_WEB=$web OPD_REMOTE_SECRET
OPD_REMOTE_SECRET=$(openssl rand -hex 20)
export OPD_REMOTE_INVITE
OPD_REMOTE_INVITE=$(openssl rand -hex 16)
remote(){ ../rust/target/debug/examples/remote "$@"; }
sed -n 's/^Root key: //p' "$work/primary" | remote invite >"$work/invite"
inside curl -fsS --retry 6 --retry-connrefused http://127.0.0.1:18008/install-worker.sh -o /tmp/install-worker.sh
inside bash -ec '
  read -r invite
  if [[ -d /tmp/runtime ]]; then export OPENDEPLOY_RUNTIME_DIR=/tmp/runtime; fi
  bash /tmp/install-worker.sh --invite "$invite" --version "$1" --cluster-addr 127.0.0.1:19443 \
      --underlay-address "$(hostname -I | cut -d" " -f1)"
' -- "$version" <"$work/invite"
if ! remote approve; then
  inside journalctl -u opendeploy-worker --no-pager -n 30
  exit 1
fi
for name in opendeploy-worker opendeploy-reconciler; do
  actual=$(inside sha256sum "/usr/local/lib/opendeploy/$name" | cut -d' ' -f1)
  [[ $actual == "$(cut -d' ' -f1 "$work/releases/$name-$version-linux-$arch.sha256")" ]]
done
inside bash -ec '
  worker=opendeploy-worker.service
  current(){ systemctl show "$worker" -p MainPID --value; }
  service(){
    local pid
    for n in {1..60}; do
      pid=$(current)
      if [[ $pid != 0 && $pid != "$1" ]] && pgrep -P "$pid" -f opendeploy-reconciler >/dev/null &&
        journalctl --no-pager -u "$worker" "_PID=$pid" | grep -q "Following node 2 at block "; then
        return 0
      fi
      sleep 1
    done
    journalctl --no-pager -u "$worker" -n 20
    return 1
  }
  service 0
  [[ $(curl -fsS --retry 5 --retry-connrefused http://127.0.0.1:18080/ | wc -c) == 65536 ]]
  echo "Downloaded worker and reconciler running, loadgen returned 65536 bytes"
  before=$(current)
  workload=$(pgrep -x loadgen)
  sed -i "/^OPENDEPLOY_NODE_INVITE=/d" /etc/opendeploy/worker.env
  systemctl restart "$worker"
  service "$before"
  [[ $(pgrep -x loadgen) == "$workload" ]]
'
remote verify
echo "Remote worker service reconnected with the same identity and workload"

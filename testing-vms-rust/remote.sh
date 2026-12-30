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
  OPD_SELF_VERSION=$version OPD_RELEASES=0.1.1 ./build-linux.sh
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
# Only the public CA certificate enters the guest. The cluster has a
# separate authority, identified by the verified control policy.
cat >"$work/certs.cnf" <<EOF
[req]
distinguished_name=dn
[dn]
[ca]
basicConstraints=critical,CA:TRUE
keyUsage=critical,keyCertSign
[server]
basicConstraints=critical,CA:FALSE
subjectAltName=IP:127.0.0.1
extendedKeyUsage=serverAuth
EOF
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=RemoteTest -config "$work/certs.cnf" \
  -extensions ca -keyout "$work/ca.key" -out "$work/web-ca.pem" 2>"$work/openssl.log"
openssl req -newkey rsa:2048 -nodes -subj /CN=127.0.0.1 -keyout "$work/web.key" \
  -out "$work/request.pem" 2>>"$work/openssl.log"
openssl x509 -req -in "$work/request.pem" -CA "$work/web-ca.pem" -CAkey "$work/ca.key" \
  -set_serial 1 -days 1 -extfile "$work/certs.cnf" -extensions server -out "$work/web.pem"
(cd ../testexamples/loadgen && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" go build -trimpath -ldflags='-s -w' -o "$work/loadgen" .)
(cd ../rust/reconciler && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" go build -trimpath -ldflags='-s -w' -o "$work/session" ../../testing-vms-rust/testdata/session.go)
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
limactl copy fixture-registry.py "$work/loadgen" "$work/session" "$work/web-ca.pem" "$guest:/tmp/"
inside systemd-run --unit=remote-registry /usr/bin/python3 /tmp/fixture-registry.py
if [[ -d $runtime ]]; then
  inside install -d -o "$(limactl shell --tty=false "$guest" id -u)" /tmp/runtime
  limactl copy "$runtime"/containerd-*-linux-"$arch".tar.gz "$runtime/runc.$arch" "$guest:/tmp/runtime/"
fi
(cd ../rust && cargo build --locked -p node)
toolchain=$(cd ../rust && rustup show active-toolchain | cut -d ' ' -f 1)
CARGO_TARGET_DIR=../rust/target cargo "+$toolchain" build --locked --example remote
free_port(){ python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }
# The phrase goes to a file of its own with mode 0600, and the rest of the
# output to the log of the primary.
install -m 0600 /dev/null "$work/root-phrase"
../rust/target/debug/opendeploy-node init --no-local-worker --write-trust trusted-leader --data "$work/data" --cluster "127.0.0.1:$(free_port)" \
  --https "127.0.0.1:$(free_port)" --cert "$work/web.pem" --key "$work/web.key" --web-ca "$work/web-ca.pem" \
  --web "$PWD/../frontend-rust/dist" --releases "$work/releases" |
  awk -v phrase="$work/root-phrase" '/^Root phrase: /{sub(/^Root phrase: /, ""); print >phrase; next} {print}' >"$work/primary"
[[ $(wc -w <"$work/root-phrase") -eq 24 ]]
genesis=$(sed -n 's/^Cluster ID: //p' "$work/primary")
[[ $genesis =~ ^[0-9a-f]{64}$ ]]
../rust/target/debug/opendeploy-node run --observe-only --data "$work/data" >>"$work/primary" &
primary=$!
for ((i=0;i<100;i++)); do
  if grep -q '^Listening on https' "$work/primary"; then break; fi
  sleep 0.1
done
secure=$(sed -n 's|^Listening on https://||p' "$work/primary")
cluster=$(sed -n 's/^Cluster listening on //p' "$work/primary")
[[ $secure && $cluster ]]
ssh -N -o ExitOnForwardFailure=yes -o ControlMaster=no -o ControlPath=none \
  -F "${LIMA_HOME:-$HOME/.lima}/$guest/ssh.config" -R "127.0.0.1:18008:$secure" -R "127.0.0.1:19443:$cluster" "lima-$guest" &
tunnel=$!
export OPD_REMOTE_WEB=$secure OPD_REMOTE_WEB_CA=$work/web-ca.pem OPD_REMOTE_SECRET
OPD_REMOTE_SECRET=$(openssl rand -hex 16)
remote(){ ../rust/target/debug/examples/remote "$@"; }
remote invite <"$work/root-phrase" >"$work/invite"
[[ $(sed -n 2p "$work/invite") == "$genesis" ]]
inside curl -fsS --retry 6 --retry-connrefused --cacert /tmp/web-ca.pem \
  "https://127.0.0.1:18008/download/opendeploy-node-$image_arch" -o /tmp/opendeploy-node
inside chmod +x /tmp/opendeploy-node
inside bash -ec '
  read -r invite
  read -r genesis
  if [[ -d /tmp/runtime ]]; then export OPENDEPLOY_RUNTIME_DIR=/tmp/runtime; fi
  /tmp/opendeploy-node install worker --invite "$invite" --trusted-genesis "$genesis" --version "$1" --cluster-addr 127.0.0.1:19443 --web-ca /tmp/web-ca.pem \
      --underlay-address "$(hostname -I | cut -d" " -f1)"
' -- "$version" <"$work/invite"
# Pin the manifest that this guest's fixture registry actually serves.
OPD_LOADGEN_SHA256=$(inside bash -eo pipefail -c 'curl -fsS http://127.0.0.1:5000/v2/loadgen/manifests/1 | sha256sum | cut -c1-64' </dev/null)
export OPD_LOADGEN_SHA256
if ! remote approve; then
  inside journalctl -u opendeploy-node --no-pager -n 30
  exit 1
fi
for name in opendeploy-node opendeploy-reconciler; do
  actual=$(inside sha256sum "/usr/local/lib/opendeploy/current/$name" | cut -d' ' -f1)
  [[ $actual == "$(cut -d' ' -f1 "$work/releases/$name-$version-linux-$arch.sha256")" ]]
done
inside bash -ec '
  worker=opendeploy-node.service
  current(){ systemctl show "$worker" -p MainPID --value; }
  service(){
    local pid
    for n in {1..60}; do
      pid=$(current)
      if [[ $pid != 0 && $pid != "$1" ]] && pgrep -P "$pid" -f "opendeploy-reconciler containers" >/dev/null &&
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
  test ! -e /var/lib/opendeploy/member/invite
  base=/usr/local/lib/opendeploy
  "$base/current/opendeploy-node" upgrade --version 0.1.1
  service "$before"
  "$base/current/opendeploy-node" --version | grep -Fx "opendeploy-node 0.1.1"
  "$base/current/opendeploy-reconciler" --version | grep -Fx "opendeploy-reconciler 0.1.1"
  [[ $(pgrep -x loadgen) == "$workload" ]]
'
remote verify
echo "Remote worker service reconnected with the same identity and workload"
inside systemctl stop opendeploy-node
remote evict
inside bash -ec '
  systemctl start opendeploy-node
  dir=/var/lib/opendeploy/member
  for n in {1..90}; do
    if [[ -f $dir/evicted && ! -e /var/lib/opendeploy/node.keys && ! -e $dir/cert.pem ]] && ! pgrep -x loadgen >/dev/null; then
      echo "Worker evicted offline discarded its local identity and removed the workload"
      # The marker keeps the unit from starting the node again.
      sleep 6
      state=$(systemctl show opendeploy-node -p ActiveState --value)
      if [[ $state == active || $state == activating ]]; then
        echo "The evicted node is $state" >&2
        journalctl --no-pager -u opendeploy-node -n 12
        exit 1
      fi
      exit 0
    fi
    sleep 1
  done
  ls -la $dir
  pgrep -a loadgen || true
  journalctl --no-pager -u opendeploy-node | grep -v "this node was evicted\|Scheduled restart job\|Started opendeploy-node\|Failed with result\|Main process exited" | tail -n 40
  exit 1
'

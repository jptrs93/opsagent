#!/usr/bin/env bash
# A Linux service, runtime, upgrade and real workload test on a new local VM.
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
next=0.1.1
if [[ ${OPD_PREBUILT:-false} != true ]]; then
  OPD_SELF_VERSION=0.1.0 OPD_RELEASES="$next" ./build-linux.sh
fi
image=${OPD_LIMA_IMAGE:-"$PWD/.mock-artifacts/lima/ubuntu-24.04-server-cloudimg-$arch.img"}
if [[ ! -f $image ]]; then
  image="https://cloud-images.ubuntu.com/releases/24.04/release/ubuntu-24.04-server-cloudimg-$arch.img"
fi
mkdir -p .tmp
guest="opd-rust-$(openssl rand -hex 6)"
work="$PWD/.tmp/$guest"
mkdir -p "$work"
(cd ../testexamples/loadgen && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" go build -trimpath -ldflags='-s -w' -o "$work/loadgen" .)
(cd ../rust/reconciler && CGO_ENABLED=0 GOOS=linux GOARCH="$arch" go build -trimpath -ldflags='-s -w' -o "$work/session" ../../testing-vms-rust/testdata/session.go)
cat > "$work/systemd.yaml" <<EOF
arch: $image_arch
images:
- location: "$image"
  arch: $image_arch
cpus: 2
memory: 2GiB
disk: 10GiB
mounts: []
containerd:
  user: false
  system: false
portForwards:
- guestPortRange: [1, 65535]
  ignore: true
EOF
limactl create --tty=false --name="$guest" "$work/systemd.yaml"
cleanup() {
  if [[ $? != 0 ]]; then
    limactl shell --tty=false "$guest" sudo journalctl -u opendeploy-node --no-pager -n 40 || true
  fi
  if [[ -n ${tunnel:-} ]]; then kill "$tunnel" || true; fi
  limactl stop "$guest" || true
  limactl delete "$guest"
  rm -f "$work/session" "$work/loadgen" "$work/systemd.yaml"
  rmdir "$work"
}
trap cleanup EXIT
limactl start --tty=false --timeout=5m "$guest"
limactl copy "$stage.tar.gz" "$guest:/tmp/stage.tar.gz"
limactl copy guest-systemd.sh fixture-registry.py "$work/loadgen" "$work/session" "$guest:/tmp/"
inside() { limactl shell --tty=false "$guest" sudo "$@"; }
inside bash /tmp/guest-systemd.sh install
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
ssh -N -o ExitOnForwardFailure=yes -o ControlMaster=no -o ControlPath=none \
  -F "${LIMA_HOME:-$HOME/.lima}/$guest/ssh.config" -L "127.0.0.1:$port:127.0.0.1:8080" "lima-$guest" &
tunnel=$!
toolchain=$(cd ../rust && rustup show active-toolchain | cut -d ' ' -f 1)
workload() {
  OPD_TUNNEL_PORT=$port CARGO_TARGET_DIR=../rust/target cargo "+$toolchain" run --locked --example workload -- "$@"
}
curl -fsS --retry 5 --retry-connrefused "http://127.0.0.1:$port/health"
# Read the address first. Inside the pipeline its ssh would share the pipe
# with the client and could take the root phrase from it.
address=$(inside hostname -I </dev/null | awk '{print $1}')
# Pin the manifest that this guest's fixture registry actually serves.
OPD_LOADGEN_SHA256=$(inside bash -eo pipefail -c 'curl -fsS http://127.0.0.1:5000/v2/loadgen/manifests/1 | sha256sum | cut -c1-64' </dev/null)
export OPD_LOADGEN_SHA256
inside cat /root/root-phrase | workload setup "$address"
inside bash /tmp/guest-systemd.sh session | workload recreate
inside bash /tmp/guest-systemd.sh verify
inside bash /tmp/guest-systemd.sh reject-upgrade "$next"
workload upgrade "$next" </dev/null
inside bash /tmp/guest-systemd.sh check-upgrade "$next"
inside bash /tmp/guest-systemd.sh session | workload post-upgrade
inside bash /tmp/guest-systemd.sh verify
workload proxy "$next" </dev/null
inside bash /tmp/guest-systemd.sh check-proxy "$next"
inside bash /tmp/guest-systemd.sh verify
if [[ ${OPD_BROWSER_CHECK:-false} == true ]]; then
  node e2e/workload.mjs "$port"
fi

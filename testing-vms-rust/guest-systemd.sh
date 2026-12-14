#!/usr/bin/env bash
# Inside a throwaway guest, with no shared host directories.
set -euo pipefail
base=/usr/local/lib/opendeploy
worker=opendeploy-worker.service
pid() { systemctl show "$1" -p MainPID --value; }
connected() {
  local current
  for _ in {1..40}; do
    current=$(pid "$worker")
    if [[ $current != 0 && $current != "$1" ]] && pgrep -P "$current" -f 'opendeploy-reconciler' >/dev/null &&
      journalctl --no-pager -u "$worker" "_PID=$current" | grep -q 'Following node 1 at block '; then
      return
    fi
    sleep 1
  done
  journalctl --no-pager -u "$worker" -n 20 >&2
  return 1
}

if [[ $1 == install ]]; then
  install -d -m 0755 /opt/stage
  tar -xf /tmp/stage.tar.gz -C /opt/stage
  systemd-run --unit=fixture-registry /usr/bin/python3 /tmp/fixture-registry.py
  umask 077
  bash /opt/stage/install-primary.sh --origin http://localhost:8080 \
    --http 127.0.0.1:8080 --cluster 127.0.0.1:9443 \
    --underlay-address "$(hostname -I | awk '{print $1}')" >/root/installation.log
  curl -fsS --retry 5 --retry-connrefused http://127.0.0.1:8080/health
  systemctl is-active opendeploy-primary opendeploy-worker opendeploy-containerd
  connected 0
elif [[ $1 == session ]]; then
  ctr=(/var/lib/opendeploy/runtime/bin/ctr --address /run/opendeploy/containerd.sock --namespace opendeploy)
  task=$("${ctr[@]}" tasks list | awk -v pid="$(pgrep -x loadgen)" '$2==pid{print $1}')
  [[ -n $task ]]
  "${ctr[@]}" tasks exec --exec-id test-session "$task" /session
elif [[ $1 == verify ]]; then
  [[ $(curl -fsS http://127.0.0.1:18080/ | wc -c) == 65536 ]]
  process=$(pgrep -x loadgen)
  config=$(tr '\0' '\n' <"/proc/$process/environ" | sed -n 's/^CONFIG_PATH=//p')
  [[ $config == /opendeploy-env-assets/* ]]
  [[ $(cat "/proc/$process/root$config") == 'this file came via the worker' ]]
  grep -zqx LOADGEN_MEM_MIB=8 "/proc/$process/environ"
  grep -zqx LOADGEN_CPU_PERCENT=7 "/proc/$process/environ"
  echo 'HTTP response, secret, plain value and mounted asset verified'
elif [[ $1 == reject-upgrade ]]; then
  version=$2
  original=$(readlink "$base/current")
  previous=$(pid "$worker")
  daemon=$(pid opendeploy-containerd)
  if "$base/upgrade-worker" --version "$version" --reconciler-sha256 "$(printf '%064d' 0)"; then
    echo 'Invalid reconciler checksum accepted' >&2
    exit 1
  fi
  [[ $original == "$(readlink "$base/current")" && $previous == "$(pid "$worker")" ]]
  printf '%s %s %s %s\n' "$original" "$previous" "$daemon" "$(pgrep -x loadgen)" >/root/before-upgrade
elif [[ $1 == check-upgrade ]]; then
  version=$2
  read -r original previous daemon running </root/before-upgrade
  connected "$previous"
  [[ $running == "$(pgrep -x loadgen)" ]]
  [[ $original != "$(readlink "$base/current")" && $daemon == "$(pid opendeploy-containerd)" ]]
  case $(uname -m) in
    aarch64) arch=arm64 ;;
    x86_64) arch=amd64 ;;
  esac
  for binary in opendeploy-worker opendeploy-reconciler; do
    cmp "$base/$binary" "/opt/stage/releases/$binary-$version-linux-$arch"
  done
  "$base/opendeploy-worker" --version | grep -F "$version"
  "$base/opendeploy-reconciler" --version | grep -F "$version"
  echo 'Paired upgrade passed'
else
  exit 2
fi

#!/usr/bin/env bash
# Inside a throwaway guest, with no shared host directories.
set -euo pipefail
base=/usr/local/lib/opendeploy
worker=opendeploy-node.service
pid() { systemctl show "$1" -p MainPID --value; }
connected() {
  local current
  for _ in {1..90}; do
    current=$(pid "$worker")
    if [[ $current != 0 && $current != "$1" ]] && pgrep -P "$current" -f 'opendeploy-reconciler containers' >/dev/null &&
      journalctl --no-pager -u "$worker" "_PID=$current" | grep -q 'Following node 1 at block '; then
      return
    fi
    sleep 1
  done
  journalctl --no-pager -u "$worker" -n 20 >&2
  return 1
}
# The installer prints the root phrase once. The phrase goes to a file of
# its own with mode 0600, and the rest of the output to the log.
install_primary() {
  local phrase=$1 log=$2
  shift 2
  install -m 0600 /dev/null "$phrase"
  /opt/stage/opendeploy-node install primary "$@" |
    awk -v phrase="$phrase" '/^Root phrase: /{sub(/^Root phrase: /, ""); print >phrase; next} {print}' >"$log"
  [[ $(wc -w <"$phrase") -eq 24 ]]
  grep -Eq '^Cluster ID: [0-9a-f]{64}$' "$log"
}

if [[ $1 == install ]]; then
  install -d -m 0755 /opt/stage
  tar -xf /tmp/stage.tar.gz -C /opt/stage
  systemd-run --unit=fixture-registry /usr/bin/python3 /tmp/fixture-registry.py
  umask 077
  # Verify a fresh primary-only install before installing the combined node
  # in its own data directory on this disposable guest.
  # The client of this test and the agent of the node sign no write, which
  # a cluster takes under the trusted-leader policy alone.
  install_primary /root/primary-only.phrase /root/primary-only.log --no-local-worker --write-trust trusted-leader \
    --data /srv/primary-only --http 127.0.0.1:8081 --cluster 127.0.0.1:9444
  curl -fsS --retry 5 --retry-connrefused http://127.0.0.1:8081/health
  # A node with no containers capability runs the agent and the host half
  # of the reconciler, and installs no container runtime.
  test -f /srv/primary-only/member/node.id
  test -f /srv/primary-only/external-install.json
  for _ in {1..40}; do
    if journalctl --no-pager -u "$worker" | grep -q 'Following node 1 at block '; then break; fi
    sleep 1
  done
  pgrep -P "$(pid "$worker")" -f 'opendeploy-reconciler host' >/dev/null
  if pgrep -P "$(pid "$worker")" -f 'opendeploy-reconciler containers' >/dev/null; then exit 1; fi
  test ! -e /etc/systemd/system/opendeploy-containerd.service
  systemctl stop "$worker"
  echo 'Primary-only installation passed'
  install_primary /root/root-phrase /root/installation.log --write-trust trusted-leader --origin http://localhost:8080 \
    --http 127.0.0.1:8080 --cluster 127.0.0.1:9443 \
    --underlay-address 127.0.0.1
  curl -fsS --retry 5 --retry-connrefused http://127.0.0.1:8080/health
  # The node installs the container runtime once it is told that it holds
  # the containers capability.
  connected 0
  systemctl is-active opendeploy-node opendeploy-containerd
  main=$(pid "$worker")
  [[ $(cat "/proc/$main/oom_score_adj") == -999 ]]
  journalctl --no-pager -u "$worker" "_PID=$main" | grep -F 'Cluster listening on '
  test -f /var/lib/opendeploy/run.json
  # Reopen the existing cluster with a new host address. The worker must
  # report it even though the local member connection still uses loopback.
  systemctl stop "$worker"
  "$base/current/opendeploy-node" init --releases "$base/releases" \
    --origin http://localhost:8080 --underlay-address "$(hostname -I | awk '{print $1}')" >/root/reopen.log
  test ! -s /root/reopen.log
  systemctl start "$worker"
  connected "$main"
  if journalctl --no-pager -u "$worker" | grep -F -e 'Root phrase: ' -f /root/primary-only.phrase -f /root/root-phrase >/dev/null; then
    echo 'Root phrase leaked into the service journal' >&2
    exit 1
  fi
elif [[ $1 == session ]]; then
  ctr=(/var/lib/opendeploy/runtime/bin/ctr --address /run/opendeploy/containerd.sock --namespace opendeploy)
  task=$("${ctr[@]}" tasks list | awk -v pid="$(pgrep -x loadgen)" '$2==pid{print $1}')
  [[ -n $task ]]
  # The containers half serves the socket once it holds the state of the
  # node again, which is a moment after the agent follows the feed.
  for attempt in {1..30}; do
    if "${ctr[@]}" tasks exec --exec-id "test-session-$attempt" "$task" /session 2>/tmp/session.err; then exit 0; fi
    sleep 1
  done
  cat /tmp/session.err >&2
  exit 1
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
  hash=$(cat "$base"/releases/opendeploy-node-"$version"-linux-*.sha256)
  if "$base/current/opendeploy-node" upgrade --version "$version" --sha256 "$hash" --reconciler-sha256 "$(printf '%064d' 0)" 2>/tmp/rejected; then
    echo 'Invalid reconciler checksum accepted' >&2
    exit 1
  fi
  grep -F 'checksum mismatch for opendeploy-reconciler' /tmp/rejected
  [[ $original == "$(readlink "$base/current")" && $previous == "$(pid "$worker")" ]]
  printf '%s %s %s %s %s\n' "$original" "$previous" "$daemon" "$(pgrep -x loadgen)" "$(pgrep -f '^/opendeploy dataplane')" >/root/before-upgrade
elif [[ $1 == check-upgrade ]]; then
  version=$2
  read -r original previous daemon running proxy </root/before-upgrade
  connected "$previous"
  [[ $running == "$(pgrep -x loadgen)" ]]
  [[ $original != "$(readlink "$base/current")" && $daemon == "$(pid opendeploy-containerd)" ]]
  case $(uname -m) in
    aarch64) arch=arm64 ;;
    x86_64) arch=amd64 ;;
  esac
  for binary in opendeploy-node opendeploy-reconciler; do
    cmp "$base/current/$binary" "/opt/stage/releases/$binary-$version-linux-$arch"
  done
  "$base/current/opendeploy-node" --version | grep -F "$version"
  "$base/current/opendeploy-reconciler" --version | grep -F "$version"
  # The worker release moved alone: the proxy runs on from the release the
  # node was installed with, in the container it had.
  held=$(readlink /var/lib/opendeploy/proxy/current)
  [[ $held != "$version" && $proxy == "$(pgrep -f '^/opendeploy dataplane')" ]]
  cmp "/var/lib/opendeploy/proxy/$held" "/opt/stage/releases/opendeploy-reconciler-$held-linux-$arch"
  printf '%s %s\n' "$(pid "$worker")" "$proxy" >/root/before-proxy
  echo 'Paired upgrade passed'
elif [[ $1 == check-proxy ]]; then
  version=$2
  read -r agent proxy </root/before-proxy
  case $(uname -m) in
    aarch64) arch=arm64 ;;
    x86_64) arch=amd64 ;;
  esac
  [[ $agent == "$(pid "$worker")" ]]
  [[ $(readlink /var/lib/opendeploy/proxy/current) == "$version" ]]
  [[ $(find /var/lib/opendeploy/proxy -mindepth 1 -maxdepth 1 | wc -l) == 2 ]]
  cmp "/var/lib/opendeploy/proxy/$version" "/opt/stage/releases/opendeploy-reconciler-$version-linux-$arch"
  running=$(pgrep -f '^/opendeploy dataplane')
  [[ -n $running && $running != "$proxy" ]]
  cmp "/proc/$running/exe" "/opt/stage/releases/opendeploy-reconciler-$version-linux-$arch"
  # The proxy that was replaced left no veth: one of the two slots is held.
  [[ $(ip -o link show | grep -cE ': od1s[01][@:]') == 1 ]]
  echo 'Proxy release changed apart from the worker'
else
  exit 2
fi

package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

const containerResourcesScript = `set -eu
fail() { echo "FAIL: $*" >&2; exit 1; }
want() { GOT="$(cat "$1")"; [ "$GOT" = "$2" ] || fail "$1 is '$GOT', want '$2'"; }
ROOT=/sys/fs/cgroup
[ "$(stat -fc %T $ROOT)" = "cgroup2fs" ] || fail "$ROOT is not cgroup v2"

PID=""
BEST=""
for P in $(pgrep -f 'bin/loadgen' || true); do
  if tr '\0' '\n' < "/proc/$P/environ" | grep -qx "RESOURCES_E2E_MARK=$RESOURCES_MARK"; then PID="$P"; else BEST="$P"; fi
done
[ -n "$PID" ] || fail "no loadgen process has RESOURCES_E2E_MARK=$RESOURCES_MARK"
[ -n "$BEST" ] || fail "no loadgen process without resources runs on this node"

CG="$(cut -d: -f3 "/proc/$PID/cgroup")"
case "$CG" in /opendeploy/best_effort/*) fail "a container that states CPU stands under best_effort: $CG";; /opendeploy/opendeploy-*) ;; *) fail "the cgroup of the container is $CG";; esac
DIR="$ROOT$CG"
want "$DIR/memory.max" "$RESOURCES_MEMORY_BYTES"
want "$DIR/memory.min" "$RESOURCES_MEMORY_BYTES"
want "$DIR/memory.swap.max" "0"
want "$DIR/memory.oom.group" "1"
want "$DIR/cpu.max" "$((RESOURCES_CPU_LIMIT_MILLIS * 100)) 100000"
want "$DIR/cpu.weight" "$((9400 * RESOURCES_CPU_MILLIS / (1000 * $(nproc))))"
want "/proc/$PID/oom_score_adj" "0"

BCG="$(cut -d: -f3 "/proc/$BEST/cgroup")"
case "$BCG" in /opendeploy/best_effort/opendeploy-*) ;; *) fail "a container that states no CPU stands in $BCG, want it under /opendeploy/best_effort";; esac
BDIR="$ROOT$BCG"
want "$BDIR/memory.max" "max"
want "$BDIR/memory.min" "0"
want "$BDIR/memory.oom.group" "1"
want "$BDIR/cpu.max" "max 100000"
want "$BDIR/cpu.weight" "100"
want "/proc/$BEST/oom_score_adj" "1000"

want "$ROOT/opendeploy/cpu.weight" "2000"
want "$ROOT/opendeploy/best_effort/cpu.weight" "500"
SUM=0
for F in "$ROOT"/opendeploy/opendeploy-*/memory.min "$ROOT"/opendeploy/best_effort/opendeploy-*/memory.min; do
  [ -e "$F" ] || continue
  SUM=$((SUM + $(cat "$F")))
done
[ "$SUM" -ge "$RESOURCES_MEMORY_BYTES" ] || fail "the containers reserve $SUM bytes together, below the one this check found"
want "$ROOT/opendeploy/memory.min" "$SUM"
BSUM=0
for F in "$ROOT"/opendeploy/best_effort/opendeploy-*/memory.min; do
  [ -e "$F" ] || continue
  BSUM=$((BSUM + $(cat "$F")))
done
want "$ROOT/opendeploy/best_effort/memory.min" "$BSUM"

WORKER="$(systemctl show -p MainPID --value opendeploy-node.service)"
want "/proc/$WORKER/oom_score_adj" "-999"
AGENT="$(pgrep -P "$WORKER" -f 'opendeploy-reconciler containers')" || fail "no running reconciler"
want "/proc/$AGENT/oom_score_adj" "-999"
PROXY=""
for D in "$ROOT"/opendeploy/opendeploy-1-*-1-*/; do
  [ -d "$D" ] || continue
  P="$(head -n 1 "$D/cgroup.procs")"
  if [ -n "$P" ]; then PROXY="$P"; want "$D/cpu.weight" "100"; fi
done
[ -n "$PROXY" ] || fail "the proxy of the node has no cgroup under $ROOT/opendeploy"
want "/proc/$PROXY/oom_score_adj" "-900"
echo "cgroup=$CG best_effort=$BCG reserved=$SUM agent=$AGENT proxy=$PROXY"
`

func (c *config) containerResourceChecks() error {
	return c.step("container resource checks", "the cgroup of a container holds what its deployment states, and the node orders what the kernel kills", func() error {
		stateFile := filepath.Join(c.ResultsDir, "container-resources.env")
		state, err := loadShellEnvFile(stateFile)
		if err != nil {
			logf("Skipping the container resource check: the flows did not run that case (%s is missing)", stateFile)
			return nil
		}
		keys := []string{"RESOURCES_MARK", "RESOURCES_MEMORY_BYTES", "RESOURCES_CPU_MILLIS", "RESOURCES_CPU_LIMIT_MILLIS"}
		envs := map[string]string{}
		for _, key := range keys {
			if state[key] == "" {
				return fmt.Errorf("%s is missing from %s", key, stateFile)
			}
			envs[key] = state[key]
		}
		out, runErr := c.vmEnvSudoOutput(c.SecondaryName, envs, containerResourcesScript)
		if writeErr := os.WriteFile(filepath.Join(c.ResultsDir, "container-resources-check.txt"), []byte(out), 0o644); writeErr != nil {
			logf("Warning: writing the container resource check output failed: %v", writeErr)
		}
		if runErr != nil {
			return fmt.Errorf("container resource check on %s failed: %w\n%s", c.SecondaryName, runErr, out)
		}
		logf("Container resource check on %s passed: %s", c.SecondaryName, strings.TrimSpace(out))
		return nil
	})
}

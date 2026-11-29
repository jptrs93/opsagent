package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

const privateRootsScript = `set -eu
fail() { echo "FAIL: $*" >&2; exit 1; }
for ROOT in /var/lib/opendeploy-volumes /var/lib/opendeploy-assets /var/lib/opendeploy-nix; do
  [ -d "$ROOT" ] || fail "$ROOT is missing"
  GOT="$(stat -c '%a %u' "$ROOT")"
  [ "$GOT" = "700 0" ] || fail "$ROOT is mode and owner '$GOT', want '700 0'"
  if setpriv --reuid 65534 --regid 65534 --clear-groups ls "$ROOT" >/dev/null 2>&1; then
    fail "an unprivileged user can list $ROOT"
  fi
done
echo "roots=private"
`

const volumeOwnerScript = `set -eu
fail() { echo "FAIL: $*" >&2; exit 1; }
WANT_UID="${VOLUME_OWNER%%:*}"
WANT_GID="${VOLUME_OWNER##*:}"
PID="$(pgrep -u "$WANT_UID" -f "$VOLUME_OWNER_PROCESS" | head -n 1 || true)"
if [ -z "$PID" ]; then
  ps -eo pid,uid,gid,args | grep -F "$VOLUME_OWNER_PROCESS" | grep -v grep || true
  fail "no $VOLUME_OWNER_PROCESS process runs as uid $WANT_UID"
fi
PROC="$(ps -o uid= -o gid= -p "$PID" | awk '{print $1":"$2}')"
[ "$PROC" = "$VOLUME_OWNER" ] || fail "process $PID runs as $PROC, want $VOLUME_OWNER"
SEEN="$(stat -c '%u:%g' "/proc/$PID/root/data")"
[ "$SEEN" = "$VOLUME_OWNER" ] || fail "/data inside the container is owned by $SEEN, want $VOLUME_OWNER"
HOST="$(find /var/lib/opendeploy-volumes -mindepth 2 -maxdepth 2 -name default -uid "$WANT_UID" | head -n 1)"
[ -n "$HOST" ] || fail "no volume under /var/lib/opendeploy-volumes is owned by uid $WANT_UID"
GOT="$(stat -c '%u:%g %a' "$HOST")"
[ "$GOT" = "$VOLUME_OWNER 755" ] || fail "$HOST is '$GOT', want '$VOLUME_OWNER 755'"
if setpriv --reuid "$WANT_UID" --regid "$WANT_GID" --clear-groups ls "$HOST" >/dev/null 2>&1; then
  fail "a host user with uid $WANT_UID reaches $HOST by path"
fi
setpriv --reuid "$WANT_UID" --regid "$WANT_GID" --clear-groups touch /proc/self/fd/3/owner-probe 3<"$HOST" || fail "uid $WANT_UID cannot write the volume through an open handle"
PROBE="$(stat -c '%u:%g' "$HOST/owner-probe")"
rm -f "$HOST/owner-probe"
[ "$PROBE" = "$VOLUME_OWNER" ] || fail "the probe file is owned by $PROBE, want $VOLUME_OWNER"
echo "pid=$PID process=$PROC volume=$HOST owner=$SEEN by_path=denied writable=yes"
`

func (c *config) volumeOwnerChecks() error {
	return c.step("volume owner checks", "private data roots on every node, and a non-root container that owns its volume", func() error {
		dir := filepath.Join(c.ResultsDir, "volume-owner-checks")
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return err
		}
		run := func(name, label, script string, envs map[string]string) error {
			out, runErr := c.vmEnvSudoOutput(name, envs, script)
			if writeErr := os.WriteFile(filepath.Join(dir, name+"-"+label+".txt"), []byte(out), 0o644); writeErr != nil {
				logf("Warning: writing %s %s output failed: %v", name, label, writeErr)
			}
			if runErr != nil {
				return fmt.Errorf("%s check on %s failed: %w\n%s", label, name, runErr, out)
			}
			logf("Volume owner check (%s) on %s passed: %s", label, name, strings.TrimSpace(out))
			return nil
		}
		for _, name := range c.clusterVMNames() {
			if err := c.substep("roots "+name, "volume, asset and Nix store roots are 0700 and closed to an unprivileged user", func() error {
				return run(name, "roots", privateRootsScript, map[string]string{})
			}); err != nil {
				return err
			}
		}
		stateFile := env("OPD_VOLUME_OWNER_STATE_HOST", filepath.Join(c.ResultsDir, "volume-owner.env"))
		state, err := loadShellEnvFile(stateFile)
		if err != nil {
			logf("Skipping the non-root volume check: the flows did not run that case (%s is missing)", stateFile)
			return nil
		}
		for _, key := range []string{"VOLUME_OWNER", "VOLUME_OWNER_PROCESS"} {
			if state[key] == "" {
				return fmt.Errorf("%s is missing from %s", key, stateFile)
			}
		}
		return c.substep("owner "+c.SecondaryName, "the container runs as "+state["VOLUME_OWNER"]+" and owns its volume", func() error {
			return run(c.SecondaryName, "owner", volumeOwnerScript, map[string]string{
				"VOLUME_OWNER":         state["VOLUME_OWNER"],
				"VOLUME_OWNER_PROCESS": state["VOLUME_OWNER_PROCESS"],
			})
		})
	})
}

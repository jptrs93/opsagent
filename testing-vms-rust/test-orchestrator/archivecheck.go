package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// The worker seals past half-hours. Copy actual samples to two days ago
// so this test can run at any wall time.
const archiveSeedScript = `
set -eu
python3 - <<'PY'
import os, sqlite3, time
db = sqlite3.connect('/var/lib/opendeploy/observations.sqlite', timeout=10)
for table in os.environ['ARCHIVE_SEED_TABLES'].split():
    kind = {'run': 2, 'node': 3}[table]
    for _ in range(45):
        rows = db.execute('SELECT kind,deployment,time,data FROM observations WHERE kind=? ORDER BY time DESC LIMIT 3', (kind,)).fetchall()
        if rows:
            break
        time.sleep(2)
    if not rows:
        raise RuntimeError('missing samples for ' + table)
    with db:
        for k, dep, stamp, data in rows:
            db.execute('INSERT INTO observations(kind,deployment,time,data) VALUES (?,?,?,?)',
                       (k, dep, stamp - 2 * 86400000, data))
    print(table, len(rows), 'samples seeded')
PY
`

const archiveVerifyScript = `
set -euo pipefail
node=1
if [[ -s /var/lib/opendeploy/member/node.id ]]; then node=$(cat /var/lib/opendeploy/member/node.id); fi
deadline=$(( $(date +%s) + ARCHIVE_WAIT_SECONDS ))
while [[ $(date +%s) -lt $deadline ]]; do
    run=0
    machine=0
    missing=0
    while read -r kind digest; do
        [[ -n "$digest" ]] || continue
        case "$kind" in
            2) run=$((run+1)) ;;
            3) machine=$((machine+1)) ;;
        esac
        url="$ARCHIVE_S3_ENDPOINT/$ARCHIVE_S3_BUCKET/$ARCHIVE_S3_PREFIX/$ARCHIVE_TENANT/$node/$digest"
        remote=$(curl -fsS --aws-sigv4 "aws:amz:$ARCHIVE_S3_REGION:s3" --user "$ARCHIVE_S3_ACCESS_KEY_ID:$ARCHIVE_S3_SECRET_ACCESS_KEY" "$url" 2>/dev/null | sha256sum | cut -d' ' -f1) || remote=
        [[ $digest == "$remote" ]] || missing=$((missing+1))
    done < <(python3 - <<'PY'
import hashlib, sqlite3
db = sqlite3.connect('/var/lib/opendeploy/observations.sqlite', timeout=10)
for kind, data in db.execute('SELECT kind,data FROM chunks WHERE kind in (2,3)'):
    print(kind, hashlib.sha256(data).hexdigest())
PY
)
    echo "node=$node deployment_metrics=$run node_metrics=$machine missing=$missing"
    if (( run > 0 && machine > 0 && missing == 0 )); then exit 0; fi
    sleep 5
done
exit 1
`

func (c *config) seedSealedMetrics(name, tables string) error {
	out, err := c.vmEnvSudoOutput(name, map[string]string{"ARCHIVE_SEED_TABLES": tables}, archiveSeedScript)
	if err != nil {
		return fmt.Errorf("seeding a past-day metric sample on %s failed: %w\n%s", name, err, out)
	}
	for _, line := range strings.Split(strings.TrimSpace(out), "\n") {
		logf("Archive seed on %s: %s", name, line)
	}
	return nil
}

func (c *config) seedPrimaryNodeMetrics() error {
	return c.seedSealedMetrics(c.PrimaryName, "node")
}

func (c *config) archiveChecks() error {
	stateFile := env("OPD_ARCHIVE_STATE_HOST", filepath.Join(c.ResultsDir, "archive.env"))
	state, err := loadShellEnvFile(stateFile)
	if err != nil {
		logf("Skipping archive checks: the flows did not turn the archive on (%s is missing)", stateFile)
		return nil
	}
	tenant, err := c.vmOutput(c.PrimaryName, "sudo", "bash", "-ec", `set -- /var/lib/opendeploy/*.mat; [[ $# == 1 ]]; basename "$1" .mat`)
	if err != nil {
		return err
	}
	envs := map[string]string{"ARCHIVE_WAIT_SECONDS": "420", "ARCHIVE_TENANT": strings.TrimSpace(tenant)}
	for _, key := range []string{"ARCHIVE_S3_ENDPOINT", "ARCHIVE_S3_BUCKET", "ARCHIVE_S3_PREFIX", "ARCHIVE_S3_REGION", "ARCHIVE_S3_ACCESS_KEY_ID", "ARCHIVE_S3_SECRET_ACCESS_KEY"} {
		if state[key] == "" {
			return fmt.Errorf("%s is missing from %s", key, stateFile)
		}
		envs[key] = state[key]
	}
	return c.step("archive checks", "sealed metrics files on the primary and a worker reach the bucket unchanged", func() error {
		names := []string{c.PrimaryName, c.SecondaryName}
		for _, name := range names {
			if err := c.substep("seed "+name, "past-day run and node metric samples, then an agent restart to seal them", func() error {
				if err := c.seedSealedMetrics(name, "run node"); err != nil {
					return err
				}
				if err := c.vmRun(name, "sudo", "systemctl", "restart", "opendeploy-worker.service"); err != nil {
					return err
				}
				return c.waitForService(name, "opendeploy-worker.service")
			}); err != nil {
				return err
			}
		}
		if err := c.substep("primary health", c.PrimaryName, func() error { return c.waitForHealthz(c.PrimaryName) }); err != nil {
			return err
		}
		dir := filepath.Join(c.ResultsDir, "archive-checks")
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return err
		}
		for _, name := range names {
			if err := c.substep("bucket "+name, "each sealed file is an object under "+state["ARCHIVE_S3_PREFIX"]+" with the same SHA-256", func() error {
				out, runErr := c.vmEnvSudoOutput(name, envs, archiveVerifyScript)
				if writeErr := os.WriteFile(filepath.Join(dir, name+".txt"), []byte(out), 0o644); writeErr != nil {
					logf("Warning: writing %s output failed: %v", name, writeErr)
				}
				if runErr != nil {
					return fmt.Errorf("archive check on %s failed: %w\n%s", name, runErr, out)
				}
				logf("Archive check on %s passed: %s", name, strings.SplitN(strings.TrimSpace(out), "\n", 2)[0])
				return nil
			}); err != nil {
				return err
			}
		}
		return nil
	})
}

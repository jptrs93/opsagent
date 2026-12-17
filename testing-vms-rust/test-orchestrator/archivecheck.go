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
dir=/var/lib/opendeploy
chmod 755 /tmp/worker-state
for i in $(seq 45); do
    if /tmp/worker-state ready "$dir" $ARCHIVE_SEED_TABLES; then break; fi
    sleep 2
done
systemctl stop opendeploy-node.service
trap 'systemctl start opendeploy-node.service' EXIT
/tmp/worker-state seed "$dir" $ARCHIVE_SEED_TABLES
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
    inventory=$(/tmp/worker-state chunks /var/lib/opendeploy) || { sleep 2; continue; }
    while read -r kind digest; do
        [[ -n "$digest" ]] || continue
        case "$kind" in
            2) run=$((run+1)) ;;
            3) machine=$((machine+1)) ;;
        esac
        url="$ARCHIVE_S3_ENDPOINT/$ARCHIVE_S3_BUCKET/$ARCHIVE_S3_PREFIX/$ARCHIVE_TENANT/$node/$digest"
        remote=$(curl -fsS --aws-sigv4 "aws:amz:$ARCHIVE_S3_REGION:s3" --user "$ARCHIVE_S3_ACCESS_KEY_ID:$ARCHIVE_S3_SECRET_ACCESS_KEY" "$url" 2>/dev/null | sha256sum | cut -d' ' -f1) || remote=
        [[ $digest == "$remote" ]] || missing=$((missing+1))
    done <<< "$inventory"
    echo "node=$node deployment_metrics=$run node_metrics=$machine missing=$missing"
    if (( run > 0 && machine > 0 && missing == 0 )); then exit 0; fi
    sleep 5
done
exit 1
`

func (c *config) seedSealedMetrics(name, tables string) error {
	if err := run("limactl", "copy", filepath.Join(c.stage(), "worker-state"), name+":/tmp/worker-state"); err != nil {
		return err
	}
	out, err := c.vmEnvSudoOutput(name, map[string]string{"ARCHIVE_SEED_TABLES": tables}, archiveSeedScript)
	if err != nil {
		return fmt.Errorf("seeding a past-day metric sample on %s failed: %w\n%s", name, err, out)
	}
	for _, line := range strings.Split(strings.TrimSpace(out), "\n") {
		logf("Archive seed on %s: %s", name, line)
	}
	return c.waitForService(name, "opendeploy-node.service")
}

func (c *config) seedPrimaryNodeMetrics() error {
	if err := c.seedSealedMetrics(c.PrimaryName, "node"); err != nil {
		return err
	}
	return c.waitForHealthz(c.PrimaryName)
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
				return c.seedSealedMetrics(name, "run node")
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

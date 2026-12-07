package runner

import (
	"context"
	"fmt"
	"log/slog"
	"path"
	"strconv"
	"strings"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/storage"
)

// SweepForeignContainers removes containers in the opendeploy containerd
// namespace that belong to no instance this node knows about: ids
// that do not follow the opendeploy-<dep>-<version>-<si>-<run> form, and ids
// whose deployment and instance are not in the store. Placement is
// the key rather than the full family so a rollover's previous version,
// which is live and owned by a known placement, is never touched. A foreign
// container whose task is still running is reported and left alone; only
// exited leftovers are deleted. The one exception is a running container of
// the image of the proxy: the proxy of a release up to v0.0.643 ran as a
// deployment of space 0, which no node holds since, and its container is
// removed with its network, so the proxy of the node takes its ports.
//
// Call it once the node's placements are known and before the deployment
// operator starts creating runners.
func SweepForeignContainers(ctx context.Context, store storage.OperatorStore) {
	ctx = logu.AddTag(ctx, "ContainerSweep")
	states, _, unsubscribe := store.MustFetchScheduledSnapshotAndSubscribe(nil)
	unsubscribe()
	known := make(map[placement]struct{}, len(states))
	for _, s := range states {
		known[placement{s.Instance.Deployment.DeploymentID, s.Instance.ID}] = struct{}{}
	}
	containers, err := ctrd.Default.ListContainerStates(ctx)
	if err != nil {
		slog.WarnContext(ctx, "listing containers for the foreign container sweep failed", "err", err)
		return
	}
	removed, running := 0, 0
	for _, c := range containers {
		if !foreignContainer(c.ID, known) {
			continue
		}
		if c.TaskRunning && oldProxy(c) {
			if err := ctrd.Default.Remove(ctx, c.ID); err != nil {
				slog.WarnContext(ctx, fmt.Sprintf("removing the proxy container %s of an earlier release failed", c.ID), "err", err)
				continue
			}
			dep, _, _, _, _ := parseContainerID(c.ID)
			network.Default.CleanupContainerNets(int32(dep), nil)
			slog.InfoContext(ctx, fmt.Sprintf("removed the proxy container %s of an earlier release", c.ID))
			removed++
			continue
		}
		if c.TaskRunning {
			slog.WarnContext(ctx, fmt.Sprintf("foreign container %s has a running task; left in place", c.ID))
			running++
			continue
		}
		if err := ctrd.Default.Remove(ctx, c.ID); err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("removing foreign container %s failed", c.ID), "err", err)
			continue
		}
		slog.InfoContext(ctx, fmt.Sprintf("removed foreign container %s", c.ID))
		removed++
	}
	slog.InfoContext(ctx, fmt.Sprintf("foreign container sweep finished containers=%d known_placements=%d removed=%d running_foreign=%d", len(containers), len(known), removed, running))
}

// oldProxy reports whether a foreign container runs the image of the
// proxy, which only the proxy of a release up to v0.0.643 did under a
// container id of another placement than the proxy's.
func oldProxy(c ctrd.ContainerState) bool {
	if _, _, _, _, ok := parseContainerID(c.ID); !ok {
		return false
	}
	name, _, _ := strings.Cut(c.Image, ":")
	return path.Base(name) == nodesoftware.NetproxyImage
}

type placement struct {
	deploymentID uint64
	instanceID   uint64
}

// foreignContainer reports whether a container id belongs to no known
// placement on this node.
func foreignContainer(id string, known map[placement]struct{}) bool {
	dep, _, instance, _, ok := parseContainerID(id)
	if !ok {
		return true
	}
	_, found := known[placement{dep, instance}]
	return !found
}

// parseContainerID splits opendeploy-<dep>-<version>-<si>-<run> into its
// parts. Every component must be a positive integer.
func parseContainerID(id string) (deploymentID uint64, version uint32, instanceID uint64, run uint32, ok bool) {
	parts := strings.Split(id, "-")
	if len(parts) != 5 || parts[0] != "opendeploy" {
		return 0, 0, 0, 0, false
	}
	var nums [4]uint64
	for i, p := range parts[1:] {
		bits := 64
		if i == 1 || i == 3 {
			bits = 32
		}
		if p == "" || p[0] == '+' || p[0] == '-' {
			return 0, 0, 0, 0, false
		}
		n, err := strconv.ParseUint(p, 10, bits)
		if err != nil || n == 0 {
			return 0, 0, 0, 0, false
		}
		nums[i] = n
	}
	return nums[0], uint32(nums[1]), nums[2], uint32(nums[3]), true
}

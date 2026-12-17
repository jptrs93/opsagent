package runner

import (
	"context"
	"runtime"
	"sync"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodecapacity"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/noderesources"
)

// containerCgroup is where a container stands and what its group is given,
// from the resources its deployment states. The CPU decides the branch: a
// container that states a CPU share stands under the parent with a weight
// in proportion to it, and any other under best_effort. The memory is set
// on the group wherever it stands. The proxy of a node stands under the
// parent.
func containerCgroup(r apigen.ContainerResources, proxy bool, cpuCount uint32) ctrd.Cgroup {
	if proxy {
		return ctrd.Cgroup{CPUWeight: noderesources.ProxyCPUWeight, OOMScoreAdj: noderesources.OOMScoreProxy}
	}
	g := ctrd.Cgroup{
		BestEffort:     !r.CpuMillis.Present,
		CPUWeight:      noderesources.UnreservedCPUWeight,
		CPULimitMillis: r.CpuLimitMillis.Value,
		MemoryBytes:    r.MemoryBytes.Value,
		OOMScoreAdj:    noderesources.OOMScoreUnreserved,
	}
	if r.CpuMillis.Present {
		g.CPUWeight = noderesources.CPUWeight(r.CpuMillis.Value, cpuCount)
	}
	if r.MemoryBytes.Present {
		g.OOMScoreAdj = noderesources.OOMScoreReserved
	}
	return g
}

func cpuCount() uint32 {
	return uint32(runtime.NumCPU())
}

// deviceTable is the devices of the node that a run of an instance holds.
// The primary counts the devices of a node and does not name them: the node
// gives a run the first devices of the kind that no other run holds.
type deviceTable struct {
	mu   sync.Mutex
	held map[string]uint64
}

var nodeDevices = &deviceTable{held: map[string]uint64{}}

var readDevices = func(ctx context.Context) ([]apigen.NodeDevice, error) {
	return nodecapacity.Host.Devices(ctx)
}

// take gives the instance the devices it asks for from those present, in
// the order the node states them, and drops what it held before. It gives
// none when a kind has too few that are free.
func (t *deviceTable) take(instanceID uint64, requests []apigen.DeviceRequest, present []apigen.NodeDevice) ([]string, bool) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.releaseLocked(instanceID)
	var ids []string
	for _, request := range requests {
		found := uint32(0)
		for _, device := range present {
			if found == request.Count {
				break
			}
			if _, taken := t.held[device.ID]; taken || device.Kind != request.Kind {
				continue
			}
			ids = append(ids, device.ID)
			found++
		}
		if found < request.Count {
			return nil, false
		}
	}
	for _, id := range ids {
		t.held[id] = instanceID
	}
	return ids, true
}

// adopt records the devices of a run that was started before this process.
func (t *deviceTable) adopt(instanceID uint64, ids []string) {
	t.mu.Lock()
	defer t.mu.Unlock()
	for _, id := range ids {
		t.held[id] = instanceID
	}
}

func (t *deviceTable) release(instanceID uint64) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.releaseLocked(instanceID)
}

func (t *deviceTable) releaseLocked(instanceID uint64) {
	for id, holder := range t.held {
		if holder == instanceID {
			delete(t.held, id)
		}
	}
}

// cdiNames is the CDI name of each device, as the specification the NVIDIA
// Container Toolkit generates on the host names a GPU by its UUID.
func cdiNames(ids []string) []string {
	names := make([]string, len(ids))
	for i, id := range ids {
		names[i] = "nvidia.com/gpu=" + id
	}
	return names
}

func oomCrashReason(kill ctrd.OOMKill) apigen.CrashReason {
	switch kill {
	case ctrd.OOMKillAtLimit:
		return apigen.CrashReason_CRASH_REASON_OOM_KILLED
	case ctrd.OOMKillForNode:
		return apigen.CrashReason_CRASH_REASON_NODE_OUT_OF_MEMORY
	}
	return apigen.CrashReason_CRASH_REASON_UNSPECIFIED
}

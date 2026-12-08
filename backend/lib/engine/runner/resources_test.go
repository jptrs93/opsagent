package runner

import (
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/ctrd"
)

func TestWhereAContainerStandsFollowsTheResourcesItStates(t *testing.T) {
	const gib = uint64(1) << 30
	memory, cpu, limit := apigen.Some(2*gib), apigen.Some[uint32](2000), apigen.Some[uint32](3000)
	cases := []struct {
		name  string
		r     apigen.ContainerResources
		proxy bool
		want  ctrd.Cgroup
	}{
		{"CPU and memory", apigen.ContainerResources{MemoryBytes: memory, CpuMillis: cpu}, false,
			ctrd.Cgroup{CPUWeight: 4700, MemoryBytes: 2 * gib, OOMScoreAdj: 0}},
		{"CPU alone", apigen.ContainerResources{CpuMillis: cpu, CpuLimitMillis: limit}, false,
			ctrd.Cgroup{CPUWeight: 4700, CPULimitMillis: 3000, OOMScoreAdj: 1000}},
		{"memory alone", apigen.ContainerResources{MemoryBytes: memory}, false,
			ctrd.Cgroup{BestEffort: true, CPUWeight: 100, MemoryBytes: 2 * gib, OOMScoreAdj: 0}},
		{"a CPU limit alone", apigen.ContainerResources{CpuLimitMillis: limit}, false,
			ctrd.Cgroup{BestEffort: true, CPUWeight: 100, CPULimitMillis: 3000, OOMScoreAdj: 1000}},
		{"nothing", apigen.ContainerResources{}, false,
			ctrd.Cgroup{BestEffort: true, CPUWeight: 100, OOMScoreAdj: 1000}},
		{"the proxy", apigen.ContainerResources{}, true,
			ctrd.Cgroup{CPUWeight: 100, OOMScoreAdj: -900}},
	}
	for _, c := range cases {
		if got := containerCgroup(c.r, c.proxy, 4); got != c.want {
			t.Errorf("%s: %+v, want %+v", c.name, got, c.want)
		}
	}
}

func TestARunIsGivenTheFirstDevicesNoOtherRunHolds(t *testing.T) {
	gpu := func(id string) apigen.NodeDevice {
		return apigen.NodeDevice{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, ID: id}
	}
	ask := func(n uint32) []apigen.DeviceRequest {
		return []apigen.DeviceRequest{{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: n}}
	}
	present := []apigen.NodeDevice{gpu("a"), gpu("b"), gpu("c")}
	table := &deviceTable{held: map[string]uint64{}}

	if ids, ok := table.take(1, ask(2), present); !ok || !slices.Equal(ids, []string{"a", "b"}) {
		t.Fatalf("the first run was given %v, %v", ids, ok)
	}
	if ids, ok := table.take(2, ask(2), present); ok {
		t.Fatalf("a run was given %v while one device is free", ids)
	}
	if ids, ok := table.take(2, ask(1), present); !ok || !slices.Equal(ids, []string{"c"}) {
		t.Fatalf("the second run was given %v, %v", ids, ok)
	}
	// The next run of an instance takes again and may keep what it held.
	if ids, ok := table.take(1, ask(2), present); !ok || !slices.Equal(ids, []string{"a", "b"}) {
		t.Fatalf("the next run of the first instance was given %v, %v", ids, ok)
	}
	// A device the node no longer has is given to no run.
	if ids, ok := table.take(1, ask(2), present[1:]); ok {
		t.Fatalf("a run was given %v with one device gone", ids)
	}
	table.release(2)
	if ids, ok := table.take(1, ask(2), present[1:]); !ok || !slices.Equal(ids, []string{"b", "c"}) {
		t.Fatalf("after the release the run was given %v, %v", ids, ok)
	}

	restarted := &deviceTable{held: map[string]uint64{}}
	restarted.adopt(7, []string{"a"})
	if ids, ok := restarted.take(8, ask(1), present); !ok || !slices.Equal(ids, []string{"b"}) {
		t.Fatalf("beside an adopted run a run was given %v, %v", ids, ok)
	}
}

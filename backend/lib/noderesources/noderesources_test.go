package noderesources

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const gib = 1 << 30

func TestMemoryReserveIsFivePercentBetweenItsBounds(t *testing.T) {
	cases := []struct{ memory, want uint64 }{
		{1 * gib, 500 << 20},
		{8 * gib, 500 << 20},
		{64 * gib, 64 * gib / 20},
		{125 * gib, 125 * gib / 20},
		{512 * gib, 8 * gib},
		{256 << 20, 256 << 20},
	}
	for _, c := range cases {
		if got := MemoryReserveBytes(c.memory); got != c.want {
			t.Errorf("reserve of %d = %d, want %d", c.memory, got, c.want)
		}
	}
}

func gpu(id string) apigen.NodeDevice {
	return apigen.NodeDevice{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, ID: id}
}

func resources(memory uint64, cpu uint32, gpus uint32) apigen.ContainerResources {
	r := apigen.ContainerResources{}
	if memory > 0 {
		r.MemoryBytes = apigen.Some(memory)
	}
	if cpu > 0 {
		r.CpuMillis = apigen.Some(cpu)
	}
	if gpus > 0 {
		r.Devices = []apigen.DeviceRequest{{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: gpus}}
	}
	return r
}

func TestShortNamesTheFirstResourceThatDoesNotFit(t *testing.T) {
	room := Placeable(apigen.NodeCapacity{CpuCount: 8, MemoryBytes: 64 * gib, Devices: []apigen.NodeDevice{gpu("a")}})
	if room.MemoryBytes != 64*gib-64*gib/20 || room.CPUMillis != 8000 || room.Devices[apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU] != 1 {
		t.Fatalf("placeable = %+v", room)
	}
	used := Of(resources(40*gib, 6000, 1))
	cases := []struct {
		name string
		need apigen.ContainerResources
		want apigen.PendingResource
	}{
		{"fits", resources(20*gib, 2000, 0), apigen.PendingResource_PENDING_RESOURCE_UNSPECIFIED},
		{"nothing stated", apigen.ContainerResources{}, apigen.PendingResource_PENDING_RESOURCE_UNSPECIFIED},
		{"memory", resources(21*gib, 0, 0), apigen.PendingResource_PENDING_RESOURCE_MEMORY},
		{"cpu", resources(0, 2001, 0), apigen.PendingResource_PENDING_RESOURCE_CPU},
		{"gpu", resources(0, 0, 1), apigen.PendingResource_PENDING_RESOURCE_NVIDIA_GPU},
		{"memory before cpu", resources(30*gib, 4000, 1), apigen.PendingResource_PENDING_RESOURCE_MEMORY},
	}
	for _, c := range cases {
		if got := Short(Of(c.need), used, room); got != c.want {
			t.Errorf("%s: short = %v, want %v", c.name, got, c.want)
		}
	}
}

func TestANodeThatIsOverCommittedTakesAnInstanceThatReservesNothingOfTheResource(t *testing.T) {
	room := Placeable(apigen.NodeCapacity{CpuCount: 2, MemoryBytes: 4 * gib})
	used := Of(resources(8*gib, 1000, 0))
	if got := Short(Of(resources(0, 500, 0)), used, room); got != apigen.PendingResource_PENDING_RESOURCE_UNSPECIFIED {
		t.Fatalf("short = %v", got)
	}
}

func TestCPUWeightsOfAFullNodeSumToTheScale(t *testing.T) {
	if got := CPUWeight(8000, 8); got != ReservedCPUWeightSum {
		t.Fatalf("weight of every CPU = %d", got)
	}
	if got := CPUWeight(1000, 8); got != ReservedCPUWeightSum/8 {
		t.Fatalf("weight of one CPU of eight = %d", got)
	}
	if got := CPUWeight(1, 96); got != 1 {
		t.Fatalf("weight of a thousandth = %d", got)
	}
}

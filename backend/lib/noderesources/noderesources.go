// Package noderesources is the arithmetic of what a node can hold and what an
// instance reserves of it.
package noderesources

import (
	"maps"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const (
	MinMemoryReserveBytes = 500 << 20
	MaxMemoryReserveBytes = 8 << 30

	ParentCPUWeight     = 2000
	BestEffortCPUWeight = 500
	UnreservedCPUWeight = 100
	ProxyCPUWeight      = 100
	// A node whose every CPU is reserved gives its instances this sum of
	// weights, beside BestEffortCPUWeight and ProxyCPUWeight.
	ReservedCPUWeightSum = 9400

	OOMScoreUnreserved = 1000
	OOMScoreReserved   = 0
	OOMScoreProxy      = -900
	OOMScoreAgent      = -999
)

// Amount is a quantity of each resource.
type Amount struct {
	MemoryBytes uint64
	CPUMillis   uint64
	Devices     map[apigen.DeviceKind]uint64
}

// MemoryReserveBytes is the memory of a node the scheduler places no
// reservation in.
func MemoryReserveBytes(memoryBytes uint64) uint64 {
	return min(max(memoryBytes/20, MinMemoryReserveBytes), MaxMemoryReserveBytes, memoryBytes)
}

// Of is what an instance of the resources reserves.
func Of(r apigen.ContainerResources) Amount {
	a := Amount{MemoryBytes: r.MemoryBytes.Value, CPUMillis: uint64(r.CpuMillis.Value)}
	for _, d := range r.Devices {
		a.add(d.Kind, uint64(d.Count))
	}
	return a
}

// Total is what a machine has.
func Total(c apigen.NodeCapacity) Amount {
	a := Amount{MemoryBytes: c.MemoryBytes, CPUMillis: uint64(c.CpuCount) * 1000}
	for _, d := range c.Devices {
		a.add(d.Kind, 1)
	}
	return a
}

// Placeable is what the reservations of a node may sum to.
func Placeable(c apigen.NodeCapacity) Amount {
	a := Total(c)
	a.MemoryBytes -= MemoryReserveBytes(c.MemoryBytes)
	return a
}

func (a *Amount) add(kind apigen.DeviceKind, n uint64) {
	if a.Devices == nil {
		a.Devices = map[apigen.DeviceKind]uint64{}
	}
	a.Devices[kind] += n
}

// Add adds b to a.
func (a *Amount) Add(b Amount) {
	a.MemoryBytes += b.MemoryBytes
	a.CPUMillis += b.CPUMillis
	for kind, n := range b.Devices {
		a.add(kind, n)
	}
}

func (a Amount) Equal(b Amount) bool {
	return a.MemoryBytes == b.MemoryBytes && a.CPUMillis == b.CPUMillis && maps.Equal(a.Devices, b.Devices)
}

// Zero reports whether the amount reserves nothing.
func (a Amount) Zero() bool {
	return a.MemoryBytes == 0 && a.CPUMillis == 0 && len(a.Devices) == 0
}

// Short is the first resource of which used and need together exceed room,
// in the order memory, CPU and then each kind of device. It is unspecified
// when need fits. A resource that need states none of is never short.
func Short(need, used, room Amount) apigen.PendingResource {
	if need.MemoryBytes > 0 && used.MemoryBytes+need.MemoryBytes > room.MemoryBytes {
		return apigen.PendingResource_PENDING_RESOURCE_MEMORY
	}
	if need.CPUMillis > 0 && used.CPUMillis+need.CPUMillis > room.CPUMillis {
		return apigen.PendingResource_PENDING_RESOURCE_CPU
	}
	for kind := apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU; kind <= apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU; kind++ {
		if n := need.Devices[kind]; n > 0 && used.Devices[kind]+n > room.Devices[kind] {
			return pendingOf(kind)
		}
	}
	return apigen.PendingResource_PENDING_RESOURCE_UNSPECIFIED
}

func pendingOf(kind apigen.DeviceKind) apigen.PendingResource {
	switch kind {
	case apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU:
		return apigen.PendingResource_PENDING_RESOURCE_NVIDIA_GPU
	}
	return apigen.PendingResource_PENDING_RESOURCE_UNSPECIFIED
}

// CPUWeight is the cgroup weight of an instance that reserves cpuMillis on a
// machine of cpuCount CPUs.
func CPUWeight(cpuMillis, cpuCount uint32) uint64 {
	if cpuCount == 0 {
		return 1
	}
	return min(max(ReservedCPUWeightSum*uint64(cpuMillis)/(1000*uint64(cpuCount)), 1), 10000)
}

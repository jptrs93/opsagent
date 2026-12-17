// Package noderesources is the arithmetic of what a node can hold and what an
// instance reserves of it.
package noderesources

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

// CPUWeight is the cgroup weight of an instance that reserves cpuMillis on a
// machine of cpuCount CPUs.
func CPUWeight(cpuMillis, cpuCount uint32) uint64 {
	if cpuCount == 0 {
		return 1
	}
	return min(max(ReservedCPUWeightSum*uint64(cpuMillis)/(1000*uint64(cpuCount)), 1), 10000)
}

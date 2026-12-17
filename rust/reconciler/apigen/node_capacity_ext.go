package apigen

import (
	"cmp"
	"slices"
	"strings"
)

func compareDevices(a, b *NodeDevice) int {
	if c := cmp.Compare(a.Kind, b.Kind); c != 0 {
		return c
	}
	return strings.Compare(a.ID, b.ID)
}

// SortDevices puts devices in the order a node states them: ascending by
// kind and then id.
func SortDevices(devices []NodeDevice) {
	slices.SortFunc(devices, func(a, b NodeDevice) int { return compareDevices(&a, &b) })
}

// SameCapacity reports whether two capacities state the same values.
func SameCapacity(a, b Maybe[NodeCapacity]) bool {
	if a.Present != b.Present {
		return false
	}
	if !a.Present {
		return true
	}
	x, y := &a.Value, &b.Value
	return x.CpuCount == y.CpuCount && x.MemoryBytes == y.MemoryBytes && x.DiskBytes == y.DiskBytes &&
		slices.EqualFunc(x.Devices, y.Devices, func(d, e NodeDevice) bool {
			return d.Kind == e.Kind && d.ID == e.ID && d.Model == e.Model && d.MemoryBytes == e.MemoryBytes
		})
}

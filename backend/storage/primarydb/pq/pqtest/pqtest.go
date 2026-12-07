// Package pqtest creates the database of a cluster for a test.
package pqtest

import (
	"bytes"
	"net/netip"
	"os"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// PrimaryIdentifier is the identifier of the node of the primary in a
// cluster a test creates: node 1.
const PrimaryIdentifier = "primary"

// Architecture is the architecture a machine of a test states.
const Architecture = apigen.CpuArchitecture_CPU_ARCHITECTURE_AMD64

// Capacity is the capacity a machine of a test states.
// Release is the release the primary of a test cluster runs.
func Release() apigen.RunningRelease {
	return apigen.RunningRelease{Version: "v0.0.1", Sha256: bytes.Repeat([]byte{1}, 32)}
}

func Capacity() apigen.NodeCapacity {
	return apigen.NodeCapacity{CpuCount: 4, MemoryBytes: 8 << 30, DiskBytes: 100 << 30}
}

// CreateCluster creates the database of a cluster at dbPath when no file is
// there.
func CreateCluster(dbPath string) {
	if _, err := os.Stat(dbPath); err == nil {
		return
	}
	pq.CreateCluster(dbPath, pq.PrimaryNode{Name: "primary", Identifier: PrimaryIdentifier, Underlay: netip.MustParseAddr("192.0.2.1"),
		Architecture: Architecture, Capacity: Capacity(), Release: Release()})
}

func Open(dbPath string) *pq.Queries {
	CreateCluster(dbPath)
	return pq.Open(dbPath)
}

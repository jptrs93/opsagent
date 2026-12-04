// Package pqtest creates the database of a cluster for a test.
package pqtest

import (
	"net/netip"
	"os"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// PrimaryIdentifier is the identifier of the node of the primary in a
// cluster a test creates: node 1.
const PrimaryIdentifier = "primary"

// CreateCluster creates the database of a cluster at dbPath when no file is
// there.
func CreateCluster(dbPath string) {
	if _, err := os.Stat(dbPath); err == nil {
		return
	}
	pq.CreateCluster(dbPath, pq.PrimaryNode{Name: "primary", Identifier: PrimaryIdentifier, Underlay: netip.MustParseAddr("192.0.2.1")})
}

func Open(dbPath string) *pq.Queries {
	CreateCluster(dbPath)
	return pq.Open(dbPath)
}

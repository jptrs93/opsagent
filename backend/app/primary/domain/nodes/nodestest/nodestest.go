// Package nodestest gives a test the nodes of its cluster.
package nodestest

import (
	"net/netip"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// EnsureNode returns the node with the identifier, as statetest.EnsureNode
// leaves it. The identifier of the node of the primary is
// pqtest.PrimaryIdentifier.
func EnsureNode(s *state.Engine, name, identifier string, underlay netip.Addr, wgPublicKey string) *nodes.Node {
	id := statetest.EnsureNode(s, name, identifier, underlay, wgPublicKey)
	for _, node := range nodes.ListNodes(s.Queries()) {
		if node.ID == id {
			return node
		}
	}
	panic("ensure node: the node is not listed")
}

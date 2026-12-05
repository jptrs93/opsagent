package nodes

import (
	"net/netip"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// ensureNode is the node with the identifier, as statetest.EnsureNode leaves
// it.
func ensureNode(store *state.Engine, name, identifier string, underlay netip.Addr, wgPublicKey string) *state.Node {
	id := statetest.EnsureNode(store, name, identifier, underlay, wgPublicKey)
	for _, node := range ListNodes(store.Queries()) {
		if node.ID == id {
			return node
		}
	}
	panic("ensure node: the node is not listed")
}

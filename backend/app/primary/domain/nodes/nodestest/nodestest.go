// Package nodestest gives a test the nodes of its cluster.
package nodestest

import (
	"fmt"
	"net/netip"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// EnsureNode returns the node with the identifier, as statetest.EnsureNode
// leaves it. The identifier of the node of the primary is
// pqtest.PrimaryIdentifier.
func EnsureNode(s *state.Engine, name, identifier string, underlay netip.Addr, wgPublicKey string) *state.Node {
	id := statetest.EnsureNode(s, name, identifier, underlay, wgPublicKey)
	for _, node := range nodes.ListNodes(s.Queries()) {
		if node.ID == id {
			return node
		}
	}
	panic("ensure node: the node is not listed")
}

// Enroll makes a machine a member: it requests enrolment with a node invite
// and a user accepts the request under name.
func Enroll(s *state.Engine, name string, reported apigen.NodeReported) *state.Node {
	id, _, err := statetest.RequestEnrollment(s, reported)
	if err != nil {
		panic(fmt.Sprintf("request for enrolment of %q: %v", reported.Identifier, err))
	}
	if _, err := statetest.AcceptEnrollment(s, s.Self(), id, name); err != nil {
		panic(fmt.Sprintf("accepting the enrolment of %q: %v", reported.Identifier, err))
	}
	for _, node := range nodes.ListNodes(s.Queries()) {
		if node.ID == id {
			return node
		}
	}
	panic("enroll: the accepted node is not listed")
}

// Report submits the report of the member with what change makes of what it
// states of itself, with its host addresses in their canonical form, and
// returns the node it leaves.
func Report(s *state.Engine, id uint64, change func(*apigen.NodeReported)) *state.Node {
	if _, err := statetest.ReportNode(s, id, func(r *apigen.NodeReported) {
		change(r)
		r.HostAddresses = apigen.CanonicalAddresses(r.HostAddresses)
	}); err != nil {
		panic(fmt.Sprintf("report of node %d: %v", id, err))
	}
	for _, node := range nodes.ListNodes(s.Queries()) {
		if node.ID == id {
			return node
		}
	}
	panic("report: the node is not listed")
}

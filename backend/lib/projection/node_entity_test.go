package projection

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestTheProjectionOfANodeHoldsItsEntityAtTheVersionOfItsLastWrite(t *testing.T) {
	const id = 4
	member := apigen.Node{ID: id, Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
		Operator: apigen.NodeOperator{Name: "worker"}, Reported: apigen.NodeReported{Identifier: "machine", WgPublicKey: "key a"}}
	fold := NewFold()
	fold.Seed(1, Inputs{Prefix: []byte("fd00:0:1::/48"), Nodes: []*apigen.Node{&member}, NodeVersions: map[uint64]uint32{id: 3}})
	fold.Take()
	sent := func(frame *apigen.ProjectionFrame, err error) *apigen.ProjectionFrame { return wire(t, frame, err) }
	follower := NewFollower(id)
	derived, err := follower.Apply(sent(Snapshot(fold.Tree(), fold.Scope(id), 1)))
	if err != nil {
		t.Fatal(err)
	}
	if !derived.NodeChanged || derived.Node == nil || derived.Node.Version != 3 || derived.Node.Node.ID != id || derived.Node.Node.Reported.WgPublicKey != "key a" {
		t.Fatalf("the snapshot gives the node %+v (changed %v), want it at version 3", derived.Node, derived.NodeChanged)
	}

	written := member
	written.Operator.Name = "renamed"
	update := apigen.Applied{Mutation: apigen.UpdateMutationOf(apigen.CoreEntityType_CORE_ENTITY_NODE, id, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &written}})}
	update.Metadata.Authorship.Version = 4
	if err := fold.Apply(2, []apigen.Applied{update}); err != nil {
		t.Fatal(err)
	}
	changes := fold.Take()
	delta := changes.Deltas[id]
	if delta == nil {
		t.Fatal("a write of the node changed nothing of its projection")
	}
	derived, err = follower.Apply(sent(Update(fold.Tree(), fold.Scope(id), 2, delta.Changes)))
	if err != nil {
		t.Fatal(err)
	}
	if !derived.NodeChanged || derived.NetChanged || derived.Node.Version != 4 || derived.Node.Node.Operator.Name != "renamed" {
		t.Fatalf("the update gives the node %+v (changed %v, network changed %v), want it renamed at version 4", derived.Node, derived.NodeChanged, derived.NetChanged)
	}

	evicted := written
	evicted.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED
	eviction := apigen.Applied{Mutation: apigen.UpdateMutationOf(apigen.CoreEntityType_CORE_ENTITY_NODE, id, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &evicted}})}
	eviction.Metadata.Authorship.Version = 5
	if err := fold.Apply(3, []apigen.Applied{eviction}); err != nil {
		t.Fatal(err)
	}
	if held, err := NodeOf(fold.Tree(), id); err != nil || held != nil {
		t.Fatalf("the tree holds the entity of an evicted node: %+v, %v", held, err)
	}
}

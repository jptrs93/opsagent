package state_test

import (
	"context"
	"net/netip"
	"reflect"
	"testing"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	deploymentType         = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	instanceType           = apigen.CoreEntityType_CORE_ENTITY_INSTANCE
	instanceStatusType     = apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS
	nodeObservedStatusType = apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS
)

func lastBlockSeq(t testing.TB, store *state.Engine) int64 {
	t.Helper()
	return erru.Must(store.Queries().LastBlockSeq(context.Background()))
}

func mutationsOf(block *apigen.Block, typ apigen.CoreEntityType) []*apigen.Mutation {
	var out []*apigen.Mutation
	for m := range block.Mutations() {
		if m.Type() == typ {
			out = append(out, m)
		}
	}
	return out
}

func hasCore(block *apigen.Block) bool {
	return block.Has(deploymentType) || block.Has(instanceType)
}

func hasObserved(block *apigen.Block) bool {
	return block.Has(instanceStatusType) || block.Has(nodeObservedStatusType)
}

type eventOf struct {
	author apigen.Author
	types  []apigen.CoreEntityType
}

// statusWrite is the event of a write of the group of instance statuses by
// a node: n statuses in the reported stream.
func assertStatusWrite(t testing.TB, block *apigen.Block, node uint64, n int) {
	t.Helper()
	events := block.Reported.Value.Events
	if block.Core.Present || len(events) != 1 || len(events[0].Mutations) != n {
		t.Fatalf("block %d is not one reported event of %d mutations: %+v", block.BlockSeq, n, block)
	}
	header := apigen.NodeAuthor(node).Header(block.Time)
	header.OperationGroupID = apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES
	if !reflect.DeepEqual(events[0].Header, header) {
		t.Fatalf("the event of block %d has the header %+v, want %+v", block.BlockSeq, events[0].Header, header)
	}
}

func assertEvents(t testing.TB, block *apigen.Block, core, reported []eventOf) {
	t.Helper()
	at := block.Time
	for name, stream := range map[string]struct {
		got  apigen.Maybe[apigen.StreamBlock]
		want []eventOf
	}{"core": {block.Core, core}, "reported": {block.Reported, reported}} {
		events := stream.got.Value.Events
		if stream.got.Present != (len(stream.want) > 0) || len(events) != len(stream.want) {
			t.Fatalf("block %d holds %d %s events, want %d: %+v", block.BlockSeq, len(events), name, len(stream.want), block)
		}
		for i, want := range stream.want {
			var types []apigen.CoreEntityType
			for j := range events[i].Mutations {
				types = append(types, events[i].Mutations[j].Type())
			}
			// A reported event of these tests is a write of statuses by
			// the node that runs the instance.
			header := want.author.Header(at)
			if name == "reported" {
				header.OperationGroupID = apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES
			}
			if !reflect.DeepEqual(events[i].Header, header) || !reflect.DeepEqual(types, want.types) {
				t.Fatalf("%s event %d of block %d is %+v writing %v, want %+v writing %v at %d", name, i, block.BlockSeq, events[i].Header, types, want.author, want.types, at)
			}
		}
	}
}

func fingerprint(t testing.TB, store *state.Engine) []byte {
	t.Helper()
	out := []byte{byte(lastBlockSeq(t, store))}
	for _, entry := range statetest.Snapshot(t, store.Queries()) {
		out = append(out, statetest.EncodeEntry(entry)...)
	}
	return out
}

func liveEntity(t testing.TB, store *state.Engine, typ apigen.CoreEntityType, id uint64) *apigen.CoreEntity {
	t.Helper()
	entity := statetest.Live(t, store.Queries(), typ)[id]
	if entity == nil {
		t.Fatalf("bootstrap has no live %v %d", typ, id)
	}
	return entity
}

var testUnderlay = netip.MustParseAddr("10.0.0.1")

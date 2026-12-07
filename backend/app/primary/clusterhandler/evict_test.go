package clusterhandler

import (
	"context"
	"errors"
	"net/netip"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func acceptTestSecondary(t *testing.T, store *state.Engine, identifier string) *state.Node {
	t.Helper()
	return nodestest.Enroll(store, identifier, apigen.NodeReported{Identifier: identifier, UnderlayAddress: apigen.AddrOf(netip.MustParseAddr("10.0.0.2"))})
}

func TestEvictedNodeIsForbiddenAndItsSessionEnds(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	node := acceptTestSecondary(t, store, "secondary-id")
	handler := New(store, nil, nil, nil, network.Prefix{}, nil, nil, nil)
	peerCtx := context.WithValue(context.Background(), machineCtxKey{}, node.Identifier)
	if _, err := handler.requireInstancePredicate(peerCtx); err != nil {
		t.Fatalf("member predicate: %v", err)
	}

	watchCtx, stopWatch := context.WithCancel(context.Background())
	t.Cleanup(stopWatch)
	go handler.RunEvictionWatch(watchCtx)
	sessCtx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	sess := newSession(sessCtx, cancel, node.ID, node.Identifier, instancePredicateForNode(node.ID), store, &sessionNetMapProvider{})
	handler.registerSession(node.ID, node.Identifier, sess)
	time.Sleep(50 * time.Millisecond)

	if _, err := statetest.EvictNode(store, store.Self(), node.ID); err != nil {
		t.Fatalf("the eviction: %v", err)
	}
	select {
	case msg := <-sess.outbox:
		if !msg.Evicted.Present || !msg.Evicted.Value {
			t.Fatalf("session frame = %+v, want evicted", msg)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("evicted node's session never received the evicted frame")
	}
	if _, err := handler.requireInstancePredicate(peerCtx); !errors.Is(err, clusterForbiddenErr) {
		t.Fatalf("evicted predicate: got %v, want clusterForbiddenErr", err)
	}
	if !nodes.IsEvictedIdentifier(store.Queries(), node.Identifier) {
		t.Fatal("identifier should classify as evicted for the connect rejection")
	}
}

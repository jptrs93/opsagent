package clusterhandler

import (
	"context"
	"path/filepath"
	"sync"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

type sessionNetMapProvider struct {
	blockSeq int64

	mu        sync.Mutex
	applied   map[uint64]int64
	forgotten []uint64
}

func (p *sessionNetMapProvider) Subscribe(nodeID uint64) (apigen.NodeProjection, <-chan *apigen.NodeProjection, func(), error) {
	return apigen.NodeProjection{BlockSeq: p.blockSeq}, make(chan *apigen.NodeProjection), func() {}, nil
}

func (p *sessionNetMapProvider) RecordApplied(nodeID uint64, appliedBlockSeq int64) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.applied == nil {
		p.applied = make(map[uint64]int64)
	}
	p.applied[nodeID] = appliedBlockSeq
}

func (p *sessionNetMapProvider) ForgetNode(nodeID uint64) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.forgotten = append(p.forgotten, nodeID)
}

func (p *sessionNetMapProvider) appliedFor(nodeID uint64) (int64, bool) {
	p.mu.Lock()
	defer p.mu.Unlock()
	blockSeq, ok := p.applied[nodeID]
	return blockSeq, ok
}

// TestSessionRecordsOnlyCleanNetMapApplies covers the barrier's input: a secondary
// that reports a reconciliation error still holds whatever its kernel had
// before, so counting it as caught up would retire a placement it can still be
// routing to.
func TestSessionRecordsOnlyCleanNetMapApplies(t *testing.T) {
	provider := &sessionNetMapProvider{blockSeq: 1}
	session := &Session{NodeID: 7, projection: provider, barrier: provider}

	session.handleIncoming(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(apigen.NetMapStatus{AppliedBlockSeq: 4})})
	if applied, ok := provider.appliedFor(7); !ok || applied != 4 {
		t.Fatalf("clean apply recorded %d (present=%v), want 4", applied, ok)
	}

	session.handleIncoming(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(apigen.NetMapStatus{
		AppliedBlockSeq: 9, ReconciliationError: "installing remote route: no such device",
	})})
	if applied, _ := provider.appliedFor(7); applied != 4 {
		t.Fatalf("failed apply recorded %d, want the previous clean value 4", applied)
	}
}

func TestSessionReconnectSendsLatestSnapshot(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	provider := &sessionNetMapProvider{blockSeq: 1}

	if first := initialSessionSnapshot(t, store, provider); first.BlockSeq != 1 {
		t.Fatalf("first session snapshot = %+v", first)
	}
	provider.blockSeq = 3
	if second := initialSessionSnapshot(t, store, provider); second.BlockSeq != 3 {
		t.Fatalf("reconnected session snapshot = %+v", second)
	}
}

func initialSessionSnapshot(t *testing.T, store *state.Engine, provider nodeProjectionProvider) *apigen.NodeProjection {
	t.Helper()
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	session := newSession(ctx, cancel, 7, "secondary", nil, store, provider)
	reqs := func(yield func(*apigen.MsgToPrimary, error) bool) {
		<-ctx.Done()
	}
	var got *apigen.NodeProjection
	session.run(reqs, func(msg *apigen.MsgToSecondary, err error) bool {
		if err != nil {
			t.Fatal(err)
		}
		if msg.NodeSnapshot.Present {
			got = &msg.NodeSnapshot.Value
		}
		return !msg.NodeSnapshot.Present
	})
	if got == nil {
		t.Fatal("session did not send a snapshot")
	}
	return got
}

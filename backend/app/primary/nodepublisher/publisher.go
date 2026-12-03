// Package nodepublisher sends each node its projection: its pruned
// projection tree and its ACME subset. The projection tree lives in the state
// package and is edited by the mutations of a block. The publisher receives
// each block with what it changed in the tree, and hands every connected
// session of a node the block reached one NodeProjection.
package nodepublisher

import (
	"bytes"
	"context"
	"fmt"
	"log/slog"
	"slices"
	"sync"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// queueSize bounds a subscriber's pending updates. A session that cannot
// drain this many blocks is dropped and reconnects to a fresh snapshot.
const queueSize = 256

type subscriber struct {
	nodeID uint64
	ch     chan *apigen.NodeProjection
}

type blockWaiter struct {
	blockSeq int64
	ch       chan struct{}
}

// Publisher takes the store's write lock before its own. Every method that
// reads the tree outside the handling of a block goes through store.View.
type Publisher struct {
	store *state.Engine

	mu          sync.Mutex
	applied     int64
	waiters     []blockWaiter
	subscribers map[*subscriber]struct{}
	watchers    []*nodeWatcher
	closed      bool
	unsubscribe func()

	diagnostics     *apigen.IngressDiagnosticList
	diagnosticsSubs map[chan *apigen.IngressDiagnosticList]struct{}
}

type outputs struct {
	blockSeq int64
	frames   map[uint64]*apigen.ProjectionFrame
}

func New(store *state.Engine) (*Publisher, error) {
	p := &Publisher{
		store:           store,
		subscribers:     make(map[*subscriber]struct{}),
		diagnostics:     &apigen.IngressDiagnosticList{Items: []apigen.IngressDiagnostic{}},
		diagnosticsSubs: make(map[chan *apigen.IngressDiagnosticList]struct{}),
	}
	if err := p.seed(); err != nil {
		return nil, err
	}
	return p, nil
}

// seed reads the tree under the write lock and registers the block handler
// behind that read, so the first handled block is the first one after it.
func (p *Publisher) seed() error {
	_, _, unsubscribe := state.Subscribe(p.store, func() struct{} {
		p.mu.Lock()
		defer p.mu.Unlock()
		p.applied = p.store.LastBlockSeq()
		p.publishDiagnosticsLocked(p.store.Projection().Diagnostics())
		p.wakeWaitersLocked()
		return struct{}{}
	}, func(c *state.Commit) (struct{}, bool) {
		p.handle(c)
		return struct{}{}, false
	})
	p.mu.Lock()
	p.unsubscribe = unsubscribe
	p.mu.Unlock()
	return nil
}

// handle runs inside the store's write lock, once the block is on disk.
func (p *Publisher) handle(c *state.Commit) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.closed {
		return
	}
	p.enqueueLocked(p.applyLocked(c))
	p.wakeWaitersLocked()
}

func (p *Publisher) applyLocked(c *state.Commit) outputs {
	fold := p.store.Projection()
	blockSeq, changes := c.Block.BlockSeq, c.Projection
	p.applied = blockSeq
	out := outputs{blockSeq: blockSeq, frames: make(map[uint64]*apigen.ProjectionFrame)}
	if len(changes.Nodes) == 0 {
		return out
	}
	for _, nodeID := range changes.Nodes {
		if !fold.IsMember(nodeID) {
			continue
		}
		delta := changes.Deltas[nodeID]
		if delta == nil {
			continue
		}
		if delta.Snapshot {
			out.frames[nodeID] = p.snapshotFrame(fold, nodeID, blockSeq)
			continue
		}
		frame, err := projection.Update(fold.Tree(), fold.Scope(nodeID), blockSeq, delta.Changes)
		if err != nil {
			panic(fmt.Sprintf("pruning the projection tree for node %d: %v", nodeID, err))
		}
		out.frames[nodeID] = frame
	}
	p.publishDiagnosticsLocked(fold.Diagnostics())
	return out
}

func (p *Publisher) snapshotFrame(fold *projection.Fold, nodeID uint64, blockSeq int64) *apigen.ProjectionFrame {
	frame, err := projection.Snapshot(fold.Tree(), fold.Scope(nodeID), blockSeq)
	if err != nil {
		panic(fmt.Sprintf("pruning the projection tree for node %d: %v", nodeID, err))
	}
	frame.StatusWatermarks = fold.Watermarks(nodeID)
	return frame
}

func (p *Publisher) enqueueLocked(out outputs) {
	updates := make(map[uint64]*apigen.NodeProjection)
	updateOf := func(nodeID uint64) *apigen.NodeProjection {
		update, built := updates[nodeID]
		if !built {
			update = p.updateFor(out, nodeID)
			updates[nodeID] = update
		}
		return update
	}
	for _, w := range p.watchers {
		if frame := out.frames[w.nodeID]; frame != nil {
			w.apply(frame)
		}
	}
	for sub := range p.subscribers {
		update := updateOf(sub.nodeID)
		if update == nil {
			continue
		}
		select {
		case sub.ch <- update:
		default:
			slog.ErrorContext(context.Background(), fmt.Sprintf("node %d session queue overflowed; dropping it so the secondary reconnects", sub.nodeID))
			close(sub.ch)
			delete(p.subscribers, sub)
		}
	}
}

func (p *Publisher) updateFor(out outputs, nodeID uint64) *apigen.NodeProjection {
	f := out.frames[nodeID]
	if f == nil {
		return nil
	}
	return &apigen.NodeProjection{BlockSeq: out.blockSeq, Tree: apigen.Some(*f)}
}

func (p *Publisher) snapshotLocked(nodeID uint64) (apigen.NodeProjection, error) {
	fold := p.store.Projection()
	if !fold.IsMember(nodeID) {
		return apigen.NodeProjection{}, fmt.Errorf("node %d is not a cluster member", nodeID)
	}
	return apigen.NodeProjection{
		BlockSeq: p.applied,
		Tree:     apigen.Some(*p.snapshotFrame(fold, nodeID, p.applied)),
	}, nil
}

// view runs read under the store's write lock and then the publisher's.
func (p *Publisher) view(read func()) {
	p.store.View(func() {
		p.mu.Lock()
		defer p.mu.Unlock()
		read()
	})
}

// Subscribe returns the node's projection at the applied block and a queue of
// every update after it, with no gap. The queue closes when it overflows; the
// subscriber then subscribes again for a fresh snapshot.
func (p *Publisher) Subscribe(nodeID uint64) (apigen.NodeProjection, <-chan *apigen.NodeProjection, func(), error) {
	var snapshot apigen.NodeProjection
	var sub *subscriber
	var err error
	p.view(func() {
		if snapshot, err = p.snapshotLocked(nodeID); err != nil {
			return
		}
		sub = &subscriber{nodeID: nodeID, ch: make(chan *apigen.NodeProjection, queueSize)}
		if p.closed {
			close(sub.ch)
		} else {
			p.subscribers[sub] = struct{}{}
		}
	})
	if err != nil {
		return apigen.NodeProjection{}, nil, func() {}, err
	}
	var once sync.Once
	return snapshot, sub.ch, func() {
		once.Do(func() {
			p.mu.Lock()
			defer p.mu.Unlock()
			if _, ok := p.subscribers[sub]; ok {
				delete(p.subscribers, sub)
				close(sub.ch)
			}
		})
	}, nil
}

func (p *Publisher) SnapshotForNode(nodeID uint64) (snapshot apigen.NodeProjection, err error) {
	p.view(func() { snapshot, err = p.snapshotLocked(nodeID) })
	return snapshot, err
}

func (p *Publisher) AppliedBlockSeq() int64 {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.applied
}

func (p *Publisher) WaitForBlock(ctx context.Context, blockSeq int64) error {
	p.mu.Lock()
	if p.applied >= blockSeq {
		p.mu.Unlock()
		return nil
	}
	waiter := blockWaiter{blockSeq: blockSeq, ch: make(chan struct{})}
	p.waiters = append(p.waiters, waiter)
	p.mu.Unlock()
	select {
	case <-waiter.ch:
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (p *Publisher) wakeWaitersLocked() {
	p.waiters = slices.DeleteFunc(p.waiters, func(w blockWaiter) bool {
		if w.blockSeq <= p.applied {
			close(w.ch)
			return true
		}
		return false
	})
}

func (p *Publisher) Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "NodePublisher")
	defer p.Close()
	<-ctx.Done()
}

func (p *Publisher) Close() {
	p.mu.Lock()
	if p.closed {
		p.mu.Unlock()
		return
	}
	p.closed = true
	p.mu.Unlock()
	p.unsubscribe()
	p.mu.Lock()
	defer p.mu.Unlock()
	for sub := range p.subscribers {
		close(sub.ch)
	}
	p.subscribers = make(map[*subscriber]struct{})
}

func (p *Publisher) Diagnostics() *apigen.IngressDiagnosticList {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.diagnostics
}

func (p *Publisher) DiagnosticsSnapshotAndSubscribe() (*apigen.IngressDiagnosticList, <-chan *apigen.IngressDiagnosticList, func()) {
	p.mu.Lock()
	defer p.mu.Unlock()
	ch := make(chan *apigen.IngressDiagnosticList, 1)
	p.diagnosticsSubs[ch] = struct{}{}
	var once sync.Once
	return p.diagnostics, ch, func() {
		once.Do(func() {
			p.mu.Lock()
			delete(p.diagnosticsSubs, ch)
			p.mu.Unlock()
		})
	}
}

func (p *Publisher) publishDiagnosticsLocked(next *apigen.IngressDiagnosticList) {
	if bytes.Equal(p.diagnostics.Encode(), next.Encode()) {
		return
	}
	p.diagnostics = next
	for ch := range p.diagnosticsSubs {
		publishLatest(ch, next)
	}
}

func publishLatest[T any](ch chan T, next T) {
	select {
	case ch <- next:
	default:
		select {
		case <-ch:
		default:
		}
		select {
		case ch <- next:
		default:
		}
	}
}

// SnapshotAndSubscribeNet gives the network of a member node's projection and
// then the network after every frame that changes it. A projection whose
// network cannot be read is logged and gives nothing.
func (p *Publisher) SnapshotAndSubscribeNet(nodeID uint64) (*projection.Net, <-chan *projection.Net, func()) {
	out := make(chan *projection.Net, 1)
	ctx, cancel := context.WithCancel(context.Background())
	follow := func(follower *projection.Follower, update *apigen.NodeProjection) *projection.Net {
		if !update.Tree.Present {
			return nil
		}
		derived, err := follower.Apply(&update.Tree.Value)
		if err != nil {
			panic(fmt.Sprintf("following the projection of node %d: %v", nodeID, err))
		}
		if !derived.NetChanged {
			return nil
		}
		net, err := follower.Net()
		if err != nil {
			slog.ErrorContext(ctx, fmt.Sprintf("reading the network of the projection of node %d failed blockSeq=%d", nodeID, derived.BlockSeq), "err", err)
			return nil
		}
		return net
	}
	snapshot, updates, unsubscribe := p.subscribeMember(nodeID)
	follower := projection.NewFollower(nodeID)
	initial := follow(follower, &snapshot)
	go func() {
		defer func() { unsubscribe() }()
		for {
			select {
			case <-ctx.Done():
				return
			case update, ok := <-updates:
				if !ok {
					if p.isClosed() {
						return
					}
					var next apigen.NodeProjection
					next, updates, unsubscribe = p.subscribeMember(nodeID)
					follower = projection.NewFollower(nodeID)
					if net := follow(follower, &next); net != nil {
						publishLatest(out, net)
					}
					continue
				}
				if m := follow(follower, update); m != nil {
					publishLatest(out, m)
				}
			}
		}
	}()
	return initial, out, cancel
}

func (p *Publisher) subscribeMember(nodeID uint64) (apigen.NodeProjection, <-chan *apigen.NodeProjection, func()) {
	snapshot, updates, unsubscribe, err := p.Subscribe(nodeID)
	if err != nil {
		panic(err)
	}
	return snapshot, updates, unsubscribe
}

func (p *Publisher) isClosed() bool {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.closed
}

// Package nodepublisher sends each node its projection: its pruned
// projection tree and its ACME subset. The projection tree lives in the state
// package and is edited by the mutations of a commit. After a commit the
// publisher takes the dirty set, and hands every connected session of a node
// the commit reached one NodeProjection.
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
	"github.com/jptrs93/opsagent/backend/lib/acmestate"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// queueSize bounds a subscriber's pending updates. A session that cannot
// drain this many commits is dropped and reconnects to a fresh snapshot.
const queueSize = 256

type subscriber struct {
	nodeID uint64
	ch     chan *apigen.NodeProjection
}

type acmeEntry struct {
	state apigen.AcmeState
	hash  string
}

type seqWaiter struct {
	seq int64
	ch  chan struct{}
}

// Publisher takes the store's write lock before its own. Every method that
// reads the tree outside a commit goes through store.View.
type Publisher struct {
	store      *state.Service
	acmeHolder *acmestate.Holder

	mu                  sync.Mutex
	nodeRouteChangedSeq map[uint64]int64
	appliedSeq          int64
	waiters             []seqWaiter
	subscribers         map[*subscriber]struct{}
	watchers            []*nodeWatcher
	closed              bool
	unsubscribe         func()

	acme       *apigen.AcmeState
	acmeByNode map[uint64]*acmeEntry

	diagnostics     *apigen.IngressDiagnosticList
	diagnosticsSubs map[chan *apigen.IngressDiagnosticList]struct{}

	// Acknowledgement state is kept under its own lock so recording a secondary's
	// applied sequence never contends with folding a commit.
	ackMu      sync.Mutex
	applied    map[uint64]int64
	ackUpdates chan struct{}
}

type outputs struct {
	seq    int64
	acme   map[uint64]*apigen.AcmeState
	frames map[uint64]*apigen.ProjectionFrame
}

func New(store *state.Service, acme *acmestate.Holder) (*Publisher, error) {
	p := &Publisher{
		store:               store,
		acmeHolder:          acme,
		nodeRouteChangedSeq: make(map[uint64]int64),
		subscribers:         make(map[*subscriber]struct{}),
		acmeByNode:          make(map[uint64]*acmeEntry),
		diagnostics:         &apigen.IngressDiagnosticList{Items: []apigen.IngressDiagnostic{}},
		diagnosticsSubs:     make(map[chan *apigen.IngressDiagnosticList]struct{}),
		applied:             make(map[uint64]int64),
		ackUpdates:          make(chan struct{}, 1),
	}
	p.acme = acme.Get()
	if err := p.seed(); err != nil {
		return nil, err
	}
	return p, nil
}

// seed reads the tree under the write lock and registers the commit handler
// behind that read, so the first handled commit is the first one after it.
func (p *Publisher) seed() error {
	var seedErr error
	_, _, unsubscribe := state.Subscribe(p.store, func() struct{} {
		p.mu.Lock()
		defer p.mu.Unlock()
		seedErr = p.seedLocked()
		return struct{}{}
	}, func(u state.WriteUpdate) (struct{}, bool) {
		p.handle(u)
		return struct{}{}, false
	})
	if seedErr != nil {
		unsubscribe()
		return seedErr
	}
	p.mu.Lock()
	p.unsubscribe = unsubscribe
	p.mu.Unlock()
	return nil
}

func (p *Publisher) seedLocked() error {
	seq, err := p.store.Queries().GetGlobalSeq(context.Background())
	if err != nil {
		return fmt.Errorf("seeding node projection: %w", err)
	}
	fold := p.store.Projection()
	fold.Take()
	p.appliedSeq = seq
	p.nodeRouteChangedSeq = make(map[uint64]int64)
	p.acmeByNode = make(map[uint64]*acmeEntry)
	for _, nodeID := range fold.Members() {
		p.nodeRouteChangedSeq[nodeID] = seq
	}
	p.publishDiagnosticsLocked(fold.Diagnostics())
	p.refreshAcmeLocked(nil)
	p.wakeWaitersLocked()
	return nil
}

// handle runs inside the store's write lock, after the commit.
func (p *Publisher) handle(u state.WriteUpdate) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.closed {
		return
	}
	p.enqueueLocked(p.applyLocked(&u))
	p.wakeWaitersLocked()
}

func (p *Publisher) applyLocked(u *state.WriteUpdate) outputs {
	fold := p.store.Projection()
	changes := fold.Take()
	p.appliedSeq = u.Seq
	out := outputs{seq: u.Seq, frames: make(map[uint64]*apigen.ProjectionFrame)}
	if len(changes.Nodes) == 0 {
		return out
	}
	var members []uint64
	for _, nodeID := range changes.Nodes {
		if !fold.IsMember(nodeID) {
			delete(p.nodeRouteChangedSeq, nodeID)
			delete(p.acmeByNode, nodeID)
			continue
		}
		members = append(members, nodeID)
		delta := changes.Deltas[nodeID]
		if delta == nil {
			continue
		}
		if _, known := p.nodeRouteChangedSeq[nodeID]; !known || projection.NodeRouteChanged(delta) {
			p.nodeRouteChangedSeq[nodeID] = u.Seq
		}
		if delta.Snapshot {
			out.frames[nodeID] = p.snapshotFrame(fold, nodeID, u.Seq)
			continue
		}
		frame, err := projection.Update(fold.Tree(), fold.Scope(nodeID), u.Seq, delta.Changes)
		if err != nil {
			panic(fmt.Sprintf("pruning the projection tree for node %d: %v", nodeID, err))
		}
		out.frames[nodeID] = frame
	}
	p.publishDiagnosticsLocked(fold.Diagnostics())
	if len(members) > 0 {
		out.acme = p.refreshAcmeLocked(members)
	}
	notifyAck(p.ackUpdates)
	return out
}

func (p *Publisher) snapshotFrame(fold *projection.Fold, nodeID uint64, seq int64) *apigen.ProjectionFrame {
	frame, err := projection.Snapshot(fold.Tree(), fold.Scope(nodeID), seq)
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
	update := &apigen.NodeProjection{Seq: out.seq}
	if a := out.acme[nodeID]; a != nil {
		update.Acme = apigen.Some(*a)
	}
	if f := out.frames[nodeID]; f != nil {
		update.Tree = apigen.Some(*f)
	}
	if !update.Acme.Present && !update.Tree.Present {
		return nil
	}
	return update
}

func (p *Publisher) snapshotLocked(nodeID uint64) (apigen.NodeProjection, error) {
	fold := p.store.Projection()
	if !fold.IsMember(nodeID) {
		return apigen.NodeProjection{}, fmt.Errorf("node %d is not a cluster member", nodeID)
	}
	return apigen.NodeProjection{
		Seq:  p.appliedSeq,
		Acme: apigen.Some(p.acmeByNode[nodeID].state),
		Tree: apigen.Some(*p.snapshotFrame(fold, nodeID, p.appliedSeq)),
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

// Subscribe returns the node's projection at the applied seq and a queue of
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

func (p *Publisher) AppliedSeq() int64 {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.appliedSeq
}

func (p *Publisher) WaitForSeq(ctx context.Context, seq int64) error {
	p.mu.Lock()
	if p.appliedSeq >= seq {
		p.mu.Unlock()
		return nil
	}
	waiter := seqWaiter{seq: seq, ch: make(chan struct{})}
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
	p.waiters = slices.DeleteFunc(p.waiters, func(w seqWaiter) bool {
		if w.seq <= p.appliedSeq {
			close(w.ch)
			return true
		}
		return false
	})
}

func (p *Publisher) Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "NodePublisher")
	defer p.Close()
	current, updates, unsubscribe := p.acmeHolder.SnapshotAndSubscribe()
	defer unsubscribe()
	if current != nil {
		p.SetAcme(current)
	}
	for {
		select {
		case <-ctx.Done():
			return
		case next := <-updates:
			p.SetAcme(next)
		}
	}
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
			slog.ErrorContext(ctx, fmt.Sprintf("reading the network of the projection of node %d failed seq=%d", nodeID, derived.Seq), "err", err)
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

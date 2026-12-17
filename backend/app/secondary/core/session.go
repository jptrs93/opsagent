package core

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/enrollment"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/util/version"
)

type outbox struct {
	ch  chan *apigen.MsgToPrimary
	ctx context.Context

	writeMu  sync.Mutex
	writeSeq uint64
	answers  map[uint64]chan<- *apigen.NodeWriteReply
}

func (o *outbox) Send(msg *apigen.MsgToPrimary) bool {
	select {
	case o.ch <- msg:
		return true
	case <-o.ctx.Done():
		return false
	}
}

var errSessionEnded = errors.New("the session with the primary ended")

// stateWrite states a write over the session and returns its number. The
// writes of a session share one numbering, whoever states them, and the
// primary answers each with its number. The reply is handed to answer when
// one is given.
func (o *outbox) stateWrite(write apigen.WriteRequest, answer chan<- *apigen.NodeWriteReply) (uint64, bool) {
	o.writeMu.Lock()
	o.writeSeq++
	seq := o.writeSeq
	if answer != nil {
		if o.answers == nil {
			o.answers = make(map[uint64]chan<- *apigen.NodeWriteReply)
		}
		o.answers[seq] = answer
	}
	o.writeMu.Unlock()
	return seq, o.Send(&apigen.MsgToPrimary{Write: apigen.Some(apigen.NodeWrite{Seq: seq, Write: write})})
}

// answered hands the reply of a write to the one that waits for it, and
// reports whether one does.
func (o *outbox) answered(reply *apigen.NodeWriteReply) bool {
	o.writeMu.Lock()
	answer, ok := o.answers[reply.Seq]
	delete(o.answers, reply.Seq)
	o.writeMu.Unlock()
	if ok {
		answer <- reply
	}
	return ok
}

// Write states a write and waits for its answer: the refusal of a write the
// primary refused, and nil for a write it made. A write whose session ends
// before the answer may have been made.
func (o *outbox) Write(ctx context.Context, write *apigen.WriteRequest) (*apigen.OperationError, error) {
	_, refused, err := o.Create(ctx, write)
	return refused, err
}

// Create is Write for a write that creates entities: it also returns the id
// the primary gave the entity of each mutation.
func (o *outbox) Create(ctx context.Context, write *apigen.WriteRequest) ([]uint64, *apigen.OperationError, error) {
	answer := make(chan *apigen.NodeWriteReply, 1)
	if _, ok := o.stateWrite(*write, answer); !ok {
		return nil, nil, errSessionEnded
	}
	select {
	case reply := <-answer:
		if reply.Refused.Present {
			return nil, &reply.Refused.Value, nil
		}
		return reply.EntityIds, nil, nil
	case <-ctx.Done():
		return nil, nil, ctx.Err()
	case <-o.ctx.Done():
		return nil, nil, errSessionEnded
	}
}

// SessionWrites states a write of the node over the session with the
// primary that is open. A node with no session states none.
type SessionWrites struct {
	mu  sync.Mutex
	out *outbox
}

func (s *SessionWrites) set(out *outbox) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.out = out
}

var errNoSession = errors.New("no session with the primary is open")

func (s *SessionWrites) Write(ctx context.Context, write *apigen.WriteRequest) (*apigen.OperationError, error) {
	_, refused, err := s.Create(ctx, write)
	return refused, err
}

func (s *SessionWrites) Create(ctx context.Context, write *apigen.WriteRequest) ([]uint64, *apigen.OperationError, error) {
	s.mu.Lock()
	out := s.out
	s.mu.Unlock()
	if out == nil {
		return nil, nil, errNoSession
	}
	return out.Create(ctx, write)
}

func (c *Core) runPrimaryConnLoop(ctx context.Context) {
	ctx = logu.AddTag(ctx, "ClusterSession")
	capi := apigen.NewOpsagentClusterV1Capi(c.url, apigen.WithOpsagentClusterV1CapiHTTPClient(c.client))
	backoff := time.Second
	const maxBackoff = 30 * time.Second
	for ctx.Err() == nil {
		connectedAt := time.Now()
		err := c.runSession(ctx, capi)
		c.reconciler.Apply(apigen.DesiredState{SessionEnded: true})
		if ctx.Err() != nil {
			return
		}
		if errors.Is(err, errEvicted) || enrollment.Evicted(err) {
			c.evict(ctx)
			return
		}
		if time.Since(connectedAt) > maxBackoff {
			// A long-lived session that just dropped: reset backoff so a
			// transient blip reconnects promptly.
			backoff = time.Second
		}
		slog.WarnContext(ctx, fmt.Sprintf("secondary disconnected from primary; reconnecting addr=%s connected_for=%s retry_in=%s",
			c.url, time.Since(connectedAt).Round(time.Second), backoff), "err", err)
		select {
		case <-ctx.Done():
			return
		case <-time.After(backoff):
		}
		backoff = min(2*backoff, maxBackoff)
	}
}

type logStreamTracker struct {
	mu      sync.Mutex
	streams map[string]context.CancelFunc
}

func newLogStreamTracker() *logStreamTracker {
	return &logStreamTracker{streams: make(map[string]context.CancelFunc)}
}

func (t *logStreamTracker) start(parent context.Context, requestID string) context.Context {
	ctx, cancel := context.WithCancel(parent)
	t.mu.Lock()
	t.streams[requestID] = cancel
	t.mu.Unlock()
	return ctx
}

func (t *logStreamTracker) stop(requestID string) {
	t.mu.Lock()
	cancel, ok := t.streams[requestID]
	if ok {
		delete(t.streams, requestID)
	}
	t.mu.Unlock()
	if ok {
		cancel()
	}
}

func (t *logStreamTracker) remove(requestID string) {
	t.mu.Lock()
	delete(t.streams, requestID)
	t.mu.Unlock()
}

// session is one connection to the primary. Its follower starts empty, so
// the first frame of a session is a snapshot.
type session struct {
	core     *Core
	out      *outbox
	follower *projection.Follower
	statuses *statusSender
	node     *nodeStatusSender
	reporter *reporter
	tracker  *logStreamTracker
	err      error
}

// hello is the protocol of the node, its release and the signing key of a
// worker.
func (c *Core) hello() *apigen.MsgToPrimary {
	hello := apigen.ClusterHello{
		ClusterProtocolVersion: apigen.ClusterProtocolVersion,
		OpendeployVersion:      version.Version,
	}
	if c.signingPublicKey != nil {
		hello.SigningPublicKey = apigen.Some(c.signingPublicKey)
	}
	return &apigen.MsgToPrimary{ClusterHello: apigen.Some(hello)}
}

func (c *Core) currentFacts() apigen.NodeFacts {
	c.sessMu.Lock()
	defer c.sessMu.Unlock()
	return c.facts
}

func (c *Core) currentNodeStatus() *apigen.NodeReportedStatus {
	c.sessMu.Lock()
	defer c.sessMu.Unlock()
	return c.nodeStatus
}

// openSession is a session over out. Its follower starts empty.
func (c *Core) openSession(out *outbox) *session {
	sess := &session{core: c, out: out, follower: projection.NewFollower(c.nodeID), reporter: &reporter{out: out, facts: c.currentFacts}, tracker: newLogStreamTracker()}
	sess.statuses = newStatusSender(out, c.store)
	sess.node = &nodeStatusSender{out: out, nodeID: c.nodeID, status: c.currentNodeStatus, store: c.store}
	return sess
}

func (c *Core) runSession(ctx context.Context, capi *apigen.OpsagentClusterV1Capi) error {
	c.sessMu.Lock()
	resolved := c.facts.UnderlayAddress.Present
	c.sessMu.Unlock()
	if !resolved {
		return fmt.Errorf("the underlay address of the node has not resolved")
	}
	sessCtx, cancel := context.WithCancel(ctx)
	defer cancel()
	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 64), ctx: sessCtx}
	sess := c.openSession(out)

	// Until the primary confirms the protocol, only the hello may leave
	// this node. An upgraded secondary can reconnect to the old primary.
	out.ch <- c.hello()

	// reqs drains the outbox into the request stream until teardown. The
	// closure is assignable to iter.Seq2[*MsgToPrimary, error].
	reqs := func(yield func(*apigen.MsgToPrimary, error) bool) {
		for {
			select {
			case <-sessCtx.Done():
				return
			case msg := <-out.ch:
				if !yield(msg, nil) {
					return
				}
			}
		}
	}

	connected := false
	protocolConfirmed := false
	var sessErr error
	for msg, err := range capi.PostV1ClusterConnect(sessCtx, reqs) {
		if err != nil {
			sessErr = err
			break
		}
		if !protocolConfirmed {
			if msg.ClusterProtocolVersion != apigen.ClusterProtocolVersion {
				return fmt.Errorf("cluster protocol mismatch: primary sent %d, secondary requires %d", msg.ClusterProtocolVersion, apigen.ClusterProtocolVersion)
			}
			protocolConfirmed = true
			c.sessMu.Lock()
			if c.netStatus != nil {
				out.ch <- &apigen.MsgToPrimary{NetMapStatus: apigen.Some(*c.netStatus)}
			}
			c.sess = sess
			c.sessMu.Unlock()
			defer func() {
				c.sessMu.Lock()
				c.sess = nil
				c.sessMu.Unlock()
			}()
			c.writes.set(out)
			defer c.writes.set(nil)
			go c.statusPushLoop(sessCtx, sess.statuses)
			continue
		}
		if !connected {
			connected = true
			slog.InfoContext(sessCtx, fmt.Sprintf("node connected to primary %s", capi.BaseURL))
		}
		if msg.Evicted.Present && msg.Evicted.Value {
			return errEvicted
		}
		sess.dispatch(sessCtx, msg)
		if sess.err != nil {
			return sess.err
		}
	}
	return sessErr
}

func (s *session) dispatch(ctx context.Context, msg *apigen.MsgToSecondary) {
	msgType := "heartbeat"
	switch {
	case msg.NodeSnapshot.Present:
		msgType = "node_snapshot"
	case msg.NodeUpdate.Present:
		msgType = "node_update"
	case msg.DeploymentLogRequest.Present:
		msgType = "deployment_log_request"
	case msg.LogQueryRequest.Present:
		msgType = "log_query_request"
	case msg.MetricsQueryRequest.Present:
		msgType = "metrics_query_request"
	case msg.MetricsLatestRequest.Present:
		msgType = "metrics_latest_request"
	case msg.NodeMetricsQueryRequest.Present:
		msgType = "node_metrics_query_request"
	case msg.NodeMetricsLatestRequest.Present:
		msgType = "node_metrics_latest_request"
	case msg.StopLogRequestID.Present:
		msgType = "stop_log_request"
	case msg.NixStoreResets.Present:
		msgType = "nix_store_resets"
	case msg.Api.Present:
		msgType = "api"
	case msg.WriteReply.Present:
		msgType = "write_reply"
	}
	slog.InfoContext(ctx, fmt.Sprintf("received message from primary type=%s", msgType))

	out := s.out
	switch {
	case msg.NodeSnapshot.Present:
		s.err = s.applyProjection(ctx, &msg.NodeSnapshot.Value)
	case msg.NodeUpdate.Present:
		s.err = s.applyProjection(ctx, &msg.NodeUpdate.Value)
	case msg.WriteReply.Present:
		reply := &msg.WriteReply.Value
		if out.answered(reply) {
			break
		}
		if ours, err := s.node.answered(reply); ours {
			s.err = err
			break
		}
		s.err = s.statuses.answered(reply)
	case msg.Api.Present:
		s.core.sessions.setAPI(msg.Api.Value)
	case msg.NixStoreResets.Present:
		s.core.reconciler.Apply(apigen.DesiredState{NixStoreResets: msg.NixStoreResets.Value.Items})
	case msg.StopLogRequestID.Present:
		s.tracker.stop(msg.StopLogRequestID.Value)
	case msg.DeploymentLogRequest.Present:
		req := msg.DeploymentLogRequest.Value
		streamCtx := s.tracker.start(ctx, req.RequestID)
		go func() {
			defer s.tracker.remove(req.RequestID)
			streamPrepareOutput(streamCtx, out, s.core.viewOf, &req)
		}()
	case msg.LogQueryRequest.Present:
		req := msg.LogQueryRequest.Value
		queryCtx := s.tracker.start(ctx, req.RequestID)
		go func() {
			defer s.tracker.remove(req.RequestID)
			runLogQuery(queryCtx, out, s.core.logs, &req)
		}()
	case msg.MetricsQueryRequest.Present:
		req := msg.MetricsQueryRequest.Value
		queryCtx := s.tracker.start(ctx, req.RequestID)
		go func() {
			defer s.tracker.remove(req.RequestID)
			runMetricsQuery(queryCtx, out, &req)
		}()
	case msg.MetricsLatestRequest.Present:
		runMetricsLatest(ctx, out, &msg.MetricsLatestRequest.Value)
	case msg.NodeMetricsQueryRequest.Present:
		req := msg.NodeMetricsQueryRequest.Value
		queryCtx := s.tracker.start(ctx, req.RequestID)
		go func() {
			defer s.tracker.remove(req.RequestID)
			runNodeMetricsQuery(queryCtx, out, &req)
		}()
	case msg.NodeMetricsLatestRequest.Present:
		runNodeMetricsLatest(out, &msg.NodeMetricsLatestRequest.Value)
	}
}

// applyProjection follows a frame of the primary and hands the reconciler
// what it derives. A frame the node cannot follow ends the session, and the
// next session starts from a snapshot.
func (s *session) applyProjection(ctx context.Context, p *apigen.NodeProjection) error {
	if !p.Tree.Present {
		return fmt.Errorf("node projection from the primary at block %d has no tree", p.BlockSeq)
	}
	derived, err := s.follower.Apply(&p.Tree.Value)
	if err != nil {
		return fmt.Errorf("projection tree from the primary at block %d refused: %w", p.BlockSeq, err)
	}
	tree, err := s.follower.Stored(false)
	if err != nil {
		return err
	}
	if err := s.core.applyFrame(ctx, s, s.follower, derived, tree); err != nil {
		return err
	}
	if derived.Snapshot {
		s.statuses.snapshot(derived.Instances)
		s.node.snapshot(derived.NodeStatusVersion)
	}
	if derived.NodeChanged {
		s.reporter.projected(derived.Node)
	}
	return nil
}

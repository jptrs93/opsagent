package secondary

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"net/netip"
	"slices"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/nixstore"
	"github.com/jptrs93/opsagent/backend/lib/enrollment"
	"github.com/jptrs93/opsagent/backend/lib/netmapstate"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
	"github.com/jptrs93/opsagent/backend/util/version"
)

type outbox struct {
	ch  chan *apigen.MsgToPrimary
	ctx context.Context
}

func (o *outbox) Send(msg *apigen.MsgToPrimary) bool {
	select {
	case o.ch <- msg:
		return true
	case <-o.ctx.Done():
		return false
	}
}

// notifySynced (optional) is signalled once the first snapshot from the
// primary has been applied to the store; the boot sync gate releases the
// deployment operator on it.
func runPrimaryConnLoop(ctx context.Context, cfg runtimeConfig, store *state.Service, primaryHTTPClient *http.Client, acme *acmenode.Holder, netMaps *netmapstate.Holder, volumes liveDeploymentSink, notifySynced func()) {
	ctx = logu.AddTag(ctx, "ClusterSession")
	capi := apigen.NewOpsagentClusterV1Capi(
		"https://"+cfg.PrimaryClusterAddr,
		apigen.WithOpsagentClusterV1CapiHTTPClient(primaryHTTPClient),
	)

	backoff := time.Second
	const maxBackoff = 30 * time.Second
	for ctx.Err() == nil {
		connectedAt := time.Now()
		underlayAddress := cfg.UnderlayAddress
		var err error
		if underlayAddress == "" {
			underlayAddress, err = resolveDefaultUnderlayAddress(cfg.PrimaryClusterAddr)
		}
		if err == nil {
			err = runSession(ctx, capi, store, cfg.NodeID, underlayAddress, cfg.WGPublicKey, acme, netMaps, volumes, notifySynced, cfg.NodeIdentifier)
			if acme != nil {
				acme.EndSession()
			}
		}
		if ctx.Err() != nil {
			return
		}
		if errors.Is(err, errEvicted) || enrollment.Evicted(err) {
			handleEviction(ctx, cfg, store)
			return
		}
		if time.Since(connectedAt) > maxBackoff {
			// A long-lived session that just dropped: reset backoff so a
			// transient blip reconnects promptly.
			backoff = time.Second
		}
		slog.WarnContext(ctx, fmt.Sprintf("secondary disconnected from primary; reconnecting addr=%s connected_for=%s retry_in=%s",
			cfg.PrimaryClusterAddr, time.Since(connectedAt).Round(time.Second), backoff), "err", err)

		select {
		case <-ctx.Done():
			return
		case <-time.After(backoff):
		}
		backoff *= 2
		if backoff > maxBackoff {
			backoff = maxBackoff
		}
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

func instancePredicateForNode(nodeID uint64) storage.InstancePredicate {
	return func(state apigen.InstanceState) bool {
		return state.Instance.NodeID == nodeID
	}
}

func runSession(ctx context.Context, capi *apigen.OpsagentClusterV1Capi, store *state.Service, nodeID uint64, underlayAddress, wgPublicKey string, acme *acmenode.Holder, netMaps *netmapstate.Holder, volumes liveDeploymentSink, notifySynced func(), identifiers ...string) error {
	underlay, err := apigen.ParseAddr(underlayAddress)
	if err != nil {
		return fmt.Errorf("parsing underlay address %q: %w", underlayAddress, err)
	}
	sessCtx, cancel := context.WithCancel(ctx)
	defer cancel()

	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 64), ctx: sessCtx}
	// The hello must lead the request stream so the primary can publish an
	// updated network map as soon as this secondary reconnects.
	identifier := ""
	if len(identifiers) > 0 {
		identifier = identifiers[0]
	}
	hostAddresses := currentHostAddresses(sessCtx)
	hello := func(inventory hostAddressInventory) *apigen.MsgToPrimary {
		return &apigen.MsgToPrimary{ClusterHello: apigen.Some(apigen.ClusterHello{
			ClusterProtocolVersion: apigen.ClusterProtocolVersion,
			OpendeployVersion:      version.Version,
			RuntimeVersions:        runtimebin.InstalledSummary(),
			Reported:               apigen.NodeReported{Identifier: identifier, UnderlayAddress: underlay, WgPublicKey: wgPublicKey, HostAddresses: inventory.wire(), HostAddressesUnknown: inventory.unknown},
		})}
	}
	out.Send(hello(hostAddresses))
	go hostAddressPushLoop(sessCtx, out, hostAddresses, hello)
	if held := netMaps.Get(); held != nil {
		out.Send(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(apigen.NetMapStatus{PersistedBlockSeq: held.BlockSeq})})
	}

	statuses := newStatusSender(out, store)
	go statusPushLoop(sessCtx, statuses, store, instancePredicateForNode(nodeID))

	tracker := newLogStreamTracker()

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
	sess := &primarySessionState{statuses: statuses}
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
			continue
		}
		if !connected {
			connected = true
			slog.InfoContext(sessCtx, fmt.Sprintf("slave connected to primary %s", capi.BaseURL))
		}
		if msg.Evicted.Present && msg.Evicted.Value {
			return errEvicted
		}
		dispatchFromPrimary(sessCtx, out, store, tracker, sess, msg, nodeID, acme, netMaps, volumes, notifySynced)
		if sess.treeErr != nil {
			return sess.treeErr
		}
	}
	return sessErr
}

type primarySessionState struct {
	follower *projection.Follower
	treeErr  error
	statuses *statusSender
}

func dispatchFromPrimary(ctx context.Context, out *outbox, store *state.Service, tracker *logStreamTracker, sess *primarySessionState, msg *apigen.MsgToSecondary, nodeID uint64, acme *acmenode.Holder, netMaps *netmapstate.Holder, volumes liveDeploymentSink, notifySynced func()) {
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
	}
	slog.InfoContext(ctx, fmt.Sprintf("received message from primary type=%s", msgType))

	switch {
	case msg.NodeSnapshot.Present:
		if frame, ok := sessionFrame(ctx, sess, nodeID, &msg.NodeSnapshot.Value, true); ok {
			applyProjectionFrame(ctx, out, store, frame, sess, netMaps, acme, volumes, notifySynced)
		}
	case msg.NodeUpdate.Present:
		if frame, ok := sessionFrame(ctx, sess, nodeID, &msg.NodeUpdate.Value, false); ok {
			applyProjectionFrame(ctx, out, store, frame, sess, netMaps, acme, volumes, nil)
		}
	case msg.NixStoreResets.Present:
		for _, item := range msg.NixStoreResets.Value.Items {
			nixstore.Default().RequestReset(item.Repo, item.RequestedAt)
		}
	case msg.StopLogRequestID.Present:
		tracker.stop(msg.StopLogRequestID.Value)
	case msg.DeploymentLogRequest.Present:
		req := msg.DeploymentLogRequest.Value
		streamCtx := tracker.start(ctx, req.RequestID)
		go func() {
			defer tracker.remove(req.RequestID)
			streamPrepareOutput(streamCtx, out, store, &req)
		}()
	case msg.LogQueryRequest.Present:
		req := msg.LogQueryRequest.Value
		queryCtx := tracker.start(ctx, req.RequestID)
		go func() {
			defer tracker.remove(req.RequestID)
			runLogQuery(queryCtx, out, &req)
		}()
	case msg.MetricsQueryRequest.Present:
		req := msg.MetricsQueryRequest.Value
		queryCtx := tracker.start(ctx, req.RequestID)
		go func() {
			defer tracker.remove(req.RequestID)
			runMetricsQuery(queryCtx, out, &req)
		}()
	case msg.MetricsLatestRequest.Present:
		runMetricsLatest(ctx, out, &msg.MetricsLatestRequest.Value)
	case msg.NodeMetricsQueryRequest.Present:
		req := msg.NodeMetricsQueryRequest.Value
		queryCtx := tracker.start(ctx, req.RequestID)
		go func() {
			defer tracker.remove(req.RequestID)
			runNodeMetricsQuery(queryCtx, out, &req)
		}()
	case msg.NodeMetricsLatestRequest.Present:
		runNodeMetricsLatest(out, &msg.NodeMetricsLatestRequest.Value)
	}
}

// currentHostAddresses enumerates the addresses an ingress listen selector
// can expand to on this node. Unknown survives protobuf encoding separately
// from a successful inventory containing no addresses.
type hostAddressInventory struct {
	addresses []netip.Addr
	unknown   bool
}

func (h hostAddressInventory) wire() []apigen.IpAddress {
	out := make([]apigen.IpAddress, len(h.addresses))
	for i, addr := range h.addresses {
		out[i] = apigen.AddrOf(addr)
	}
	return out
}

func currentHostAddresses(ctx context.Context) hostAddressInventory {
	prefix, hasPrefix := network.Default.PrefixValue()
	addrs, err := network.EnumerateHostAddresses(prefix, hasPrefix)
	if err != nil {
		slog.WarnContext(ctx, "enumerating host addresses failed", "err", err)
		return hostAddressInventory{unknown: true}
	}
	return hostAddressInventory{addresses: addrs}
}

// hostAddressPushLoop re-sends the cluster hello whenever a poll observes a
// changed host address set, so the primary's inventory follows interface
// changes without a reconnect.
func hostAddressPushLoop(ctx context.Context, out *outbox, last hostAddressInventory, hello func(hostAddressInventory) *apigen.MsgToPrimary) {
	for {
		select {
		case <-ctx.Done():
			return
		case <-time.After(network.HostAddressPollInterval):
		}
		current := currentHostAddresses(ctx)
		if current.unknown || (!last.unknown && slices.Equal(current.addresses, last.addresses)) {
			continue
		}
		last = current
		if !out.Send(hello(current)) {
			return
		}
	}
}

type instanceSubscriber interface {
	MustFetchScheduledSnapshotAndSubscribe(predicate storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func())
}

type statusStore interface {
	AdoptStatusVersion(instanceID uint64, held uint32)
	StatusesAbove(instanceID uint64, version uint32) []apigen.StatusVersion
}

// statusSender is the one sender of statuses of a session. sent holds, for
// each instance, the highest version handed to the outbox: it starts at the
// version the primary states in a snapshot, and at 0 for an instance that
// arrives later, which has no status on the primary. Nothing is sent before
// the first snapshot of the session. Each send is one batch, which the
// primary writes as one block.
type statusSender struct {
	mu     sync.Mutex
	out    *outbox
	store  statusStore
	sent   map[uint64]uint32
	synced bool
}

func newStatusSender(out *outbox, store statusStore) *statusSender {
	return &statusSender{out: out, store: store, sent: make(map[uint64]uint32)}
}

// snapshot takes the version the primary holds for each instance of a
// snapshot and sends every status above it.
func (s *statusSender) snapshot(items []apigen.NodeInstance) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	ids := make([]uint64, len(items))
	for i := range items {
		id, held := items[i].Instance.ID, items[i].StatusVersion
		s.store.AdoptStatusVersion(id, held)
		s.sent[id] = held
		ids[i] = id
	}
	s.synced = true
	return s.send(ids)
}

// changed sends the statuses of the given instances that are not sent yet.
func (s *statusSender) changed(ids []uint64) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.synced {
		return true
	}
	return s.send(ids)
}

func (s *statusSender) send(ids []uint64) bool {
	var batch apigen.StatusBatch
	for _, id := range ids {
		reports := s.store.StatusesAbove(id, s.sent[id])
		if len(reports) == 0 {
			continue
		}
		s.sent[id] = reports[len(reports)-1].Version
		batch.Statuses = append(batch.Statuses, reports...)
	}
	if len(batch.Statuses) == 0 {
		return true
	}
	slog.InfoContext(s.out.ctx, fmt.Sprintf("reporting %d statuses to the primary", len(batch.Statuses)))
	return s.out.Send(&apigen.MsgToPrimary{StatusBatch: apigen.Some(batch)})
}

func statusPushLoop(ctx context.Context, statuses *statusSender, store instanceSubscriber, predicate storage.InstancePredicate) {
	_, ch, unsub := store.MustFetchScheduledSnapshotAndSubscribe(predicate)
	defer func() { unsub() }()
	for {
		select {
		case <-ctx.Done():
			return
		case batch, ok := <-ch:
			if !ok {
				unsub()
				slog.WarnContext(ctx, "instance subscription closed; resubscribing")
				batch, ch, unsub = store.MustFetchScheduledSnapshotAndSubscribe(predicate)
			}
			ids := make([]uint64, len(batch))
			for i := range batch {
				ids[i] = batch[i].Instance.ID
			}
			if !statuses.changed(ids) {
				return
			}
		}
	}
}

type liveDeploymentSink interface {
	SetLive(live []apigen.LiveDeployment)
	Kick()
}

type projectionFrame struct {
	blockSeq    int64
	instances   []apigen.NodeInstance
	snapshot    bool
	netChanged  bool
	acmeChanged bool
	acme        []apigen.AcmeIssuanceAttempt
	deployments *apigen.NodeDeployments
	tree        *projection.Stored
}

func sessionFrame(ctx context.Context, sess *primarySessionState, nodeID uint64, p *apigen.NodeProjection, snapshot bool) (projectionFrame, bool) {
	if !p.Tree.Present {
		sess.treeErr = fmt.Errorf("node projection from the primary at block %d has no tree", p.BlockSeq)
		slog.ErrorContext(ctx, "node projection has no tree; ending the session to resync", "err", sess.treeErr)
		return projectionFrame{}, false
	}
	if sess.follower == nil {
		sess.follower = projection.NewFollower(nodeID)
	}
	frame, err := followFrame(sess.follower, p)
	if err != nil {
		sess.treeErr = fmt.Errorf("projection tree from the primary at block %d refused: %w", p.BlockSeq, err)
		slog.ErrorContext(ctx, "projection tree refused; ending the session to resync", "err", err)
		return projectionFrame{}, false
	}
	return frame, true
}

func followFrame(follower *projection.Follower, p *apigen.NodeProjection) (projectionFrame, error) {
	derived, err := follower.Apply(&p.Tree.Value)
	if err != nil {
		return projectionFrame{}, err
	}
	stored, err := follower.Stored(false)
	if err != nil {
		return projectionFrame{}, err
	}
	return projectionFrame{blockSeq: derived.BlockSeq, instances: derived.Instances, snapshot: derived.Snapshot, netChanged: derived.NetChanged, acmeChanged: derived.AcmeChanged, acme: derived.Acme, deployments: derived.Live, tree: stored}, nil
}

// applyProjection writes a frame's rows and tree in one transaction. The
// attempts of the frame are given to the holder once they are stored.
func applyProjection(store *state.Service, frame projectionFrame, acme *acmenode.Holder) []uint64 {
	rows := make([]apigen.InstanceState, len(frame.instances))
	for i := range frame.instances {
		rows[i] = apigen.InstanceState{Instance: frame.instances[i].Instance, Config: frame.instances[i].Config}
	}
	var present map[uint64]struct{}
	if frame.snapshot {
		present = make(map[uint64]struct{}, len(rows))
		for i := range rows {
			present[rows[i].Instance.ID] = struct{}{}
		}
	}
	pruned := store.MustApplyAssignments(rows, present, nil, frame.tree)
	if frame.acmeChanged && acme != nil {
		acme.Set(frame.acme, true)
	}
	return pruned
}

// applyNet reads the network of the tree the follower holds and programs it.
// The status it returns is what the node reports for the frame: the sequence
// it stored, and the sequence it applied or why it applied nothing.
func applyNet(ctx context.Context, follower *projection.Follower, blockSeq int64, netMaps *netmapstate.Holder, apply func(network.Remote) error) apigen.NetMapStatus {
	status := apigen.NetMapStatus{PersistedBlockSeq: blockSeq}
	net, err := follower.Net()
	if err == nil {
		if configured, ok := network.Default.PrefixValue(); ok && net.Prefix != configured {
			err = fmt.Errorf("the cluster prefix %s of the projection does not match the configured prefix %s", net.Prefix, configured)
		}
	}
	if err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("reading the network of the projection blockSeq=%d failed; the network is left as it was", blockSeq), "err", err)
		status.ReconciliationError = err.Error()
		return status
	}
	netMaps.Set(net)
	if err := apply(net.Remote); err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("programming the network of the projection blockSeq=%d failed", blockSeq), "err", err)
		status.ReconciliationError = err.Error()
		return status
	}
	status.AppliedBlockSeq = blockSeq
	return status
}

func applyProjectionFrame(ctx context.Context, out *outbox, store *state.Service, frame projectionFrame, sess *primarySessionState, netMaps *netmapstate.Holder, acme *acmenode.Holder, volumes liveDeploymentSink, notifySynced func()) {
	if frame.snapshot {
		slog.InfoContext(ctx, fmt.Sprintf("applying node snapshot from primary blockSeq=%d instances=%d", frame.blockSeq, len(frame.instances)))
	} else {
		for i := range frame.instances {
			item := &frame.instances[i]
			slog.InfoContext(ctx, fmt.Sprintf("applying instance update from primary blockSeq=%d version=%d targetState=%v",
				frame.blockSeq, item.Config.Version(), item.Instance.State),
				"instance_id", item.Instance.ID, "dep", item.Instance.Deployment.DeploymentID)
		}
	}
	if frame.deployments != nil && volumes != nil {
		volumes.SetLive(frame.deployments.Live)
	}
	pruned := applyProjection(store, frame, acme)
	if len(pruned) > 0 {
		slog.InfoContext(ctx, fmt.Sprintf("finalizing instances absent from the primary snapshot ids=%v", pruned))
	}
	if volumes != nil && (frame.snapshot || len(frame.instances) > 0) {
		volumes.Kick()
	}
	if frame.netChanged {
		status := applyNet(ctx, sess.follower, frame.blockSeq, netMaps, network.Default.ApplyRemote)
		out.Send(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(status)})
	}
	if !frame.snapshot {
		return
	}
	if notifySynced != nil {
		notifySynced()
	}
	sess.statuses.snapshot(frame.instances)
}

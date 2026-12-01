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
	"github.com/jptrs93/opsagent/backend/lib/acmestate"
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
func runPrimaryConnLoop(ctx context.Context, cfg runtimeConfig, store *state.Service, primaryHTTPClient *http.Client, acme *acmestate.Holder, netMaps *netmapstate.Holder, volumes liveDeploymentSink, notifySynced func()) {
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

func runSession(ctx context.Context, capi *apigen.OpsagentClusterV1Capi, store *state.Service, nodeID uint64, underlayAddress, wgPublicKey string, acme *acmestate.Holder, netMaps *netmapstate.Holder, volumes liveDeploymentSink, notifySynced func(), identifiers ...string) error {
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
		out.Send(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(apigen.NetMapStatus{PersistedSeq: held.Seq})})
	}

	go statusPushLoop(sessCtx, out, store, instancePredicateForNode(nodeID))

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
	sess := &primarySessionState{}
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
}

func dispatchFromPrimary(ctx context.Context, out *outbox, store *state.Service, tracker *logStreamTracker, sess *primarySessionState, msg *apigen.MsgToSecondary, nodeID uint64, acme *acmestate.Holder, netMaps *netmapstate.Holder, volumes liveDeploymentSink, notifySynced func()) {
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

func statusPushLoop(ctx context.Context, out *outbox, store instanceSubscriber, predicate storage.InstancePredicate) {
	lastSent := make(map[uint64]time.Time)
	push := func(state apigen.InstanceState) bool {
		if !state.Status.Present {
			return true
		}
		id := state.Instance.ID
		updatedAt := state.Status.Value.UpdatedAt.Value
		if !updatedAt.After(lastSent[id]) {
			return true
		}
		lastSent[id] = updatedAt
		return out.Send(&apigen.MsgToPrimary{StatusWrite: state.Status})
	}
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
			for _, state := range batch {
				if !push(state) {
					return
				}
			}
		}
	}
}

type liveDeploymentSink interface {
	SetLive(live []apigen.LiveDeployment)
	Kick()
}

type projectionFrame struct {
	seq         int64
	instances   []apigen.NodeInstance
	snapshot    bool
	netChanged  bool
	acme        *apigen.AcmeState
	deployments *apigen.NodeDeployments
	tree        *projection.Stored
}

// A projection with no tree carries only ACME state.
func sessionFrame(ctx context.Context, sess *primarySessionState, nodeID uint64, p *apigen.NodeProjection, snapshot bool) (projectionFrame, bool) {
	if !p.Tree.Present {
		if snapshot || !p.Acme.Present {
			sess.treeErr = fmt.Errorf("node projection from the primary at seq %d has no tree", p.Seq)
			slog.ErrorContext(ctx, "node projection has no tree; ending the session to resync", "err", sess.treeErr)
			return projectionFrame{}, false
		}
		return projectionFrame{seq: p.Seq, acme: &p.Acme.Value}, true
	}
	if sess.follower == nil {
		sess.follower = projection.NewFollower(nodeID)
	}
	frame, err := followFrame(sess.follower, p)
	if err != nil {
		sess.treeErr = fmt.Errorf("projection tree from the primary at seq %d refused: %w", p.Seq, err)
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
	frame := projectionFrame{seq: derived.Seq, instances: derived.Instances, snapshot: derived.Snapshot, netChanged: derived.NetChanged, deployments: derived.Live, tree: stored}
	if p.Acme.Present {
		frame.acme = &p.Acme.Value
	}
	return frame, nil
}

// applyProjection writes a frame's rows, tree and ACME subset in one
// transaction.
func applyProjection(store *state.Service, frame projectionFrame, acme *acmestate.Holder) []uint64 {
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
	kvs := make(map[string][]byte)
	if frame.acme != nil {
		kvs[storage.LocalKVAcmeState] = frame.acme.Encode()
	}
	pruned := store.MustApplyAssignments(rows, present, kvs, frame.tree)
	if frame.acme != nil && acme != nil {
		acme.Set(frame.acme)
	}
	return pruned
}

// applyNet reads the network of the tree the follower holds and programs it.
// The status it returns is what the node reports for the frame: the sequence
// it stored, and the sequence it applied or why it applied nothing.
func applyNet(ctx context.Context, follower *projection.Follower, seq int64, netMaps *netmapstate.Holder, apply func(network.Remote) error) apigen.NetMapStatus {
	status := apigen.NetMapStatus{PersistedSeq: seq}
	net, err := follower.Net()
	if err == nil {
		if configured, ok := network.Default.PrefixValue(); ok && net.Prefix != configured {
			err = fmt.Errorf("the cluster prefix %s of the projection does not match the configured prefix %s", net.Prefix, configured)
		}
	}
	if err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("reading the network of the projection seq=%d failed; the network is left as it was", seq), "err", err)
		status.ReconciliationError = err.Error()
		return status
	}
	netMaps.Set(net)
	if err := apply(net.Remote); err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("programming the network of the projection seq=%d failed", seq), "err", err)
		status.ReconciliationError = err.Error()
		return status
	}
	status.AppliedSeq = seq
	return status
}

func applyProjectionFrame(ctx context.Context, out *outbox, store *state.Service, frame projectionFrame, sess *primarySessionState, netMaps *netmapstate.Holder, acme *acmestate.Holder, volumes liveDeploymentSink, notifySynced func()) {
	if frame.snapshot {
		slog.InfoContext(ctx, fmt.Sprintf("applying node snapshot from primary seq=%d instances=%d", frame.seq, len(frame.instances)))
	} else {
		for i := range frame.instances {
			item := &frame.instances[i]
			slog.InfoContext(ctx, fmt.Sprintf("applying instance update from primary seq=%d version=%d targetState=%v",
				frame.seq, item.Config.Meta.Version, item.Instance.State),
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
		status := applyNet(ctx, sess.follower, frame.seq, netMaps, network.Default.ApplyRemote)
		out.Send(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(status)})
	}
	if !frame.snapshot {
		return
	}
	if notifySynced != nil {
		notifySynced()
	}
	replayStatusHistory(ctx, out, store, frame.instances)
}

func replayStatusHistory(ctx context.Context, out *outbox, store *state.Service, items []apigen.NodeInstance) {
	for i := range items {
		id := items[i].Instance.ID
		primaryClock := items[i].StatusWatermark.Value
		backlog := store.FetchInstanceStatusHistorySince(id, primaryClock)
		if len(backlog) == 0 {
			continue
		}
		slog.InfoContext(ctx, fmt.Sprintf("replaying %d status history entries to primary from %s", len(backlog), primaryClock), "instance_id", id)
		for _, st := range backlog {
			if !out.Send(&apigen.MsgToPrimary{StatusWrite: apigen.Some(*st)}) {
				return
			}
		}
	}
}

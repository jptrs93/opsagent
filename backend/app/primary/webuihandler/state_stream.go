package webuihandler

import (
	"bytes"
	"context"
	"iter"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/viewscope"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// treeFollower is one connection's place in the state trees: the scope it
// holds and the node access list it was last sent. Every method runs under
// the state lock.
type treeFollower struct {
	h     *Handler
	ctx   apigen.Context
	scope *statetree.Scope
	// A cluster viewer receives the frame of every block.
	clusterVisible bool
	nodeAccess     []byte
	// An empty list encodes to no bytes, so whether a list was sent is held
	// apart from the bytes of the last one.
	sentNodeAccess bool
}

func (f *treeFollower) attachNodeAccess(trees *state.Trees, viewer viewscope.Viewer, msg *apigen.EventStreamMsg) {
	list := viewscope.NodeAccess(trees, viewer)
	if encoded := list.Encode(); !f.sentNodeAccess || !bytes.Equal(encoded, f.nodeAccess) {
		f.nodeAccess, f.sentNodeAccess = encoded, true
		msg.NodeAccess = apigen.Some(list)
	}
}

// The account can enter recovery after the bearer check, including while
// a stream is open. Check under the same lock as the snapshot or commit.
func (f *treeFollower) locked() bool {
	if f.ctx.User == nil {
		return false
	}
	_, locked := f.h.Store.Trees().LockedUsers[f.ctx.User.ID]
	return locked
}

// open is the first block frame of a connection: a frame for each tree, with
// every leaf of the scope, at the last block.
func (f *treeFollower) open() *apigen.EventStreamMsg {
	if f.locked() {
		return nil
	}
	trees := f.h.Store.Trees()
	viewer := f.h.viewerLocked(f.ctx, trees)
	f.scope, f.clusterVisible = viewscope.Compute(trees, viewer), viewer.ClusterVisible()
	head := f.h.Store.Head()
	msg := &apigen.EventStreamMsg{BlockSeq: head.Block.BlockSeq}
	sent := &statetree.Sent{}
	trees.Forest.Snapshot(f.scope, sent)
	msg.Block = apigen.Some(apigen.BlockFrame{
		Block:    head.Block,
		Core:     apigen.Some(apigen.CoreFrame{Changes: sent.Core}),
		Reported: apigen.Some(apigen.ReportedFrame{Changes: sent.Reported}),
	})
	if f.clusterVisible {
		msg.Block.Value.LogSizeBytes = uint64(head.LogBytes)
	}
	f.attachNodeAccess(trees, viewer, msg)
	return msg
}

// step is the message of a block: its block frame, with a frame for each
// tree the block changed within the scope, and the change of scope before
// the changes when the block wrote something a scope is computed from. A block that changes nothing the viewer holds sends
// nothing. A cluster viewer is sent the block frame of every block with both
// frames, whatever they hold.
func (f *treeFollower) step(c *state.Commit) (*apigen.EventStreamMsg, bool) {
	trees := f.h.Store.Trees()
	msg := &apigen.EventStreamMsg{BlockSeq: c.Block.BlockSeq}
	sent := &statetree.Sent{}
	if viewscope.MayRescope(c.Block) {
		viewer := f.h.viewerLocked(f.ctx, trees)
		next := viewscope.Compute(trees, viewer)
		trees.Forest.Step(c.Changes, f.scope, next, sent)
		f.scope, f.clusterVisible = next, viewer.ClusterVisible()
		f.attachNodeAccess(trees, viewer, msg)
	} else {
		statetree.Within(c.Changes, f.scope, sent)
	}
	if !f.clusterVisible && sent.Len() == 0 {
		return msg, msg.NodeAccess.Present
	}
	frame := apigen.BlockFrame{Block: c.Block.Meta()}
	if f.clusterVisible {
		frame.LogSizeBytes = uint64(c.LogBytes)
	}
	if f.clusterVisible || len(sent.Core) > 0 {
		frame.Core = apigen.Some(apigen.CoreFrame{Changes: sent.Core})
	}
	if f.clusterVisible || len(sent.Reported) > 0 {
		frame.Reported = apigen.Some(apigen.ReportedFrame{Changes: sent.Reported})
	}
	msg.Block = apigen.Some(frame)
	return msg, true
}

func (h *Handler) sidecarMsg(ctx apigen.Context, secrets apigen.SecretsStatusResponse, backup apigen.BackupStatus, diagnostics *apigen.IngressDiagnosticList) *apigen.EventStreamMsg {
	if !h.canAccess(ctx, vView, eCluster, 0, 0) {
		backup = apigen.BackupStatus{}
	}
	return &apigen.EventStreamMsg{SecretsStatus: apigen.Some(secrets), BackupStatus: apigen.Some(backup), IngressDiagnostics: h.filterIngressDiagnostics(ctx, diagnostics)}
}

// PostV1GlobalEvents answers with what a stream opens with, in one message:
// the sidecars and the snapshot of the caller's scope.
func (h *Handler) PostV1GlobalEvents(ctx apigen.Context, req *apigen.EventStreamRequest) (*apigen.EventStreamMsg, error) {
	follower := &treeFollower{h: h, ctx: ctx}
	var msg *apigen.EventStreamMsg
	h.Store.View(func() { msg = follower.open() })
	if msg == nil {
		return nil, InvalidAuthTokenErr
	}
	status, ok := h.secretsUpdates.ValueOK()
	if !ok {
		status = h.secretsStatus()
	}
	backup := apigen.BackupStatus{}
	if h.BackupStatus != nil {
		backup = h.BackupStatus.Snapshot()
	}
	var diagnostics *apigen.IngressDiagnosticList
	if h.IngressDiagnostics != nil {
		initial, _, unsubscribe := h.IngressDiagnostics.DiagnosticsSnapshotAndSubscribe()
		unsubscribe()
		diagnostics = initial
	}
	side := h.sidecarMsg(ctx, status, backup, diagnostics)
	msg.SecretsStatus, msg.BackupStatus, msg.IngressDiagnostics = side.SecretsStatus, side.BackupStatus, side.IngressDiagnostics
	return msg, nil
}

// PostV1GlobalEventStream sends the sidecar statuses, the snapshot of the
// viewer's scope, then a frame for every later block that changes what the
// viewer holds. A block that changes the scope is answered in the same
// frame: a removal for what the viewer no longer takes and the leaves of what
// it gained. Every message carries the block the browser is now at.
func (h *Handler) PostV1GlobalEventStream(ctx apigen.Context, req *apigen.EventStreamRequest) iter.Seq2[*apigen.EventStreamMsg, error] {
	return func(yield func(*apigen.EventStreamMsg, error) bool) {
		secretSub := h.secretsUpdates.Subscribe(nil)
		defer secretSub.Unsubscribe()
		secretsStatus := secretSub.InitialValue
		if !secretSub.InitialValueValid {
			secretsStatus = h.secretsStatus()
		}
		backupStatus := apigen.BackupStatus{}
		var backupCh <-chan apigen.BackupStatus
		if h.BackupStatus != nil {
			sub := h.BackupStatus.SnapshotAndSubscribe()
			defer sub.Unsubscribe()
			backupStatus, backupCh = sub.InitialValue, sub.Ch
		}
		diagnostics := &apigen.IngressDiagnosticList{}
		var diagnosticsCh <-chan *apigen.IngressDiagnosticList
		if h.IngressDiagnostics != nil {
			var unsubscribe func()
			diagnostics, diagnosticsCh, unsubscribe = h.IngressDiagnostics.DiagnosticsSnapshotAndSubscribe()
			defer unsubscribe()
		}
		follower := &treeFollower{h: h, ctx: ctx}
		stream, cancel := context.WithCancel(ctx)
		defer cancel()
		opening, updates, unsubscribe := state.Subscribe(h.Store, follower.open, func(c *state.Commit) (*apigen.EventStreamMsg, bool) {
			if follower.scope == nil || follower.locked() {
				cancel()
				return nil, false
			}
			return follower.step(c)
		})
		defer unsubscribe()
		if opening == nil {
			yield(nil, InvalidAuthTokenErr)
			return
		}
		send := func(msg *apigen.EventStreamMsg) bool {
			return stream.Err() == nil && yield(msg, nil)
		}
		if !send(h.sidecarMsg(ctx, secretsStatus, backupStatus, diagnostics)) {
			return
		}
		if !send(opening) {
			return
		}
		blockSeq := opening.BlockSeq
		heartbeat := time.NewTicker(5 * time.Second)
		defer heartbeat.Stop()
		for {
			select {
			case <-stream.Done():
				return
			case msg, ok := <-updates:
				if !ok {
					return
				}
				blockSeq = msg.BlockSeq
				if !send(msg) {
					return
				}
			case status, ok := <-backupCh:
				if !ok {
					return
				}
				if h.canAccess(ctx, vView, eCluster, 0, 0) && !send(&apigen.EventStreamMsg{BackupStatus: apigen.Some(status)}) {
					return
				}
			case status, ok := <-secretSub.Ch:
				if !ok {
					return
				}
				if !send(&apigen.EventStreamMsg{SecretsStatus: apigen.Some(status)}) {
					return
				}
			case next, ok := <-diagnosticsCh:
				if !ok {
					return
				}
				if !send(&apigen.EventStreamMsg{IngressDiagnostics: h.filterIngressDiagnostics(ctx, next)}) {
					return
				}
			case <-heartbeat.C:
				if !send(&apigen.EventStreamMsg{BlockSeq: blockSeq, Heartbeat: true}) {
					return
				}
			}
		}
	}
}

package webuihandler

import (
	"bytes"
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
	// admin is whether the viewer is a cluster admin, who is sent the block
	// frame of every block.
	admin      bool
	nodeAccess []byte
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

// open is the first block frame of a connection: a frame for each tree, with
// every leaf of the scope, at the head of its stream.
func (f *treeFollower) open() *apigen.EventStreamMsg {
	trees := f.h.Store.Trees()
	viewer := f.h.viewerLocked(f.ctx, trees)
	f.scope, f.admin = viewscope.Compute(trees, viewer), viewer.Admin()
	msg := &apigen.EventStreamMsg{BlockSeq: trees.BlockSeq()}
	sent := &statetree.Sent{}
	trees.Forest.Snapshot(f.scope, sent)
	core, reported := f.h.Store.Heads()
	msg.Block = apigen.Some(apigen.BlockFrame{
		BlockSeq: trees.BlockSeq(), Time: f.h.Store.LastBlockTime(),
		Core:     apigen.Some(apigen.CoreFrame{WriteSeq: core, Changes: sent.Core}),
		Reported: apigen.Some(apigen.ReportedFrame{WriteSeq: reported, Changes: sent.Reported}),
	})
	if f.admin {
		msg.Block.Value.LogSizeBytes = uint64(f.h.Store.LogBytes())
	}
	f.attachNodeAccess(trees, viewer, msg)
	return msg
}

// step is the message of a block: its block frame, with a frame for each
// tree the block changed within the scope, at the head of its stream, and the
// change of scope before the changes when the block wrote something a scope
// is computed from. A block that changes nothing the viewer holds sends
// nothing. A cluster admin is sent the block frame of every block with both
// frames, whatever they hold.
func (f *treeFollower) step(c *state.Commit) (*apigen.EventStreamMsg, bool) {
	trees := f.h.Store.Trees()
	msg := &apigen.EventStreamMsg{BlockSeq: c.Block.BlockSeq}
	sent := &statetree.Sent{}
	if viewscope.MayRescope(c.Block) {
		viewer := f.h.viewerLocked(f.ctx, trees)
		next := viewscope.Compute(trees, viewer)
		trees.Forest.Step(c.Changes, f.scope, next, sent)
		f.scope, f.admin = next, viewer.Admin()
		f.attachNodeAccess(trees, viewer, msg)
	} else {
		statetree.Within(c.Changes, f.scope, sent)
	}
	if !f.admin && sent.Len() == 0 {
		return msg, msg.NodeAccess.Present
	}
	frame := apigen.BlockFrame{BlockSeq: c.Block.BlockSeq, Time: state.BlockTime(c.Block)}
	if f.admin {
		frame.LogSizeBytes = uint64(c.LogBytes)
	}
	if f.admin || len(sent.Core) > 0 {
		frame.Core = apigen.Some(apigen.CoreFrame{WriteSeq: c.Block.Seal.Core.WriteSeq, Changes: sent.Core})
	}
	if f.admin || len(sent.Reported) > 0 {
		frame.Reported = apigen.Some(apigen.ReportedFrame{WriteSeq: c.Block.Seal.Reported.WriteSeq, Changes: sent.Reported})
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
		opening, updates, unsubscribe := state.Subscribe(h.Store, follower.open, follower.step)
		defer unsubscribe()
		if !yield(h.sidecarMsg(ctx, secretsStatus, backupStatus, diagnostics), nil) {
			return
		}
		if !yield(opening, nil) {
			return
		}
		blockSeq := opening.BlockSeq
		heartbeat := time.NewTicker(5 * time.Second)
		defer heartbeat.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case msg, ok := <-updates:
				if !ok {
					return
				}
				blockSeq = msg.BlockSeq
				if !yield(msg, nil) {
					return
				}
			case status, ok := <-backupCh:
				if !ok {
					return
				}
				if h.canAccess(ctx, vView, eCluster, 0, 0) && !yield(&apigen.EventStreamMsg{BackupStatus: apigen.Some(status)}, nil) {
					return
				}
			case status, ok := <-secretSub.Ch:
				if !ok {
					return
				}
				if !yield(&apigen.EventStreamMsg{SecretsStatus: apigen.Some(status)}, nil) {
					return
				}
			case next, ok := <-diagnosticsCh:
				if !ok {
					return
				}
				if !yield(&apigen.EventStreamMsg{IngressDiagnostics: h.filterIngressDiagnostics(ctx, next)}, nil) {
					return
				}
			case <-heartbeat.C:
				if !yield(&apigen.EventStreamMsg{BlockSeq: blockSeq, Heartbeat: true}, nil) {
					return
				}
			}
		}
	}
}

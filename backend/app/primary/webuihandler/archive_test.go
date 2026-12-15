package webuihandler

import (
	"bytes"
	"context"
	"math"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/statetree"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/chunks"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func TestArchiveStatusRequiresClusterView(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	h.Chunks = &chunks.Service{DB: h.Store, Loader: h.SystemConfig, Config: func() *apigen.ClusterSettings {
		snapshot := h.SystemConfig.Snapshot()
		return &snapshot.Settings
	}}
	if _, err := h.Chunks.Sync(context.Background(), 4, &apigen.ClusterChunksSyncRequest{ToDay: math.MaxUint32, NodeMetrics: apigen.Some(apigen.NodeMetricsChunkSet{
		Chunks: []apigen.NodeMetricsChunk{{Day: 20_000, Seq: 1, MinTime: 1, MaxTime: 2, RowCount: 3, SizeBytes: 4096, Sha256: bytes.Repeat([]byte{1}, 32)}},
	})}); err != nil {
		t.Fatal(err)
	}

	resp, err := h.PostV1ArchiveStatus(enforceCtx(1, false), &apigen.ArchiveStatusRequest{})
	if err != nil {
		t.Fatalf("cluster admin: %v", err)
	}
	if resp.Enabled || len(resp.Nodes) != 1 || resp.Nodes[0].NodeID != 4 || resp.Nodes[0].NodeMetrics.Pending.Chunks != 1 || resp.Nodes[0].NodeMetrics.Pending.Bytes != 4096 {
		t.Fatalf("status for the cluster admin: %+v", resp)
	}
	if _, err := seedGrant(h.Store, ruleGrant(2, nodeViewer(true))); err != nil {
		t.Fatal(err)
	}
	for _, user := range []uint64{2, 3} {
		if _, err := h.PostV1ArchiveStatus(enforceCtx(user, false), &apigen.ArchiveStatusRequest{}); err == nil {
			t.Fatalf("user %d, without cluster.view, read the archive status", user)
		}
	}
	rule := &apigen.AuthzRule{Effect: allowEffect(false)}
	rule.Kind.Value.Cluster = &apigen.AuthzClusterRule{Permissions: []apigen.AuthzClusterPermission{apigen.AuthzClusterPermission_AUTHZ_CLUSTER_PERMISSION_VIEW}}
	if _, err := seedGrant(h.Store, ruleGrant(3, rule)); err != nil {
		t.Fatal(err)
	}
	if _, err := h.PostV1ArchiveStatus(enforceCtx(3, false), &apigen.ArchiveStatusRequest{}); err != nil {
		t.Fatalf("cluster.view without node.view_logs: %v", err)
	}
}

func TestChunkRecordsNeverReachABrowser(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	h.Chunks = &chunks.Service{DB: h.Store}
	if _, err := h.Chunks.Sync(context.Background(), 4, &apigen.ClusterChunksSyncRequest{ToDay: math.MaxUint32, Logs: apigen.Some(apigen.LogChunkSet{
		Chunks: []apigen.LogChunk{{DeploymentID: 9, Day: 20_000, Level: 2, Seq: 77, MinTime: 1, MaxTime: 2, RowCount: 3, SizeBytes: 10, Sha256: bytes.Repeat([]byte{1}, 32)}},
	})}); err != nil {
		t.Fatal(err)
	}
	for _, kind := range pq.ChunkKinds {
		if got := visibleOpening(t, h, enforceCtx(1, false))[kind]; len(got) != 0 {
			t.Fatalf("the cluster admin's opening snapshot carries %d %v", len(got), kind)
		}
		if len(h.rowsOfKind(t, kind)) == 0 {
			continue
		}
		var held int
		h.Store.View(func() {
			h.Store.Trees().Forest.Walk(statetree.Ref{Tree: statetree.Reported}, func(r statetree.Ref, _ []byte) {
				if place := apigen.PlaceOf(r.Tree, r.Path); place.Kind == apigen.StatePlaceEntity && place.EntityType == kind {
					held++
				}
			})
		})
		if held == 0 {
			t.Fatalf("the reported tree holds no %v", kind)
		}
	}
	admin := followUser(t, h, 1)
	if _, err := h.Chunks.Sync(context.Background(), 4, &apigen.ClusterChunksSyncRequest{ToDay: math.MaxUint32, Logs: apigen.Some(apigen.LogChunkSet{
		Chunks: []apigen.LogChunk{
			{DeploymentID: 9, Day: 20_000, Level: 2, Seq: 77, MinTime: 1, MaxTime: 2, RowCount: 3, SizeBytes: 10, Sha256: bytes.Repeat([]byte{1}, 32)},
			{DeploymentID: 9, Day: 20_001, Level: 2, Seq: 78, MinTime: 1, MaxTime: 2, RowCount: 3, SizeBytes: 10, Sha256: bytes.Repeat([]byte{2}, 32)},
		},
	})}); err != nil {
		t.Fatal(err)
	}
	msgs := admin.drain()
	if len(msgs) != 1 {
		t.Fatalf("the cluster admin received %d messages for the block of a chunk record", len(msgs))
	}
	changes := frameOf(msgs[0]).Reported.Value.Changes
	if len(changes) != 1 || !slices.Equal(changes[0].Path, statetree.Counts(statetree.Reported, apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK).Path) {
		t.Fatalf("a write of a chunk record sent the cluster admin more than the count of the records: %s", frameText(msgs...))
	}
}

func (h *Handler) rowsOfKind(t *testing.T, kind apigen.CoreEntityType) []pq.ChunkRow {
	t.Helper()
	rows, err := h.Queries.ListChunks(context.Background(), kind)
	if err != nil {
		t.Fatal(err)
	}
	return rows
}

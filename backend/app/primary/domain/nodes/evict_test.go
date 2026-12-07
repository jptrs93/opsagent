package nodes

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func acceptSecondary(t *testing.T, store *state.Engine, identifier string) *state.Node {
	t.Helper()
	id, _ := requestEnrollment(t, store, workerReported(identifier, "10.0.0.2"))
	return accept(t, store, id, identifier)
}

func nodeRow(t *testing.T, store *state.Engine, identifier string) *state.Node {
	t.Helper()
	row, err := store.Queries().GetNodeRowByIdentifier(context.Background(), identifier)
	if err != nil {
		t.Fatalf("GetNodeRowByIdentifier(%q): %v", identifier, err)
	}
	return state.NodeOf(row)
}

func TestAnEvictionIsRefusedWhileADeploymentOfAUserIsPlacedOnTheNode(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	defer store.Close()
	ensureNode(store, "primary", "primary", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, DefaultSpaceID, "web", node.ID, statetest.SpecWithVersion("v1"))
	statetest.CreateInstance(store, cfg.Deployment.ID, cfg.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)

	_, err := statetest.EvictNode(store, store.Self(), node.ID)
	var refused *state.OperationError
	if groupRule(err) != apigen.GroupRule_GROUP_RULE_NODE_HAS_DEPLOYMENTS || !errors.As(err, &refused) {
		t.Fatalf("evict with a deployment placed on the node: got %v, want rule 10", err)
	}
	if got := refused.Refusals[0].Entities; len(got) != 1 || got[0].EntityID != cfg.Deployment.ID {
		t.Fatalf("the refusal names %v, want the deployment %d", got, cfg.Deployment.ID)
	}
	if got := nodeRow(t, store, node.Identifier).Status; got != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL {
		t.Fatalf("refused eviction changed status to %v", got)
	}
	if len(statetest.NonFinalInstances(store, cfg.Deployment.ID)) != 1 {
		t.Fatal("refused eviction finalized the placement")
	}
}

func TestAnEvictionTakesAwayWhatTheNodeHeld(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ensureNode(store, "primary", "primary", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	Connected(store, node.ID, "", time.Now())
	if status, err := store.Queries().LatestNodeObservedStatus(context.Background(), node.ID); err != nil || !status.IsConnected {
		t.Fatalf("node status before eviction = %+v (%v), want connected", status, err)
	}

	receipt, err := statetest.EvictNode(store, store.Self(), node.ID)
	if err != nil {
		t.Fatalf("the eviction: %v", err)
	}
	if got := nodeRow(t, store, node.Identifier).Status; got != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED {
		t.Fatalf("the node is %v after the eviction, want evicted", got)
	}
	active, err := store.Queries().ListActiveDeployments(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for _, cfg := range active {
		if cfg.Deployment.PlacementNodeID() == node.ID {
			t.Fatalf("the deployment %s is still placed on the evicted node", cfg.Deployment.Name)
		}
	}
	if status, err := store.Queries().LatestNodeObservedStatus(context.Background(), node.ID); err != nil || status.IsConnected {
		t.Fatalf("node status after eviction = %+v (%v), want disconnected tombstone", status, err)
	}
	if _, err := MemberNodeIDByIdentifier(store.Queries(), node.Identifier); err == nil {
		t.Fatal("evicted identifier still resolves as a member")
	}
	if !IsEvictedIdentifier(store.Queries(), node.Identifier) {
		t.Fatal("evicted identifier not recognised as evicted")
	}
	for _, member := range ListNodes(store.Queries()) {
		if member.ID == node.ID {
			t.Fatal("evicted node still listed as a member")
		}
	}
	blocks, err := store.Queries().Blocks(context.Background(), receipt.BlockSeq-1, receipt.BlockSeq)
	if err != nil || len(blocks) != 1 {
		t.Fatalf("reading the block of the eviction: %v", err)
	}
	events := blocks[0].Core.Value.Events
	if len(events) != 1 || len(events[0].Mutations) != 1 {
		t.Fatalf("the block of the eviction holds %d core events, want the eviction alone", len(events))
	}
	if _, err := statetest.EvictNode(store, store.Self(), node.ID); !errors.Is(err, state.ErrUnchanged) {
		t.Fatalf("second eviction: got %v, want the refusal of an update that changes nothing", err)
	}
	back := statetest.NodeUpdate(store, node.ID, func(n *apigen.Node) { n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL })
	if _, err := statetest.WriteEntities(store, store.Self(), back); !errors.Is(err, laws.ErrNodeNotMember) {
		t.Fatalf("a write that brings an evicted node back: got %v, want laws.ErrNodeNotMember", err)
	}
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func TestAnEvictionRefusesThePrimaryAndAStaleVersion(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	primary := ensureNode(store, "primary", "primary", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	if _, err := statetest.EvictNode(store, store.Self(), primary.ID); brokenLaw(err) != apigen.LawNodePrimaryNotDrained {
		t.Fatalf("evict primary: got %v, want the law that keeps the primary a member", err)
	}
	stale := statetest.Evicted(store, node.ID)
	if _, err := statetest.WriteEntities(store, store.Self(), statetest.NodeUpdate(store, node.ID, func(n *apigen.Node) { n.Operator.Name = "renamed" })); err != nil {
		t.Fatal(err)
	}
	if _, err := statetest.WriteEntities(store, store.Self(), stale); !errors.Is(err, state.ErrVersion) {
		t.Fatalf("stale version: got %v, want a stale refusal", err)
	}
}

func TestEvictedIdentifierCanNeverReenroll(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ensureNode(store, "primary", "primary", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	if _, err := statetest.EvictNode(store, store.Self(), node.ID); err != nil {
		t.Fatalf("the eviction: %v", err)
	}
	_, _, err := statetest.RequestEnrollment(store, workerReported(node.Identifier, "10.0.0.2"))
	if brokenLaw(err) != apigen.LawNodeNodeIdentifier {
		t.Fatalf("re-enrollment of evicted identifier: got %v, want the law of the node identifier", err)
	}
	if got := nodeRow(t, store, node.Identifier).Status; got != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED {
		t.Fatalf("status after refused re-enrollment = %v, want evicted", got)
	}
	if _, _, err := statetest.RequestEnrollment(store, workerReported("fresh-id", "10.0.0.3")); err != nil {
		t.Fatalf("fresh identifier enrollment: %v", err)
	}
}

func TestNodeExposureListsDeliveredData(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ensureNode(store, "primary", "primary", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	cfg := statetest.MustCreateDeploymentForNode(store, ctx, DefaultSpaceID, "web", node.ID, statetest.EnvRefSpec(map[string]apigen.ValueRef{"CONF": {ID: 9, Version: 2}}, map[string]apigen.ValueRef{"SECRET": {ID: 7, Version: 3}}))
	statetest.CreateInstance(store, cfg.Deployment.ID, cfg.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	other := statetest.MustCreateDeploymentForNode(store, ctx, DefaultSpaceID, "elsewhere", node.ID+1, statetest.EnvRefSpec(map[string]apigen.ValueRef{"CONF": {ID: 10, Version: 1}}, nil))
	statetest.CreateInstance(store, other.Deployment.ID, other.Version(), node.ID+1, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	exposure, err := NodeExposure(context.Background(), store.Queries(), node.ID)
	if err != nil {
		t.Fatalf("NodeExposure: %v", err)
	}
	if len(exposure.Deployments) != 1 || exposure.Deployments[0].Deployment.ID != cfg.Deployment.ID {
		t.Fatalf("exposed deployments = %+v, want only %d", exposure.Deployments, cfg.Deployment.ID)
	}
	if len(exposure.Secrets) != 1 || exposure.Secrets[0] != (apigen.ValueRef{ID: 7, Version: 3}) {
		t.Fatalf("exposed secrets = %v, want [7@3]", exposure.Secrets)
	}
	if len(exposure.Configs) != 1 || exposure.Configs[0] != (apigen.ValueRef{ID: 9, Version: 2}) {
		t.Fatalf("exposed configs = %v, want [9@2]", exposure.Configs)
	}
}

func TestEvictNodeReleasesItsChunkRecords(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	primary := ensureNode(store, "primary", "primary", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	kind := apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK
	var archived, unarchived, other pq.ChunkRow
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		row := func(nodeID uint64, day uint32, archive pq.ChunkArchive) pq.ChunkRow {
			id, err := q.NextEntityID(ctx, kind)
			if err != nil {
				t.Fatal(err)
			}
			return pq.ChunkRow{Kind: kind, ID: id, NodeID: nodeID, Day: day, FileSeq: 1, MinTime: 1, MaxTime: 2, RowCount: 1, SizeBytes: 10,
				Sha256: make([]byte, 32), Local: true, Archive: archive}
		}
		archived, unarchived, other = row(node.ID, 20_000, pq.ChunkArchiveS3), row(node.ID, 20_001, pq.ChunkArchiveNone), row(primary.ID, 20_000, pq.ChunkArchiveNone)
		b.Apply(ctx, pq.ChunkMutation(pq.Create, archived), pq.ChunkMutation(pq.Create, unarchived), pq.ChunkMutation(pq.Create, other))
		return nil
	}); err != nil {
		t.Fatalf("seed chunk records: %v", err)
	}

	if _, err := statetest.EvictNode(store, store.Self(), node.ID); err != nil {
		t.Fatalf("the eviction: %v", err)
	}
	q := store.Queries()
	kept, err := q.GetChunk(ctx, kind, archived.ID)
	if err != nil || kept.Local || kept.Archive != pq.ChunkArchiveS3 {
		t.Fatalf("an archived chunk of the evicted node: %+v (%v), want a record without local", kept, err)
	}
	if _, err := q.GetChunk(ctx, kind, unarchived.ID); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("a chunk only the evicted node held still has a record (err %v)", err)
	}
	if left, err := q.GetChunk(ctx, kind, other.ID); err != nil || !left.Local {
		t.Fatalf("another node's chunk record changed: %+v (%v)", left, err)
	}
}

func TestNodeExposureListsTheHostnamesWithAnIssuedCertificate(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ensureNode(store, "primary", "primary", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	spec := statetest.NonEmptySpec()
	spec.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
	for _, hostname := range []string{"issued.example.test", "pending.example.test"} {
		spec.Networking.Ingress = append(spec.Networking.Ingress, apigen.Ingress{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: 8080, PathPrefix: "/", BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1}}}})
	}
	cfg := statetest.MustCreateDeploymentForNode(store, ctx, DefaultSpaceID, "web", node.ID, spec)
	statetest.CreateInstance(store, cfg.Deployment.ID, cfg.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		for _, a := range []apigen.AcmeIssuanceAttempt{
			{Hostname: "issued.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: node.ID, AnsweringNodes: []uint64{node.ID}, State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED,
				Certificate: apigen.Some(apigen.AcmeIssuedCertificate{Secret: apigen.SecretRef{SecretID: 5, Version: 1}})},
			{Hostname: "pending.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: node.ID, AnsweringNodes: []uint64{node.ID}, State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED},
			{Hostname: "elsewhere.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: node.ID + 1, AnsweringNodes: []uint64{node.ID + 1}, State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED,
				Certificate: apigen.Some(apigen.AcmeIssuedCertificate{Secret: apigen.SecretRef{SecretID: 6, Version: 1}})},
		} {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT)
			if err != nil {
				return err
			}
			b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(pq.Create, id, a))
		}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	exposure, err := NodeExposure(context.Background(), store.Queries(), node.ID)
	if err != nil {
		t.Fatalf("NodeExposure: %v", err)
	}
	if len(exposure.AcmeHostnames) != 1 || exposure.AcmeHostnames[0] != "issued.example.test" {
		t.Fatalf("exposed hostnames = %v, want the one hostname the node publishes that has a certificate", exposure.AcmeHostnames)
	}
}

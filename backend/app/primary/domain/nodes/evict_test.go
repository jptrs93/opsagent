package nodes

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func acceptSecondary(t *testing.T, store *state.Service, identifier string) *Node {
	t.Helper()
	req, version := mustUpsertEnrollmentRequest(t, store, "127.0.0.1", "v0.0.1", apigen.NodeReported{Identifier: identifier, UnderlayAddress: mustAddr("10.0.0.2"), WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="})
	if _, err := AcceptEnrollmentRequest(store, req.ID, identifier, identifier, version); err != nil {
		t.Fatalf("AcceptEnrollmentRequest: %v", err)
	}
	for _, node := range ListNodes(store.Queries()) {
		if node.Identifier == identifier {
			return node
		}
	}
	t.Fatalf("accepted node %q not listed", identifier)
	return nil
}

func nodeRow(t *testing.T, store *state.Service, identifier string) *Node {
	t.Helper()
	row, err := store.Queries().GetNodeRowByIdentifier(context.Background(), identifier)
	if err != nil {
		t.Fatalf("GetNodeRowByIdentifier(%q): %v", identifier, err)
	}
	return nodeRowToNode(row)
}

func TestEvictNodeRefusesPinnedDeploymentsWithoutForce(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, DefaultSpaceID, "web", node.ID, statetest.SpecWithVersion("v1"))
	statetest.CreateInstance(store, cfg.Deployment.ID, cfg.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)

	_, err := EvictNode(apigen.Context{Ctx: context.Background()}, store, node.Identifier, node.Seq, false)
	var hasDeployments *ErrNodeHasDeployments
	if !errors.As(err, &hasDeployments) || hasDeployments.Count != 1 {
		t.Fatalf("evict with pinned deployment: got %v, want ErrNodeHasDeployments{1}", err)
	}
	if got := nodeRow(t, store, node.Identifier).Status; got != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL {
		t.Fatalf("refused eviction changed status to %v", got)
	}
	if len(statetest.NonFinalInstances(store, cfg.Deployment.ID)) != 1 {
		t.Fatal("refused eviction finalized the placement")
	}
}

func TestEvictNodeForceFinalizesPlacementsAndDeletesSystemDeployments(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	web := statetest.MustCreateDeploymentForNode(store, ctx, DefaultSpaceID, "web", node.ID, statetest.SpecWithVersion("v1"))
	webInst := statetest.CreateInstance(store, web.Deployment.ID, web.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	netproxy := statetest.MustCreateDeploymentForNode(store, ctx, internaldeploy.SpaceID, internaldeploy.NetproxyName, node.ID, internaldeploy.NetproxySpec())
	statetest.CreateInstance(store, netproxy.Deployment.ID, netproxy.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		st := &apigen.InstanceStatus{InstanceID: webInst.ID, Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})}
		st.BumpUpdatedAt()
		return q.Apply(ctx, u, pq.InstanceStatusMutation(u.Seq, time.Now().UnixMilli(), st))
	}); err != nil {
		t.Fatalf("seed instance status: %v", err)
	}
	SetNodeStatusByIdentifier(store, node.Identifier, true, time.Now())
	if status, err := store.Queries().GetLatestNodeStatus(context.Background(), node.ID); err != nil || !status.IsConnected {
		t.Fatalf("node status before eviction = %+v (%v), want connected", status, err)
	}

	event, err := EvictNode(ctx, store, node.Identifier, node.Seq, true)
	if err != nil {
		t.Fatalf("EvictNode: %v", err)
	}
	if event.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED || event.NodeID != node.ID {
		t.Fatalf("evict event = %+v, want evicted node %d", event, node.ID)
	}
	if len(statetest.NonFinalInstances(store, web.Deployment.ID)) != 0 || len(statetest.NonFinalInstances(store, netproxy.Deployment.ID)) != 0 {
		t.Fatal("eviction left live placements on the node")
	}
	active, err := store.Queries().ListActiveDeployments(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	var webActive, netproxyActive bool
	for _, cfg := range active {
		webActive = webActive || cfg.Deployment.ID == web.Deployment.ID
		netproxyActive = netproxyActive || cfg.Deployment.ID == netproxy.Deployment.ID
	}
	if !webActive || netproxyActive {
		t.Fatalf("active after eviction: web=%v netproxy=%v, want web kept and netproxy deleted", webActive, netproxyActive)
	}
	if status, err := store.Queries().GetLatestInstanceStatus(context.Background(), webInst.ID); err != nil || status.Runner.Present {
		t.Fatalf("instance status after eviction = %+v (%v), want tombstone", status, err)
	}
	if status, err := store.Queries().GetLatestNodeStatus(context.Background(), node.ID); err != nil || status.IsConnected {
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
	if _, err := EvictNode(ctx, store, node.Identifier, event.Seq, true); !errors.Is(err, ErrNodeNotMember) {
		t.Fatalf("second eviction: got %v, want ErrNodeNotMember", err)
	}
}

func TestEvictNodeRefusesPrimaryAndStaleSeq(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	primary := EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	if _, err := EvictNode(ctx, store, primary.Identifier, primary.Seq, true); !errors.Is(err, ErrNodeIsPrimary) {
		t.Fatalf("evict primary: got %v, want ErrNodeIsPrimary", err)
	}
	if _, err := EvictNode(ctx, store, node.Identifier, node.Seq-1, true); !errors.Is(err, ErrNodeVersionChanged) {
		t.Fatalf("stale seq: got %v, want ErrNodeVersionChanged", err)
	}
	if _, err := SetNodeDraining(ctx, store, primary.Identifier, true); !errors.Is(err, ErrNodeIsPrimary) {
		t.Fatalf("drain primary: got %v, want ErrNodeIsPrimary", err)
	}
}

func TestEvictedIdentifierCanNeverReenroll(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	if _, err := EvictNode(apigen.Context{Ctx: context.Background()}, store, node.Identifier, node.Seq, false); err != nil {
		t.Fatalf("EvictNode: %v", err)
	}
	_, _, err := UpsertEnrollmentRequest(store, "127.0.0.1", "v0.0.2", apigen.NodeReported{Identifier: node.Identifier, UnderlayAddress: mustAddr("10.0.0.2")})
	if !errors.Is(err, ErrEnrollmentIdentifierEvicted) {
		t.Fatalf("re-enrollment of evicted identifier: got %v, want ErrEnrollmentIdentifierEvicted", err)
	}
	if got := nodeRow(t, store, node.Identifier).Status; got != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED {
		t.Fatalf("status after refused re-enrollment = %v, want evicted", got)
	}
	if _, _, err := UpsertEnrollmentRequest(store, "127.0.0.1", "v0.0.2", apigen.NodeReported{Identifier: "fresh-id", UnderlayAddress: mustAddr("10.0.0.3")}); err != nil {
		t.Fatalf("fresh identifier enrollment: %v", err)
	}
}

func TestSetNodeDrainingTogglesCordon(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	event, err := SetNodeDraining(ctx, store, node.Identifier, true)
	if err != nil || event.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING {
		t.Fatalf("drain: event=%+v err=%v", event, err)
	}
	if _, err := MemberNodeIDByIdentifier(store.Queries(), node.Identifier); err != nil {
		t.Fatalf("draining node must stay a member: %v", err)
	}
	event, err = SetNodeDraining(ctx, store, node.Identifier, false)
	if err != nil || event.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL {
		t.Fatalf("undrain: event=%+v err=%v", event, err)
	}
}

func TestNodeExposureListsDeliveredData(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	cfg := statetest.MustCreateDeploymentForNode(store, ctx, DefaultSpaceID, "web", node.ID, statetest.EnvRefSpec(map[string]apigen.ValueRef{"CONF": {ID: 9, Version: 2}}, map[string]apigen.ValueRef{"SECRET": {ID: 7, Version: 3}}))
	statetest.CreateInstance(store, cfg.Deployment.ID, cfg.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	other := statetest.MustCreateDeploymentForNode(store, ctx, DefaultSpaceID, "elsewhere", node.ID+1, statetest.EnvRefSpec(map[string]apigen.ValueRef{"CONF": {ID: 10, Version: 1}}, nil))
	statetest.CreateInstance(store, other.Deployment.ID, other.Meta.Version, node.ID+1, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	if _, err := EvictNode(ctx, store, node.Identifier, node.Seq, true); err != nil {
		t.Fatalf("EvictNode: %v", err)
	}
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
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	primary := EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	kind := apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK
	var archived, unarchived, other pq.ChunkRow
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
		row := func(nodeID uint64, day uint32, archive pq.ChunkArchive) pq.ChunkRow {
			id, err := q.NextEntityID(ctx, kind)
			if err != nil {
				t.Fatal(err)
			}
			return pq.ChunkRow{Kind: kind, ID: id, NodeID: nodeID, Day: day, FileSeq: 1, MinTime: 1, MaxTime: 2, RowCount: 1, SizeBytes: 10,
				Sha256: make([]byte, 32), Local: true, Archive: archive}
		}
		archived, unarchived, other = row(node.ID, 20_000, pq.ChunkArchiveS3), row(node.ID, 20_001, pq.ChunkArchiveNone), row(primary.ID, 20_000, pq.ChunkArchiveNone)
		return q.Apply(ctx, u, pq.ChunkMutation(meta, archived), pq.ChunkMutation(meta, unarchived), pq.ChunkMutation(meta, other))
	}); err != nil {
		t.Fatalf("seed chunk records: %v", err)
	}

	if _, err := EvictNode(ctx, store, node.Identifier, node.Seq, true); err != nil {
		t.Fatalf("EvictNode: %v", err)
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
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	EnsurePrimaryNode(store, "primary", "primary-id", testUnderlay, "")
	node := acceptSecondary(t, store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	spec := statetest.NonEmptySpec()
	spec.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
	for _, hostname := range []string{"issued.example.test", "pending.example.test"} {
		spec.Networking.Ingress = append(spec.Networking.Ingress, apigen.Ingress{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: 8080, PathPrefix: "/", BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1}}}})
	}
	cfg := statetest.MustCreateDeploymentForNode(store, ctx, DefaultSpaceID, "web", node.ID, spec)
	statetest.CreateInstance(store, cfg.Deployment.ID, cfg.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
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
			if err := q.Apply(ctx, u, pq.AcmeIssuanceAttemptMutation(meta, id, a)); err != nil {
				return err
			}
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

package webuihandler

import (
	"context"
	"errors"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/enrollment"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func acceptSecondaryNode(t *testing.T, store *state.Engine, identifier string) *state.Node {
	t.Helper()
	return nodestest.Enroll(store, identifier, apigen.NodeReported{Identifier: identifier, UnderlayAddress: mustAddr("10.0.0.2")})
}

func TestDrainingNodeRefusesNewDeployments(t *testing.T) {
	h, _ := newNodeSpacesHandler(t)
	node := acceptSecondaryNode(t, h.Store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	spec := remoteDeploymentSpec("nginx", hostNetworking())
	if _, err := h.nodesDrain(ctx, node.ID, true); err != nil {
		t.Fatalf("drain: %v", err)
	}
	_, err := h.deploymentsCreate(ctx, &deploymentCreateRequest{SpaceID: nodes.DefaultSpaceID, Name: "web", Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: spec})
	if err == nil || !strings.Contains(err.Error(), "node_draining") {
		t.Fatalf("create on draining node: got %v, want node_draining", err)
	}
	if _, err := h.nodesDrain(ctx, node.ID, false); err != nil {
		t.Fatalf("undrain: %v", err)
	}
	if _, err := h.deploymentsCreate(ctx, &deploymentCreateRequest{SpaceID: nodes.DefaultSpaceID, Name: "web", Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: spec}); err != nil {
		t.Fatalf("create after undrain: %v", err)
	}
}

func TestAnEvictionWaitsForTheDeploymentsOfUsersAndTakesWhatTheNodeHeld(t *testing.T) {
	h, _ := newNodeSpacesHandler(t)
	node := acceptSecondaryNode(t, h.Store, "secondary-id")
	ctx := apigen.Context{Ctx: context.Background()}
	cfg, err := h.deploymentsCreate(ctx, &deploymentCreateRequest{SpaceID: nodes.DefaultSpaceID, Name: "web", Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: remoteDeploymentSpec("nginx", hostNetworking())})
	if err != nil {
		t.Fatalf("create: %v", err)
	}
	refused := refusalOf(t, h, ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{statetest.Evicted(h.Store, node.ID)}})
	if g := refused.Group; g == nil || g.Rule != apigen.GroupRule_GROUP_RULE_NODE_HAS_DEPLOYMENTS || len(g.Entities) != 1 || g.Entities[0].EntityID != cfg.Deployment.ID {
		t.Fatalf("evict with a deployment on the node = %+v, want rule 10 naming the deployment %d", refused, cfg.Deployment.ID)
	}
	if _, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{
		writeMutationOf(pq.Delete, deploymentEntity, cfg.Deployment.ID, seedVersion(h.Store, deploymentEntity, cfg.Deployment.ID), apigen.CoreEntityValueOneof{})}}); err != nil {
		t.Fatalf("the delete of the deployment of a node with no connection: %v", err)
	}
	if err := state.Write(h.Store, h.Store.Self(), func(q *pq.Queries, b *state.Block) error {
		b.Apply(ctx, pq.SecretKeyslotMutation(pq.Create,
			apigen.SecretKeyslot{SmkVersion: 1, WrappedSmk: []byte{1}, Nonce: []byte{2}, Wrapping: apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{MachineKey: &apigen.MachineKey{NodeID: node.ID}}}}))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	event, err := h.nodesEvict(ctx, node.ID)
	if err != nil || event.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED {
		t.Fatalf("evict: event=%+v err=%v", event, err)
	}
	for _, slot := range mustSlots(t, h.Store) {
		if slot.Wrapping.Value.MachineKey != nil && slot.Wrapping.Value.MachineKey.NodeID == node.ID {
			t.Fatalf("evicted node's machine keyslot still live: %+v", slot)
		}
	}
	if _, err := h.nodesDrain(ctx, node.ID, true); !errors.Is(err, NodeNotMemberErr) {
		t.Fatalf("drain evicted node: got %v, want NodeNotMemberErr", err)
	}
	exposure, err := h.PostV1NodesExposure(ctx, &apigen.NodeExposureRequest{Identifier: node.Identifier})
	if err != nil {
		t.Fatalf("exposure: %v", err)
	}
	if exposure.NodeID != node.ID || len(exposure.Deployments) != 0 {
		t.Fatalf("exposure = %+v, want the node %d with no deployment placed on it", exposure, node.ID)
	}
	if !enrollment.Evicted(enrollment.NodeEvictedErr) || enrollment.Evicted(NodeNotMemberErr) {
		t.Fatal("eviction classification must key on the 410 status alone")
	}
}

func TestEvictionRequiresNodeDelete(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin, spaceop := enforceCtx(1, false), enforceCtx(2, false)
	node := acceptSecondaryNode(t, h.Store, "secondary-id")
	if _, err := h.nodesEvict(spaceop, node.ID); !accessRefused(err) {
		t.Fatalf("space operator evict: got %v, want an access refusal", err)
	}
	if _, err := h.PostV1NodesExposure(spaceop, &apigen.NodeExposureRequest{Identifier: node.Identifier}); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("space operator exposure: got %v, want AccessDeniedErr", err)
	}
	if _, err := h.nodesDrain(spaceop, node.ID, true); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("space operator drain: got %v, want AccessDeniedErr", err)
	}
	if _, err := h.nodesEvict(admin, node.ID); err != nil {
		t.Fatalf("admin evict: %v", err)
	}
}

func mustSlots(t *testing.T, store *state.Engine) []apigen.SecretKeyslot {
	t.Helper()
	slots, err := store.Queries().ListSecretKeyslots(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	return slots
}

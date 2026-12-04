package webuihandler

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func TestAWriteSetsAPlainValueAndRepinsItsDeployments(t *testing.T) {
	h, node := newSecretLocalityHandler(t)
	ctx := apigen.Context{}
	created, err := h.plainValuesCreate(ctx, nodes.DefaultSpaceID, 0, "endpoint", "one")
	if err != nil {
		t.Fatal(err)
	}
	id := created.PlainValueID
	dep, err := h.deploymentsCreate(ctx, &deploymentCreateRequest{
		SpaceID: nodes.DefaultSpaceID, Name: "api",
		Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec:       plainValueEnvSpec("nginx", apigen.ValueRef{ID: id, Version: 1}),
	})
	if err != nil {
		t.Fatal(err)
	}
	pinned := func() uint32 {
		record := h.deploymentByID(dep.Deployment.ID)
		return record.Deployment.Spec.Container().Runtime.EnvVars["ENDPOINT"].Value.PlainValue.PlainValue.Version
	}

	repinned, err := apigen.DecodeDeployment(h.deploymentByID(dep.Deployment.ID).Deployment.Encode())
	if err != nil {
		t.Fatal(err)
	}
	if !values.RepinEnv(&repinned.Spec, values.PlainValueReference, id, created.ValueVersion+1) {
		t.Fatal("the deployment does not reference the plain value")
	}
	before, _ := h.Queries.LastBlockSeq(ctx)
	if _, err := h.PostV1Write(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{
		nextMutation(h, pq.Update, plainValueEntity, id, apigen.CoreEntityValueOneof{PlainValue: plainValueWith(h, id, func(p *apigen.PlainValue) { p.Value = "two" })}),
		nextMutation(h, pq.Update, deploymentEntity, repinned.ID, apigen.CoreEntityValueOneof{Deployment: repinned}),
	}}); err != nil {
		t.Fatal(err)
	}
	if after, _ := h.Queries.LastBlockSeq(ctx); after != before+1 {
		t.Fatalf("the set and its repin wrote blocks %d to %d, want one block", before, after)
	}
	if existing, _ := h.Queries.GetPlainValueRowByID(ctx, id); existing.ValueVersion != 2 || pinned() != 2 {
		t.Fatalf("after the set: value version %d, pin %d, want 2 and 2", existing.ValueVersion, pinned())
	}

	if err := deleteEntity(h, ctx, plainValueEntity, id); !errors.Is(err, deployments.ReferenceInUseErr) {
		t.Fatalf("delete of a pinned plain value = %v, want it refused as in use", err)
	}
	if err := deleteEntity(h, ctx, deploymentEntity, dep.Deployment.ID); err != nil {
		t.Fatal(err)
	}
	if err := deleteEntity(h, ctx, plainValueEntity, id); err != nil {
		t.Fatal(err)
	}
	if err := deleteEntity(h, ctx, plainValueEntity, id); !errors.Is(err, PlainValueNotFoundErr) {
		t.Fatalf("delete of a deleted plain value = %v, want not found", err)
	}
}

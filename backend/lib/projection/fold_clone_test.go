package projection

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func cloneTestDeployment(id, space uint64) *apigen.DeploymentRecord {
	return &apigen.DeploymentRecord{
		Deployment: apigen.Deployment{ID: id, SpaceID: space, Name: "web", Scheduling: apigen.DedicatedScheduling(false, testNode)},
		Metadata: apigen.WriteMetadata{
			Acceptance:  apigen.WriteAcceptance{BlockSeq: 1, Time: 1000},
			Authorship:  apigen.WriteAuthorship{Version: 1},
			CreatedTime: 1000,
		},
	}
}

func cloneTestInputs(deployments ...*apigen.DeploymentRecord) Inputs {
	return Inputs{Prefix: []byte("fd00:0:1::/48"), Nodes: []*apigen.Node{{ID: testNode}}, Deployments: deployments}
}

func TestFoldTreatsADeploymentCloneAsACreate(t *testing.T) {
	const source, clone, from, to = 7, 8, 10, 20
	entity := func(r *apigen.DeploymentRecord) apigen.CoreEntity {
		value := r.Deployment
		return apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: &value}}
	}
	moved := cloneTestDeployment(clone, to)
	moved.Metadata.Acceptance.BlockSeq = 2
	write := func(first apigen.Mutation) []apigen.Applied {
		return []apigen.Applied{
			{Mutation: first, Metadata: moved.Metadata},
			{Mutation: apigen.DeleteMutationOf(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, source)},
		}
	}
	cloned, created := NewFold(), NewFold()
	for _, f := range []*Fold{cloned, created} {
		f.Seed(1, cloneTestInputs(cloneTestDeployment(source, from)))
		f.Take()
	}
	before := cloned.Tree().Root()
	if err := cloned.Apply(2, write(apigen.CloneMutationOf(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, clone, source, entity(moved)))); err != nil {
		t.Fatal(err)
	}
	if err := created.Apply(2, write(apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, clone, entity(moved)))); err != nil {
		t.Fatal(err)
	}
	if cloned.Tree().Root() == before {
		t.Fatal("the clone and the delete of its source left the tree as it was")
	}
	if err := Diff(cloned, created); err != nil {
		t.Fatalf("a clone folds differently from a create: %v", err)
	}
	if cloned.Tree().Root() != created.Tree().Root() {
		t.Fatal("a clone and a create fold to different roots")
	}
	seeded := NewFold()
	seeded.Seed(2, cloneTestInputs(moved))
	if err := Diff(cloned, seeded); err != nil {
		t.Fatalf("the fold after a clone differs from a fold of the clone alone: %v", err)
	}
	if cloned.current[clone] == nil || cloned.current[source] != nil {
		t.Fatalf("the fold holds deployments %v, want the clone alone", cloned.current)
	}
	if got, want := len(cloned.Take().Nodes), len(created.Take().Nodes); got != want || got == 0 {
		t.Fatalf("the clone marked %d nodes dirty, the create %d", got, want)
	}
}

package webuihandler

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// A user may hold one deployment of a space and no value of it. Such a user
// keeps the references the deployment has and adds none.
func TestADeploymentWriteNeedsViewOfAReferenceItAdds(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	node := ensureTestNode(h.Store, "primary", "primary")
	admin := enforceCtx(1, false)
	secret, err := h.Secrets.Create("token", []byte("one"), apigen.UserAuthor(1), nodes.DefaultSpaceID, 0)
	if err != nil {
		t.Fatal(err)
	}
	plain, err := values.CreatePlainValue(h.Store, "level", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), "debug")
	if err != nil {
		t.Fatal(err)
	}
	plainRef := statetest.ValueVersions(h.Store, plain)[0].Ref
	secretRef := apigen.ValueRef{ID: secret.SecretID, Version: 1}
	withEnv := func(env map[string]apigen.EnvVar) apigen.DeploymentSpec {
		spec := remoteDeploymentSpec("nginx", virtualNetworking())
		spec.Workload.Value.Container.Runtime.EnvVars = env
		return spec
	}
	created, err := h.deploymentsCreate(admin, &apigen.DeploymentCreateRequest{
		Name: "api", SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec: withEnv(map[string]apigen.EnvVar{"TOKEN": secretEnv(secretRef)}),
	})
	if err != nil {
		t.Fatal(err)
	}

	const holder, creator = 4, 5
	for id, name := range map[uint64]string{holder: "holder", creator: "creator"} {
		users.Write(h.Store, &apigen.User{ID: id, Name: apigen.Some(name)})
	}
	grantDeploymentAccess(t, h, holder, nodes.DefaultSpaceID, created.Deployment.ID, false, vView, vUpdate)
	seq := created.BlockSeq()
	update := func(spec apigen.DeploymentSpec) error {
		t.Helper()
		next, err := h.deploymentsUpdate(enforceCtx(holder, false), &apigen.DeploymentUpdateRequest{
			DeploymentID: created.Deployment.ID, ExpectedBlockSeq: seq,
			Update: apigen.DeploymentUpdateRequestUpdateOneof{Spec: &apigen.SpecUpdate{Spec: spec}},
		})
		if err == nil {
			seq = next.BlockSeq()
		}
		return err
	}

	added := withEnv(map[string]apigen.EnvVar{"TOKEN": secretEnv(secretRef), "LEVEL": plainValueEnv(plainRef)})
	requireHostAccessDenied(t, update(added), "plain value")

	kept := withEnv(map[string]apigen.EnvVar{"TOKEN": secretEnv(secretRef)})
	kept.Workload.Value.Container.Version = "1.29"
	if err := update(kept); err != nil {
		t.Fatalf("an update that keeps the reference the deployment has: %v", err)
	}
	if _, err := h.Secrets.SetWithDeploymentUpdates(secret.SecretID, []byte("two"), apigen.UserAuthor(1), false, nil, nil); err != nil {
		t.Fatal(err)
	}
	repinned := withEnv(map[string]apigen.EnvVar{"TOKEN": secretEnv(apigen.ValueRef{ID: secret.SecretID, Version: 2})})
	if err := update(repinned); err != nil {
		t.Fatalf("an update that pins another version of a secret the deployment references: %v", err)
	}
	if err := update(withEnv(nil)); err != nil {
		t.Fatalf("an update that drops the reference: %v", err)
	}
	requireHostAccessDenied(t, update(kept), "secret")

	if _, err := h.Authz.CreateGrant(ruleGrant(holder, allowRule(apigen.AuthzSelector{
		Permissions: exactVerbs(vView),
		Spaces:      exactSpaces(nodes.DefaultSpaceID),
		EntityTypes: exactEntityTypes(ePlainValue),
		EntityRefs:  allEntityRefs(),
	})), h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	if err := update(withEnv(map[string]apigen.EnvVar{"LEVEL": plainValueEnv(plainRef)})); err != nil {
		t.Fatalf("an update that adds a plain value the user may view: %v", err)
	}
	requireHostAccessDenied(t, update(added), "secret")

	grantDeploymentAccess(t, h, creator, nodes.DefaultSpaceID, 0, false, vView, vCreate)
	create := func(name string, spec apigen.DeploymentSpec) error {
		_, err := h.deploymentsCreate(enforceCtx(creator, false), &apigen.DeploymentCreateRequest{
			Name: name, SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: spec,
		})
		return err
	}
	requireHostAccessDenied(t, create("with-secret", kept), "secret")
	if err := create("plain", withEnv(nil)); err != nil {
		t.Fatalf("a create that references nothing: %v", err)
	}
	if err := create("unknown", withEnv(map[string]apigen.EnvVar{"TOKEN": secretEnv(apigen.ValueRef{ID: 999, Version: 1})})); err == nil || errors.Is(err, AccessDeniedErr) {
		t.Fatalf("a create that references a secret that does not exist: %v, want the refusal of the write", err)
	}
}

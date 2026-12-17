package webuihandler

import (
	"bytes"
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
)

func TestMigrationReadinessIsForAClusterAdmin(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	for _, user := range []uint64{2, 3} {
		if _, err := h.GetV1MigrationReadiness(enforceCtx(user, false)); !errors.Is(err, AdminOnlyErr) {
			t.Fatalf("user %d reading the readiness: %v", user, err)
		}
		if _, err := h.PostV1MigrationPrepare(enforceCtx(user, false), &apigen.MigrationPrepareRequest{RootKey: "x"}); !errors.Is(err, AdminOnlyErr) {
			t.Fatalf("user %d preparing the migration: %v", user, err)
		}
	}
	grantAccessWrite(t, h, 2, true)
	agent := enforceCtx(2, true)
	if _, err := h.GetV1MigrationReadiness(agent); err != nil {
		t.Fatalf("a delegated cluster admin reading the readiness: %v", err)
	}
	if _, err := h.PostV1MigrationPrepare(agent, &apigen.MigrationPrepareRequest{RootKey: "x"}); !errors.Is(err, DelegationNotPermittedErr) {
		t.Fatalf("preparing the migration through an agent: %v", err)
	}
}

func TestAnAdminPreparesTheMigrationWithTheRootKey(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	prepare := func(code string) (*apigen.MigrationReadiness, error) {
		return h.PostV1MigrationPrepare(admin, &apigen.MigrationPrepareRequest{RootKey: code})
	}
	if _, err := prepare("anything"); !errors.Is(err, NoRootKeyErr) {
		t.Fatalf("with no root key: %v", err)
	}
	r, err := h.GetV1MigrationReadiness(admin)
	if err != nil || r.RootPrepared || r.Ready {
		t.Fatalf("before a root key the cluster reads %+v, %v", r, err)
	}
	rotated, err := h.PostV1RootKeyRotate(admin)
	if err != nil {
		t.Fatal(err)
	}
	r, err = h.GetV1MigrationReadiness(admin)
	if err != nil || !r.RootPrepared || !r.Ready {
		t.Fatalf("after a rotation the cluster reads %+v, %v", r, err)
	}
	made, _ := secrets.Founding(h.Queries)
	if _, err := prepare(rotated.RootKey + "A"); !errors.Is(err, InvalidRootKeyErr) {
		t.Fatalf("with a wrong root key: %v", err)
	}
	r, err = prepare(rotated.RootKey)
	if err != nil || !r.RootPrepared || !r.Ready {
		t.Fatalf("a preparation with the root key reads %+v, %v", r, err)
	}
	if again, _ := secrets.Founding(h.Queries); bytes.Equal(again.TenantID, made.TenantID) {
		t.Fatal("the preparation kept the founding before it")
	}
}

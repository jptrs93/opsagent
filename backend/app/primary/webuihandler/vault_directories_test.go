package webuihandler

import (
	"context"
	"errors"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
)

func testCtx(user *apigen.User) apigen.Context {
	return apigen.Context{Ctx: context.Background(), User: user}
}

func mustCreateDir(t *testing.T, h *Handler, user *apigen.User, spaceID, parentID uint64, name string) *apigen.VaultDirectory {
	t.Helper()
	dir, err := h.PostV1VaultDirectoriesCreate(testCtx(user), &apigen.VaultDirectoryCreateRequest{
		SpaceID: spaceID, ParentID: optID(parentID), Key: name,
	})
	if err != nil {
		t.Fatalf("PostV1VaultDirectoriesCreate(%q): %v", name, err)
	}
	return dir
}

func TestCreateSecretAndPlainValueInsideDirectory(t *testing.T) {
	h, user := newAuthTestHandler(t)
	dir := mustCreateDir(t, h, user, 1, 0, "postgres")
	if dir.SpaceID != 1 || idOf(dir.ParentID) != 0 {
		t.Fatalf("dir = %+v, want a root directory in space 1 created by %d", dir, user.ID)
	}

	secret, err := h.secretsCreate(testCtx(user), &apigen.SecretCreateRequest{
		Key: "password", Value: []byte("hunter2"), SpaceID: 1, VaultDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1SecretsCreate into directory: %v", err)
	}
	if idOf(secret.Value.Fs.DirectoryID) != dir.ID {
		t.Fatalf("secret directory = %d, want %d", idOf(secret.Value.Fs.DirectoryID), dir.ID)
	}

	plainValue, err := h.plainValuesCreate(testCtx(user), &apigen.PlainValueCreateRequest{
		Key: "host", Value: "db.internal", SpaceID: 1, VaultDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1PlainValuesCreate into directory: %v", err)
	}
	if idOf(plainValue.Value.Fs.DirectoryID) != dir.ID {
		t.Fatalf("config directory = %d, want %d", idOf(plainValue.Value.Fs.DirectoryID), dir.ID)
	}

	// The same name is free in the root: the sibling namespace is per directory.
	if _, err := h.secretsCreate(testCtx(user), &apigen.SecretCreateRequest{
		Key: "password", Value: []byte("other"), SpaceID: 1,
	}); err != nil {
		t.Fatalf("PostV1SecretsCreate same name at root: %v", err)
	}
	// But taken inside the directory, across types.
	if _, err := h.plainValuesCreate(testCtx(user), &apigen.PlainValueCreateRequest{
		Key: "password", Value: "x", SpaceID: 1, VaultDirectoryID: optID(dir.ID),
	}); !errors.Is(err, PlainValueAlreadyExistsErr) {
		t.Fatalf("config over sibling secret err = %v, want PlainValueAlreadyExistsErr", err)
	}
}

func TestCreateIntoMissingOrForeignDirectoryIsNotFound(t *testing.T) {
	h, user := newAuthTestHandler(t)
	if _, err := h.plainValuesCreate(testCtx(user), &apigen.PlainValueCreateRequest{
		Key: "host", Value: "x", SpaceID: 1, VaultDirectoryID: optID(999),
	}); !errors.Is(err, VaultDirectoryNotFoundErr) {
		t.Fatalf("create into missing directory err = %v, want VaultDirectoryNotFoundErr", err)
	}

	space, err := h.PostV1SpacesCreate(testCtx(user), &apigen.SpaceSetRequest{Name: "staging"})
	if err != nil {
		t.Fatalf("PostV1SpacesCreate: %v", err)
	}
	foreign := mustCreateDir(t, h, user, space.ID, 0, "tls")
	// A directory in another space does not exist from this space's viewpoint.
	if _, err := h.secretsCreate(testCtx(user), &apigen.SecretCreateRequest{
		Key: "cert", Value: []byte("pem"), SpaceID: 1, VaultDirectoryID: optID(foreign.ID),
	}); !errors.Is(err, VaultDirectoryNotFoundErr) {
		t.Fatalf("create into foreign-space directory err = %v, want VaultDirectoryNotFoundErr", err)
	}
}

func TestMoveSecretAndPlainValueBetweenDirectories(t *testing.T) {
	h, user := newAuthTestHandler(t)
	dir := mustCreateDir(t, h, user, 1, 0, "app")

	secret, err := h.secretsCreate(testCtx(user), &apigen.SecretCreateRequest{
		Key: "token", Value: []byte("v"), SpaceID: 1,
	})
	if err != nil {
		t.Fatalf("PostV1SecretsCreate: %v", err)
	}
	moved, err := h.secretsMove(testCtx(user), &apigen.SecretMoveRequest{
		SecretID: secret.SecretID, VaultDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1SecretsMove: %v", err)
	}
	if idOf(moved.Value.Fs.DirectoryID) != dir.ID {
		t.Fatalf("moved secret directory = %d, want %d", idOf(moved.Value.Fs.DirectoryID), dir.ID)
	}
	// The version index survives the move untouched.
	if len(statetest.ValueVersions(h.Store, moved)) != 1 || statetest.ValueVersions(h.Store, moved)[0].Ref != statetest.ValueVersions(h.Store, secret)[0].Ref {
		t.Fatalf("versions changed across the move: %+v vs %+v", statetest.ValueVersions(h.Store, moved), statetest.ValueVersions(h.Store, secret))
	}

	plainValue, err := h.plainValuesCreate(testCtx(user), &apigen.PlainValueCreateRequest{
		Key: "level", Value: "info", SpaceID: 1,
	})
	if err != nil {
		t.Fatalf("PostV1PlainValuesCreate: %v", err)
	}
	movedCfg, err := h.plainValuesMove(testCtx(user), &apigen.PlainValueMoveRequest{
		PlainValueID: plainValue.PlainValueID, VaultDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1PlainValuesMove: %v", err)
	}
	if idOf(movedCfg.Value.Fs.DirectoryID) != dir.ID {
		t.Fatalf("moved config directory = %d, want %d", idOf(movedCfg.Value.Fs.DirectoryID), dir.ID)
	}

	// A sibling with the same name blocks the move back out.
	if _, err := h.plainValuesCreate(testCtx(user), &apigen.PlainValueCreateRequest{
		Key: "level", Value: "root", SpaceID: 1,
	}); err != nil {
		t.Fatalf("PostV1PlainValuesCreate at root: %v", err)
	}
	if _, err := h.plainValuesMove(testCtx(user), &apigen.PlainValueMoveRequest{
		PlainValueID: plainValue.PlainValueID, VaultDirectoryID: optID(0),
	}); !errors.Is(err, PlainValueAlreadyExistsErr) {
		t.Fatalf("move onto taken name err = %v, want PlainValueAlreadyExistsErr", err)
	}
}

// A secret or a plain value moves to another space as a clone under a new id
// that holds the current value at version 1. One commit holds the clone and
// the delete of the old object. Directories still refuse.
func TestCrossSpaceValueMove(t *testing.T) {
	h, user := newAuthTestHandler(t)
	ctx := testCtx(user)
	other := mustSpace(t, h, "other")
	dir := mustCreateDir(t, h, user, 1, 0, "app")
	nested := mustCreateDir(t, h, user, 1, dir.ID, "conf")
	target := mustCreateDir(t, h, user, other.ID, 0, "in")

	secret, err := h.secretsCreate(ctx, &apigen.SecretCreateRequest{
		Key: "token", Value: []byte("v"), SpaceID: 1, VaultDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1SecretsCreate: %v", err)
	}
	if _, err := h.secretsSet(ctx, &apigen.SecretSetRequest{SecretID: secret.SecretID, Value: []byte("v2")}); err != nil {
		t.Fatalf("PostV1SecretsSet: %v", err)
	}
	plainValue, err := h.plainValuesCreate(ctx, &apigen.PlainValueCreateRequest{
		Key: "level", Value: "info", SpaceID: 1, VaultDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1PlainValuesCreate: %v", err)
	}

	next := watchCommits(t, h)
	movedSecret, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{
		SecretID: secret.SecretID, VaultDirectoryID: optID(target.ID), SpaceID: optID(other.ID),
	})
	if err != nil {
		t.Fatalf("cross-space secret move: %v", err)
	}
	assertMoveCommit(t, h, next(), secretType, secret.SecretID, movedSecret.SecretID)
	if movedSecret.SecretID == secret.SecretID || movedSecret.SpaceID() != other.ID || idOf(movedSecret.Value.Fs.DirectoryID) != target.ID ||
		movedSecret.Value.Fs.Key != "token" || movedSecret.ValueVersion != 1 {
		t.Fatalf("moved secret = %d %q in space %d dir %d at version %d, want a new id in space %d dir %d at version 1",
			movedSecret.SecretID, movedSecret.Value.Fs.Key, movedSecret.SpaceID(), idOf(movedSecret.Value.Fs.DirectoryID), movedSecret.ValueVersion, other.ID, target.ID)
	}
	if _, ok := secrets.Get(h.Store.Queries(), secret.SecretID); ok {
		t.Fatal("the old secret is still live after the move")
	}
	if versions := statetest.ValueVersions(h.Store, movedSecret); len(versions) != 1 {
		t.Fatalf("the clone holds %d versions, want the current value alone", len(versions))
	}
	// The clone is sealed under its own id, and the manager serves it and no
	// longer serves the old id.
	if revealed, err := h.PostV1SecretsReveal(ctx, &apigen.SecretRevealRequest{SecretID: movedSecret.SecretID, Version: 1}); err != nil || string(revealed.Value) != "v2" {
		t.Fatalf("reveal of the clone = %v, %v, want the current value", revealed, err)
	}
	if _, err := h.PostV1SecretsReveal(ctx, &apigen.SecretRevealRequest{SecretID: secret.SecretID, Version: 2}); !errors.Is(err, SecretNotFoundErr) {
		t.Fatalf("reveal of the old secret err = %v, want SecretNotFoundErr", err)
	}
	if meta, ok := h.Secrets.MetaByRef(apigen.ValueRef{ID: movedSecret.SecretID, Version: 1}); !ok || meta.SpaceID != other.ID {
		t.Fatalf("manager meta of the clone = %+v ok=%v, want space %d", meta, ok, other.ID)
	}
	for version := uint32(1); version <= 2; version++ {
		if _, ok := h.Secrets.MetaByRef(apigen.ValueRef{ID: secret.SecretID, Version: version}); ok {
			t.Fatalf("the manager still serves version %d of the old secret", version)
		}
	}

	next = watchCommits(t, h)
	movedValue, err := h.plainValuesMove(ctx, &apigen.PlainValueMoveRequest{
		PlainValueID: plainValue.PlainValueID, VaultDirectoryID: optID(0), SpaceID: optID(other.ID),
	})
	if err != nil {
		t.Fatalf("cross-space plain value move: %v", err)
	}
	assertMoveCommit(t, h, next(), plainValueType, plainValue.PlainValueID, movedValue.PlainValueID)
	if movedValue.PlainValueID == plainValue.PlainValueID || movedValue.SpaceID() != other.ID || idOf(movedValue.Value.Fs.DirectoryID) != 0 || movedValue.ValueVersion != 1 {
		t.Fatalf("moved plain value = %d in space %d dir %d at version %d, want a new id in space %d dir 0 at version 1",
			movedValue.PlainValueID, movedValue.SpaceID(), idOf(movedValue.Value.Fs.DirectoryID), movedValue.ValueVersion, other.ID)
	}
	if version, ok := values.GetPlainValueVersion(h.Store.Queries(), apigen.ValueRef{ID: movedValue.PlainValueID, Version: 1}); !ok || version.Value != "info" {
		t.Fatalf("the clone's value = %+v ok=%v, want info", version, ok)
	}
	if _, ok := values.GetPlainValue(h.Store.Queries(), plainValue.PlainValueID); ok {
		t.Fatal("the old plain value is still live after the move")
	}

	if _, err := h.PostV1VaultDirectoriesMove(ctx, &apigen.VaultDirectoryMoveRequest{
		DirectoryID: nested.ID, NewParentID: optID(0), SpaceID: optID(other.ID),
	}); !errors.Is(err, ValueSpaceMoveUnsupportedErr) {
		t.Fatalf("cross-space directory move err = %v, want ValueSpaceMoveUnsupportedErr", err)
	}
	if meta, ok := values.DirectoryMeta(h.Store.Queries(), nested.ID); !ok || idOf(meta.ParentID) != dir.ID || meta.SpaceID != 1 {
		t.Fatalf("directory = %+v after a rejected move, want space 1 parent %d", meta, dir.ID)
	}

	// Naming the row's own space is a directory move of the same secret: the
	// explorer sends the target space on every drop.
	same, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{
		SecretID: movedSecret.SecretID, VaultDirectoryID: optID(0), SpaceID: optID(other.ID),
	})
	if err != nil || same.SecretID != movedSecret.SecretID || idOf(same.Value.Fs.DirectoryID) != 0 || same.ValueVersion != 1 {
		t.Fatalf("same-space move with an explicit space = %+v, %v, want the same secret in the root", same, err)
	}
}

// A move rewrites every pin of the value to the clone at version 1, in the
// env vars and in an ingress certificate, and each rewritten deployment gets
// a new version. It is refused while a referrer could not follow, while a
// referrer pins an older version, when the key is taken in the destination,
// and for a value a cluster setting names. A refusal writes nothing.
func TestCrossSpaceValueMoveRewritesPinsOrIsRefused(t *testing.T) {
	h, user := newAuthTestHandler(t)
	ctx := testCtx(user)
	team, other := mustSpace(t, h, "team"), mustSpace(t, h, "other")
	seedDefaultDomainPolicy(t, h.Store)

	create := func(key string) *pq.SecretEvent {
		t.Helper()
		created, err := h.secretsCreate(ctx, &apigen.SecretCreateRequest{Key: key, Value: []byte(key), SpaceID: team.ID})
		if err != nil {
			t.Fatalf("PostV1SecretsCreate: %v", err)
		}
		return created
	}
	secret, certSecret := create("token"), create("cert")
	plainValue, err := h.plainValuesCreate(ctx, &apigen.PlainValueCreateRequest{Key: "level", Value: "info", SpaceID: team.ID})
	if err != nil {
		t.Fatalf("PostV1PlainValuesCreate: %v", err)
	}
	ref := func(id uint64) apigen.ValueRef { return apigen.ValueRef{ID: id, Version: 1} }

	spec := remoteDeploymentSpec("registry/web", virtualNetworking())
	spec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{
		"TOKEN": secretEnv(ref(secret.SecretID)),
		"LEVEL": plainValueEnv(ref(plainValue.PlainValueID)),
	}
	spec.Networking.Ingress = []apigen.Ingress{httpsIngress("web.test", 8080, secretCertSource(ref(certSecret.SecretID)))}
	web := createTestDeployment(h.Store, "node1", team.ID, "web", &spec)
	certOnly := remoteDeploymentSpec("registry/edge", virtualNetworking())
	certOnly.Networking.Ingress = []apigen.Ingress{httpsIngress("edge.test", 8080, secretCertSource(ref(certSecret.SecretID)))}
	edge := createTestDeployment(h.Store, "node1", team.ID, "edge", &certOnly)

	// Every pin is held from the team space, so nothing may move to another
	// team's space. The refusal names the deployments.
	before := globalSeq(t, h)
	for _, c := range []struct {
		typ       apigen.CoreEntityType
		id        uint64
		referrers []uint64
	}{
		{secretType, secret.SecretID, []uint64{web.Deployment.ID}},
		{plainValueType, plainValue.PlainValueID, []uint64{web.Deployment.ID}},
		{secretType, certSecret.SecretID, []uint64{web.Deployment.ID, edge.Deployment.ID}},
	} {
		preview := previewOf(t, h, ctx, c.typ, c.id, other.ID)
		refusedWith(t, preview, values.MoveReferencesOutsideSpaceErr, c.referrers...)
		var err error
		if c.typ == secretType {
			_, err = h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: c.id, SpaceID: optID(other.ID), ReferencingDeployments: preview.ReferencingDeployments})
		} else {
			_, err = h.plainValuesMove(ctx, &apigen.PlainValueMoveRequest{PlainValueID: c.id, SpaceID: optID(other.ID), ReferencingDeployments: preview.ReferencingDeployments})
		}
		if !errors.Is(err, values.MoveReferencesOutsideSpaceErr) || !strings.Contains(displayOf(err), `"web"`) {
			t.Fatalf("%v %d: move err = %v (%q), want %v naming the deployment", c.typ, c.id, err, displayOf(err), values.MoveReferencesOutsideSpaceErr)
		}
	}
	if _, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: secret.SecretID, SpaceID: optID(1)}); !errors.Is(err, ReferencingDeploymentsChangedErr) {
		t.Fatalf("a move without its referrer list: err = %v, want %v", err, ReferencingDeploymentsChangedErr)
	}
	if after := globalSeq(t, h); after != before {
		t.Fatalf("refused moves wrote: seq %d, was %d", after, before)
	}
	// A pinned value blocks deletion, and the refusal names the deployment.
	if err := h.PostV1SecretsDelete(ctx, &apigen.SecretDeleteRequest{SecretID: certSecret.SecretID}); !errors.Is(err, deployments.ReferenceInUseErr) {
		t.Fatalf("cert-referenced secret delete err = %v, want deployments.ReferenceInUseErr", err)
	}

	// Into the global space every referrer can follow.
	preview := previewOf(t, h, ctx, secretType, certSecret.SecretID, 1)
	if len(preview.Refusals) != 0 || len(preview.ReferencingDeployments) != 2 {
		t.Fatalf("preview of the certificate move = %+v", preview)
	}
	next := watchCommits(t, h)
	movedCert, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: certSecret.SecretID, SpaceID: optID(1), ReferencingDeployments: preview.ReferencingDeployments})
	if err != nil {
		t.Fatalf("certificate move to the global space: %v", err)
	}
	assertMoveCommit(t, h, next(), secretType, certSecret.SecretID, movedCert.SecretID,
		entityRef(deploymentType, web.Deployment.ID), entityRef(deploymentType, edge.Deployment.ID))
	for _, referrer := range []*apigen.DeploymentRecord{web, edge} {
		now := h.deploymentByID(referrer.Deployment.ID)
		cert := now.Deployment.Spec.Networking.Ingress[0].Config.Value.Https.CertSource.Value.Value.Secret.Secret
		if cert.SecretID != movedCert.SecretID || cert.Version != 1 {
			t.Fatalf("%s: certificate pin = %+v, want the clone %d at version 1", referrer.Deployment.Name, cert, movedCert.SecretID)
		}
		if now.Meta.Version != referrer.Meta.Version+1 || now.Meta.SpecVersion != referrer.Meta.SpecVersion+1 {
			t.Fatalf("%s: rewritten to v%d specV%d, want v%d specV%d", referrer.Deployment.Name, now.Meta.Version, now.Meta.SpecVersion, referrer.Meta.Version+1, referrer.Meta.SpecVersion+1)
		}
	}
	if token := h.deploymentByID(web.Deployment.ID).Deployment.Spec.Container().Runtime.EnvVars["TOKEN"].Value.Secret.Secret; token.SecretID != secret.SecretID {
		t.Fatalf("the move of one secret rewrote the pin of another: %+v", token)
	}

	preview = previewOf(t, h, ctx, plainValueType, plainValue.PlainValueID, 1)
	next = watchCommits(t, h)
	movedValue, err := h.plainValuesMove(ctx, &apigen.PlainValueMoveRequest{PlainValueID: plainValue.PlainValueID, SpaceID: optID(1), ReferencingDeployments: preview.ReferencingDeployments})
	if err != nil {
		t.Fatalf("plain value move to the global space: %v", err)
	}
	assertMoveCommit(t, h, next(), plainValueType, plainValue.PlainValueID, movedValue.PlainValueID, entityRef(deploymentType, web.Deployment.ID))
	if level := h.deploymentByID(web.Deployment.ID).Deployment.Spec.Container().Runtime.EnvVars["LEVEL"].Value.PlainValue.PlainValue; level.PlainValueID != movedValue.PlainValueID || level.Version != 1 {
		t.Fatalf("plain value pin = %+v, want the clone %d at version 1", level, movedValue.PlainValueID)
	}

	// A pin on a version that is not the current one cannot be rewritten.
	if _, err := h.secretsSet(ctx, &apigen.SecretSetRequest{SecretID: secret.SecretID, Value: []byte("next")}); err != nil {
		t.Fatalf("PostV1SecretsSet: %v", err)
	}
	preview = previewOf(t, h, ctx, secretType, secret.SecretID, 1)
	refusedWith(t, preview, values.MovePinsOldVersionErr, web.Deployment.ID)
	before = globalSeq(t, h)
	if _, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: secret.SecretID, SpaceID: optID(1), ReferencingDeployments: preview.ReferencingDeployments}); !errors.Is(err, values.MovePinsOldVersionErr) {
		t.Fatalf("move with a pin on an old version: err = %v, want %v", err, values.MovePinsOldVersionErr)
	}
	// The key is taken in the destination directory.
	if _, err := h.secretsCreate(ctx, &apigen.SecretCreateRequest{Key: "cert", Value: []byte("x"), SpaceID: team.ID}); err != nil {
		t.Fatalf("PostV1SecretsCreate: %v", err)
	}
	if _, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: movedCert.SecretID, SpaceID: optID(team.ID), ReferencingDeployments: previewOf(t, h, ctx, secretType, movedCert.SecretID, team.ID).ReferencingDeployments}); !errors.Is(err, SecretAlreadyExistsErr) {
		t.Fatalf("move onto a taken key: err = %v, want %v", err, SecretAlreadyExistsErr)
	}
	// A directory of another space is not a destination.
	foreign := mustCreateDir(t, h, user, other.ID, 0, "foreign")
	if _, err := h.plainValuesMove(ctx, &apigen.PlainValueMoveRequest{
		PlainValueID: movedValue.PlainValueID, VaultDirectoryID: optID(foreign.ID), SpaceID: optID(team.ID),
		ReferencingDeployments: previewOf(t, h, ctx, plainValueType, movedValue.PlainValueID, team.ID).ReferencingDeployments,
	}); !errors.Is(err, VaultDirectoryNotFoundErr) {
		t.Fatalf("move into a directory of another space: err = %v, want %v", err, VaultDirectoryNotFoundErr)
	}

	// A value that a cluster setting names stays in the global space.
	pinned, err := h.secretsCreate(ctx, &apigen.SecretCreateRequest{Key: "gh-token", Value: []byte("t"), SpaceID: 1})
	if err != nil {
		t.Fatalf("PostV1SecretsCreate: %v", err)
	}
	settings := h.SystemConfig.Snapshot().Settings
	settings.Repo.GithubToken = apigen.Some(secretRefOf(ref(pinned.SecretID)))
	if err := h.SystemConfig.UpdateSettingsInternal(settings); err != nil {
		t.Fatalf("UpdateSettingsInternal: %v", err)
	}
	before = globalSeq(t, h)
	if _, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: pinned.SecretID, SpaceID: optID(team.ID)}); !errors.Is(err, MoveReferencedBySettingsErr) || !strings.Contains(displayOf(err), "GitHub token") {
		t.Fatalf("settings-referenced secret move err = %v (%q), want %v naming the setting", err, displayOf(err), MoveReferencedBySettingsErr)
	}
	refusedWith(t, previewOf(t, h, ctx, secretType, pinned.SecretID, team.ID), MoveReferencedBySettingsErr)
	if after := globalSeq(t, h); after != before {
		t.Fatalf("refused moves wrote: seq %d, was %d", after, before)
	}
}

func TestMoveReservedSecretIsRejected(t *testing.T) {
	h, user := newAuthTestHandler(t)
	dir := mustCreateDir(t, h, user, 1, 0, "misc")

	// Reserved names cannot be created through the Manager at all, so seed one
	// directly at the storage layer the way install/restore-era rows exist.
	rec, err := secrets.CreateWithVersion(h.Store, "opendeploy.cluster-ca", 1, 0, 0,
		func(uint64) (secrets.SealedValue, error) {
			return secrets.SealedValue{SMKVersion: 1, Ciphertext: []byte{1}, Nonce: []byte{2}}, nil
		})
	if err != nil {
		t.Fatalf("seeding reserved secret: %v", err)
	}
	if _, err := h.secretsMove(testCtx(user), &apigen.SecretMoveRequest{
		SecretID: rec.SecretID, VaultDirectoryID: optID(dir.ID),
	}); !errors.Is(err, SecretReservedNameErr) {
		t.Fatalf("moving reserved secret err = %v, want SecretReservedNameErr", err)
	}
}

func TestRenameAndMoveDirectories(t *testing.T) {
	h, user := newAuthTestHandler(t)
	parent := mustCreateDir(t, h, user, 1, 0, "a")
	child := mustCreateDir(t, h, user, 1, parent.ID, "b")

	renamed, err := h.PostV1VaultDirectoriesRename(testCtx(user), &apigen.VaultDirectoryRenameRequest{
		DirectoryID: child.ID, NewKey: "c",
	})
	if err != nil {
		t.Fatalf("PostV1VaultDirectoriesRename: %v", err)
	}
	if renamed.Key != "c" || idOf(renamed.ParentID) != parent.ID {
		t.Fatalf("renamed = %+v, want name c under parent %d", renamed, parent.ID)
	}

	// The rename target namespace spans secrets, plain values, and directories.
	if _, err := h.plainValuesCreate(testCtx(user), &apigen.PlainValueCreateRequest{
		Key: "taken", Value: "x", SpaceID: 1, VaultDirectoryID: optID(parent.ID),
	}); err != nil {
		t.Fatalf("PostV1PlainValuesCreate: %v", err)
	}
	if _, err := h.PostV1VaultDirectoriesRename(testCtx(user), &apigen.VaultDirectoryRenameRequest{
		DirectoryID: child.ID, NewKey: "taken",
	}); !errors.Is(err, VaultDirectoryNameTakenErr) {
		t.Fatalf("rename onto sibling config err = %v, want VaultDirectoryNameTakenErr", err)
	}

	// A directory cannot be moved inside its own subtree.
	if _, err := h.PostV1VaultDirectoriesMove(testCtx(user), &apigen.VaultDirectoryMoveRequest{
		DirectoryID: parent.ID, NewParentID: optID(child.ID),
	}); !errors.Is(err, VaultDirectoryCycleErr) {
		t.Fatalf("cycle move err = %v, want VaultDirectoryCycleErr", err)
	}

	moved, err := h.PostV1VaultDirectoriesMove(testCtx(user), &apigen.VaultDirectoryMoveRequest{
		DirectoryID: child.ID, NewParentID: optID(0),
	})
	if err != nil {
		t.Fatalf("PostV1VaultDirectoriesMove to root: %v", err)
	}
	if idOf(moved.ParentID) != 0 {
		t.Fatalf("moved parent = %d, want the root", idOf(moved.ParentID))
	}
}

func TestDeleteDirectoryOnlyWhenEmpty(t *testing.T) {
	h, user := newAuthTestHandler(t)
	dir := mustCreateDir(t, h, user, 1, 0, "tmp")
	plainValue, err := h.plainValuesCreate(testCtx(user), &apigen.PlainValueCreateRequest{
		Key: "k", Value: "v", SpaceID: 1, VaultDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1PlainValuesCreate: %v", err)
	}

	if err := h.PostV1VaultDirectoriesDelete(testCtx(user), &apigen.VaultDirectoryDeleteRequest{
		DirectoryID: dir.ID,
	}); !errors.Is(err, VaultDirectoryNotEmptyErr) {
		t.Fatalf("delete of non-empty directory err = %v, want VaultDirectoryNotEmptyErr", err)
	}

	if _, err := h.plainValuesMove(testCtx(user), &apigen.PlainValueMoveRequest{PlainValueID: plainValue.PlainValueID}); err != nil {
		t.Fatalf("PostV1PlainValuesMove to root: %v", err)
	}
	if err := h.PostV1VaultDirectoriesDelete(testCtx(user), &apigen.VaultDirectoryDeleteRequest{
		DirectoryID: dir.ID,
	}); err != nil {
		t.Fatalf("delete of emptied directory: %v", err)
	}

	list, err := h.PostV1VaultDirectoriesList(testCtx(user))
	if err != nil {
		t.Fatalf("PostV1VaultDirectoriesList: %v", err)
	}
	for _, d := range list.Items {
		if d.ID == dir.ID {
			t.Fatalf("deleted directory still listed: %+v", d)
		}
	}
}

func TestGlobalStateIncludesVaultDirectories(t *testing.T) {
	h, user := newAuthTestHandler(t)
	dir := mustCreateDir(t, h, user, 1, 0, "app")

	msg, err := h.PostV1GlobalEvents(testCtx(user), &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatalf("PostV1GlobalEvents: %v", err)
	}
	dirs := foldOpening(msg)[apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY]
	if len(dirs) != 1 || dirs[dir.ID] == nil || dirs[dir.ID].Value.VaultDirectory.ID != dir.ID {
		t.Fatalf("bootstrap vault directories = %+v, want the one created", dirs)
	}
}

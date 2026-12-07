package state_test

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func plainValue(kind apigen.MutationKind, id uint64, version uint32, directory uint64, key, value string) apigen.Mutation {
	p := &apigen.PlainValue{ID: id, SpaceID: nodes.DefaultSpaceID, Fs: apigen.PlainValueFs{Key: key}, Value: value}
	if directory != 0 {
		p.Fs.DirectoryID = apigen.Some(directory)
	}
	return mutation(kind, plainValueT, id, version, apigen.CoreEntityValueOneof{PlainValue: p})
}

func valueVersion(t *testing.T, store *state.Engine, id uint64) uint32 {
	t.Helper()
	row, err := store.Queries().GetPlainValueRowByID(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	return row.ValueVersion
}

// pinning is a stopped deployment whose env var pins a version of the plain
// value.
func pinning(name string, nodeID, plainValueID uint64, version uint32) *apigen.Deployment {
	d := stopped(name, nodeID)
	d.Spec.Container().Runtime.EnvVars = map[string]apigen.EnvVar{
		"SETTING": {Value: apigen.EnvVarValueOneof{PlainValue: &apigen.PlainValueEnv{PlainValue: apigen.PlainValueRef{PlainValueID: plainValueID, Version: version}}}},
	}
	return d
}

func TestAPlainValueTakesAValueVersionWhenItsValueChanges(t *testing.T) {
	w, store := open(t)
	id := created(mustRun(t, w, plainValue(pq.Create, 0, 1, 0, "level", "info")), 0)
	if got := valueVersion(t, store, id); got != 1 {
		t.Fatalf("value version of a created plain value = %d, want 1", got)
	}
	mustRun(t, w, plainValue(pq.Update, id, 2, 0, "level", "debug"))
	if got := valueVersion(t, store, id); got != 2 {
		t.Fatalf("value version after a change of the value = %d, want 2", got)
	}
	folder := created(mustRun(t, w, dir(pq.Create, 0, 1, nodes.DefaultSpaceID, 0, "app")), 0)
	mustRun(t, w, plainValue(pq.Update, id, 3, folder, "log-level", "debug"))
	if got := valueVersion(t, store, id); got != 2 {
		t.Fatalf("value version after a rename and a move = %d, want 2", got)
	}
	refused(t, w, laws.ErrValueAlreadyExists, 0, plainValue(pq.Create, 0, 1, folder, "log-level", "x"))
	breaksValue(t, w, breaks(apigen.LawFileNameTrimmed, ".2.1"), plainValue(pq.Create, 0, 1, 0, " padded", "x"))
	refused(t, w, laws.ErrVaultDirectoryNotFound, 0, plainValue(pq.Create, 0, 1, 99, "other", "x"))
	mustRun(t, w, mutation(pq.Delete, plainValueT, id, 4, apigen.CoreEntityValueOneof{}))
	mustRun(t, w, plainValue(pq.Create, 0, 1, folder, "log-level", "x"))
}

func TestAPlainValueStaysInItsSpace(t *testing.T) {
	w, _ := open(t)
	other := created(mustRun(t, w, space(pq.Create, 0, 1, "other")), 0)
	elsewhere := created(mustRun(t, w, dir(pq.Create, 0, 1, other, 0, "app")), 0)
	id := created(mustRun(t, w, plainValue(pq.Create, 0, 1, 0, "level", "info")), 0)
	moved := &apigen.PlainValue{ID: id, SpaceID: other, Fs: apigen.PlainValueFs{Key: "level"}, Value: "info"}
	refused(t, w, laws.ErrValueSpaceMoveUnsupported, 0, mutation(pq.Update, plainValueT, id, 2, apigen.CoreEntityValueOneof{PlainValue: moved}))
	refused(t, w, laws.ErrValueSpaceMoveUnsupported, 0, plainValue(pq.Update, id, 2, elsewhere, "level", "info"))
	refused(t, w, laws.ErrVaultDirectoryNotFound, 0, plainValue(pq.Create, 0, 1, elsewhere, "second", "x"))
}

func TestOneWriteSetsAValueAndRepinsItsDeployments(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	id := created(mustRun(t, w, plainValue(pq.Create, 0, 1, 0, "level", "info")), 0)
	dep := created(mustRun(t, w, createDeployment(pinning("api", node.ID, id, 1))), 0)
	repin := func(version uint32) apigen.Mutation {
		return updateDeployment(t, w, dep, func(r *apigen.DeploymentRecord) {
			r.Deployment.Spec = pinning("api", node.ID, id, version).Spec
		})
	}
	// The version the write makes is the only new version a pin may name.
	refusedWith(t, w, "unknown plain value", repin(2))
	refusedWith(t, w, "unknown plain value", plainValue(pq.Update, id, 2, 0, "level", "debug"), repin(3))
	// A write that changes the key alone makes no value version.
	refusedWith(t, w, "unknown plain value", plainValue(pq.Update, id, 2, 0, "renamed", "info"), repin(2))

	mustRun(t, w, repin(2), plainValue(pq.Update, id, 2, 0, "level", "debug"))
	if got := valueVersion(t, store, id); got != 2 {
		t.Fatalf("value version = %d, want 2", got)
	}
	env := deploymentOf(t, store, dep).Deployment.Spec.Container().Runtime.EnvVars["SETTING"]
	if got := env.Value.PlainValue.PlainValue.Version; got != 2 {
		t.Fatalf("the deployment pins version %d, want 2", got)
	}
}

func TestAValueADeploymentPinsIsNotDeleted(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	id := created(mustRun(t, w, plainValue(pq.Create, 0, 1, 0, "level", "info")), 0)
	dep := created(mustRun(t, w, createDeployment(pinning("api", node.ID, id, 1))), 0)
	remove := mutation(pq.Delete, plainValueT, id, 2, apigen.CoreEntityValueOneof{})
	refusedWith(t, w, "Plain value still in use: referenced by deployment global / primary / api", remove)
	// The write is judged by the state it leaves: the deployment that drops
	// its pin and the delete of the value are one write.
	mustRun(t, w, remove, updateDeployment(t, w, dep, func(r *apigen.DeploymentRecord) {
		r.Deployment.Spec = stopped("api", node.ID).Spec
	}))
}

func TestAValueTheClusterSettingsNameIsNotDeleted(t *testing.T) {
	w, store := open(t)
	id := created(mustRun(t, w, plainValue(pq.Create, 0, 1, 0, "bucket", "backups")), 0)
	ctx := context.Background()
	if err := state.Write(store, store.Self(), func(_ *pq.Queries, b *state.Block) error {
		config := &apigen.SystemConfig{Settings: *systemconfig.DefaultSettings(systemconfig.Initial{}), NetworkUlaPrefix: []byte{0xfd, 1, 2, 3, 4, 5}}
		config.Settings.Backup.S3Bucket.Value.Value = apigen.StringSettingValueValueOneof{PlainValueRef: &apigen.PlainValueRef{PlainValueID: id, Version: 1}}
		b.Apply(ctx, pq.SystemConfigMutation(pq.Create, config))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	refusedWith(t, w, "Plain value still in use: referenced by cluster settings (backup S3 bucket)",
		mutation(pq.Delete, plainValueT, id, 2, apigen.CoreEntityValueOneof{}))
}

// storedContent puts a row of content in the content store and returns an
// asset that names it.
func storedContent(store *state.Engine, key string) apigen.Asset {
	sum := sha256.Sum256([]byte(key))
	assets.InsertAssetStoreRow(store.Queries(), "content-"+key, hex.EncodeToString(sum[:]), int64(len(key)), 1, 0)
	return apigen.Asset{Fs: apigen.AssetFs{Key: key}, SpaceID: nodes.DefaultSpaceID, SizeBytes: uint64(len(key)), Sha256: sum[:], StorageKey: "content-" + key}
}

func createAsset(t *testing.T, store *state.Engine, key string) *pq.AssetEvent {
	t.Helper()
	id, err := statetest.WriteAsset(store, storedContent(store, key))
	if err != nil {
		t.Fatal(err)
	}
	asset, _ := assets.GetAsset(store.Queries(), id)
	return asset
}

func asset(kind apigen.MutationKind, a apigen.Asset, version uint32) apigen.Mutation {
	return mutation(kind, assetT, a.ID, version, apigen.CoreEntityValueOneof{Asset: &a})
}

func TestAnAssetNamesContentTheStoreHolds(t *testing.T) {
	w, store := open(t)
	ctx := context.Background()
	notStored := againstGroup(apigen.GroupRule_GROUP_RULE_ASSET_CONTENT_NOT_STORED)

	fresh := storedContent(store, "nginx.conf")
	noRow := fresh
	noRow.StorageKey = "no-such-key"
	wantClass(t, "a create that names a key the store does not hold", rejected(t, w, asset(pq.Create, noRow, 1)), notStored)
	otherHash := fresh
	otherHash.Sha256 = bytes.Repeat([]byte{7}, 32)
	wantClass(t, "a create that states another hash than the store holds", rejected(t, w, asset(pq.Create, otherHash, 1)), notStored)
	otherSize := fresh
	otherSize.SizeBytes++
	wantClass(t, "a create that states another size than the store holds", rejected(t, w, asset(pq.Create, otherSize, 1)), notStored)
	assets.InsertAssetStoreRow(store.Queries(), "staging", "", 0, 0, 0)
	staging := fresh
	staging.StorageKey, staging.SizeBytes, staging.Sha256 = "staging", 0, make([]byte, 32)
	wantClass(t, "a create that names an upload that is not finished", rejected(t, w, asset(pq.Create, staging, 1)), notStored)
	refused(t, w, laws.ErrAssetContentMissing, 0, asset(pq.Create, noRow, 1))

	a := fresh
	a.ID = created(mustRun(t, w, asset(pq.Create, fresh, 1)), 0)
	row, err := store.Queries().GetAssetRowByID(ctx, a.ID)
	if err != nil || row.Key != "nginx.conf" || row.ValueVersion != 1 {
		t.Fatalf("asset row after a create = %+v, %v", row, err)
	}
	wantClass(t, "an update that states the asset as it is", rejected(t, w, asset(pq.Update, a, 2)),
		againstGroup(apigen.GroupRule_GROUP_RULE_UNCHANGED))

	next := storedContent(store, "second content")
	next.ID, next.Fs = a.ID, a.Fs
	missing := next
	missing.StorageKey = "no-such-key"
	wantClass(t, "an update that names a key the store does not hold", rejected(t, w, asset(pq.Update, missing, 2)), notStored)
	mustRun(t, w, asset(pq.Update, next, 2))
	row, err = store.Queries().GetAssetRowByID(ctx, a.ID)
	if err != nil || row.ValueVersion != 2 {
		t.Fatalf("asset row after other content = %+v, %v, want value version 2", row, err)
	}
	for version, want := range map[uint32]string{1: fresh.StorageKey, 2: next.StorageKey} {
		v, err := store.Queries().GetAssetVersion(ctx, apigen.ValueRef{ID: a.ID, Version: version})
		if err != nil || v.StorageKey != want {
			t.Fatalf("value version %d = %+v, %v, want the content %s", version, v, err, want)
		}
	}

	if _, err := w.run(apigen.UserAuthor(1), []apigen.Mutation{asset(pq.Create, storedContent(store, "denied"), 1)}); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("a create by an author with no permission = %v, want a denial", err)
	}
}

func TestAnAssetIsRenamedMovedAndDeleted(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	first := createAsset(t, store, "nginx.conf")
	createAsset(t, store, "other.conf")
	a := first.Value
	a.ID = first.AssetID

	taken := a
	taken.Fs.Key = "other.conf"
	refused(t, w, laws.ErrAssetAlreadyExists, 0, asset(pq.Update, taken, 2))
	invalid := a
	invalid.Fs.Key = "bad/name"
	breaksValue(t, w, breaks(apigen.LawFileNameNoSeparator, ".2.1"), asset(pq.Update, invalid, 2))

	folder := created(mustRun(t, w, mutation(pq.Create, assetDirectoryT, 0, 1, apigen.CoreEntityValueOneof{
		AssetDirectory: &apigen.AssetDirectory{SpaceID: nodes.DefaultSpaceID, Key: "conf"},
	})), 0)
	renamed := a
	renamed.Fs = apigen.AssetFs{Key: "site.conf", DirectoryID: apigen.Some(folder)}
	mustRun(t, w, asset(pq.Update, renamed, 2))
	row, err := store.Queries().GetAssetRowByID(context.Background(), a.ID)
	if err != nil || row.Key != "site.conf" || row.DirectoryID != folder || row.ValueVersion != 1 {
		t.Fatalf("asset row after a rename and a move = %+v, %v", row, err)
	}

	d := stopped("web", node.ID)
	d.Spec.Container().Runtime.AssetMounts = []apigen.AssetMount{{
		Asset: apigen.AssetRef{AssetID: a.ID, Version: 1}, ContainerPath: "/etc/nginx/nginx.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY,
	}}
	dep := created(mustRun(t, w, createDeployment(d)), 0)
	remove := mutation(pq.Delete, assetT, a.ID, 3, apigen.CoreEntityValueOneof{})
	refusedWith(t, w, "Asset still in use: referenced by deployment global / primary / web", remove)
	mustRun(t, w, deleteDeployment(w, dep), remove)
}

func TestASecretIsDeletedThroughAWrite(t *testing.T) {
	w, store := open(t)
	seal := func(uint64) (secrets.SealedValue, error) {
		return secrets.SealedValue{SMKVersion: 1, Ciphertext: []byte("sealed"), Nonce: []byte("nonce")}, nil
	}
	sec, err := secrets.CreateWithVersion(store, "token", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), seal)
	if err != nil {
		t.Fatal(err)
	}
	internal, err := secrets.CreateWithVersion(store, laws.InternalSecretPrefix+"key", 0, 0, store.Self(), seal)
	if err != nil {
		t.Fatal(err)
	}
	remove := func(id uint64) apigen.Mutation {
		return mutation(pq.Delete, secretT, id, w.Version(secretT, id), apigen.CoreEntityValueOneof{})
	}
	refused(t, w, laws.ErrValueNotFound, 0, remove(999))
	if _, err := w.run(apigen.UserAuthor(1), []apigen.Mutation{remove(sec.SecretID)}); err == nil {
		t.Fatal("a delete without a permission was accepted")
	}
	mustRun(t, w, remove(sec.SecretID))
	if _, ok := secrets.Get(store.Queries(), sec.SecretID); ok {
		t.Fatal("the secret is still held after its delete")
	}
	// A secret of an internal name is the primary's own.
	mustRun(t, w, remove(internal.SecretID))
}

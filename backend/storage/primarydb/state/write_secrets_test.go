package state_test

import (
	"bytes"
	"context"
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	secretValue     = apigen.OperationGroup_OPERATION_GROUP_SECRET_VALUE
	secretPlacement = apigen.OperationGroup_OPERATION_GROUP_SECRET_PLACEMENT
)

// newSecret is the create of a secret of the default space that states its
// value.
func newSecret(key, value string) apigen.Mutation {
	return statetest.SecretValueWrite(nil, apigen.Secret{SpaceID: nodes.DefaultSpaceID, Fs: apigen.SecretFs{Key: key}}, []byte(value))
}

// sealedOf is the secret as the state holds it, with the value version it
// is at.
func sealedOf(t *testing.T, store *state.Engine, id uint64) (apigen.Secret, uint32) {
	t.Helper()
	ctx := context.Background()
	row, err := store.Queries().GetSecretRowByID(ctx, id)
	if err != nil {
		t.Fatal(err)
	}
	version, err := store.Queries().GetSecretVersion(ctx, apigen.ValueRef{ID: id, Version: row.ValueVersion})
	if err != nil {
		t.Fatal(err)
	}
	return pq.SecretEntity(row, version), row.ValueVersion
}

// pinningSecret is a stopped deployment whose env var pins a version of the
// secret.
func pinningSecret(name string, nodeID, secretID uint64, version uint32) *apigen.Deployment {
	d := stopped(name, nodeID)
	d.Spec = *statetest.EnvRefSpec(nil, map[string]apigen.ValueRef{"TOKEN": {ID: secretID, Version: version}})
	return d
}

func TestASecretIsCreatedWithTheValueItsWriteStatesSealed(t *testing.T) {
	w, store := open(t)
	statetest.SealInTheClear(store)
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	id := created(mustRun(t, w.in(secretValue), newSecret("token", "one")), 0)
	held, version := sealedOf(t, store, id)
	if version != 1 || !bytes.Equal(held.Sealed.Value.Ciphertext, []byte("one")) || held.Fs.Key != "token" {
		t.Fatalf("the secret after its create = %+v at value version %d", held, version)
	}
	block := <-sub
	statetest.AssertBlockMatchesLog(t, store, block)
	for m := range block.Mutations() {
		if s := m.Entity().Value.Secret; s == nil || len(s.Value) != 0 || !s.Sealed.Present {
			t.Fatalf("the event of the create holds %+v, want the secret with its sealed value alone", s)
		}
	}

	in := w.in(secretValue)
	refused(t, in, laws.ErrValueAlreadyExists, 0, newSecret("token", "two"))
	breaksValue(t, in, breaks(apigen.LawFileNameNoSeparator, ".2.1"), newSecret("bad/name", "v"))
	elsewhere := newSecret("other", "v")
	elsewhere.Body.Payload.Value.Value.Secret.Fs.DirectoryID = apigen.Some(uint64(999))
	refused(t, in, laws.ErrVaultDirectoryNotFound, 0, elsewhere)
	// A secret is not created or given a value through the group of entity
	// writes.
	refused(t, w, state.ErrNotWritable, 0, newSecret("plain", "v"))
}

func TestAWriteOfASecretValueIsOneSecretThatStatesItsValue(t *testing.T) {
	w, store := open(t)
	statetest.SealInTheClear(store)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	in := w.in(secretValue)
	id := created(mustRun(t, in, newSecret("token", "one")), 0)
	dep := created(mustRun(t, w, createDeployment(pinningSecret("api", node.ID, id, 1))), 0)
	set := func(value string) apigen.Mutation {
		return statetest.SecretValueWrite(store, apigen.Secret{ID: id}, []byte(value))
	}
	repin := func(version uint32) apigen.Mutation {
		return updateDeployment(t, w, dep, func(r *apigen.DeploymentRecord) {
			r.Deployment.Spec = pinningSecret("api", node.ID, id, version).Spec
		})
	}
	shape := state.ErrSecretValueShape
	refused(t, in, shape, 0, set(""))
	sealed := set("two")
	sealed.Body.Payload.Value.Value.Secret.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: 1, Ciphertext: []byte("x"), Nonce: []byte{1}})
	refused(t, in, shape, 0, sealed)
	refused(t, in, shape, 0, repin(1), set("two"))
	refused(t, in, shape, 1, set("two"), newSecret("second", "v"))
	refused(t, in, shape, 0, newSecret("second", "v"), repin(1))
	refused(t, in, shape, 0, mutation(pq.Delete, secretT, id, w.Version(secretT, id), apigen.CoreEntityValueOneof{}))
	refused(t, in, shape, 1, set("two"), createDeployment(pinningSecret("other", node.ID, id, 1)))
	stale := set("two")
	stale.Header.Version++
	refused(t, in, state.ErrVersion, 0, stale)

	// The version the write makes is the only new version a pin may name.
	refusedWith(t, in, "unknown secret", set("two"), repin(3))
	// A write that is refused for a deployment seals nothing.
	sealed = repin(2)
	sealed.Header.Version++
	seals := 0
	store.SetSecretSealer(func(_ uint64, value []byte) (apigen.SealedSecret, bool) {
		seals++
		return apigen.SealedSecret{SmkVersion: 1, Ciphertext: bytes.Clone(value), Nonce: []byte{1}}, true
	})
	refused(t, in, state.ErrVersion, 1, set("two"), sealed)
	if seals != 0 {
		t.Fatalf("a refused write sealed %d values", seals)
	}
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	mustRun(t, in, set("two"), repin(2))
	block := <-sub
	statetest.AssertBlockMatchesLog(t, store, block)
	if got := []int{len(mutationsOf(block, secretT)), len(mutationsOf(block, deploymentT))}; got[0] != 1 || got[1] != 1 || seals != 1 {
		t.Fatalf("the block of the write holds %d secret and %d deployment mutations after %d seals, want one of each", got[0], got[1], seals)
	}
	held, version := sealedOf(t, store, id)
	if version != 2 || !bytes.Equal(held.Sealed.Value.Ciphertext, []byte("two")) {
		t.Fatalf("the secret after its set = %+v at value version %d", held, version)
	}
	if got := statetest.DeploymentEnvRef(t, deploymentOf(t, store, dep), "TOKEN", true); got != (apigen.ValueRef{ID: id, Version: 2}) {
		t.Fatalf("the deployment pins %v, want version 2", got)
	}
	if first, err := store.Queries().GetSecretVersion(context.Background(), apigen.ValueRef{ID: id, Version: 1}); err != nil || !bytes.Equal(first.Ciphertext, []byte("one")) {
		t.Fatalf("the first value version after the set = %+v, %v", first, err)
	}
}

func TestASecretValueIsNotWrittenWhileTheSecretsAreLocked(t *testing.T) {
	w, store := open(t)
	in := w.in(secretValue)
	refused(t, in, state.ErrSecretsLocked, 0, newSecret("token", "one"))
	store.SetSecretSealer(func(uint64, []byte) (apigen.SealedSecret, bool) { return apigen.SealedSecret{}, false })
	refused(t, in, state.ErrSecretsLocked, 0, newSecret("token", "one"))
	statetest.SealInTheClear(store)
	first := created(mustRun(t, in, newSecret("token", "one")), 0)
	if second := created(mustRun(t, in, newSecret("other", "one")), 0); second != first+1 {
		t.Fatalf("ids = %d then %d: a refused create took an id", first, second)
	}
}

func TestThePlaceOfASecretChangesAndItsValueStays(t *testing.T) {
	w, store := open(t)
	statetest.SealInTheClear(store)
	in := w.in(secretPlacement)
	id := created(mustRun(t, w.in(secretValue), newSecret("token", "one")), 0)
	created(mustRun(t, w.in(secretValue), newSecret("taken", "v")), 0)
	place := func(change func(*apigen.Secret)) apigen.Mutation {
		m := statetest.SecretPlacementWrite(store, id, func(*apigen.SecretFs) {})
		change(m.Body.Payload.Value.Value.Secret)
		return m
	}
	rename := func(key string) apigen.Mutation { return place(func(s *apigen.Secret) { s.Fs.Key = key }) }

	shape := state.ErrSecretPlacementShape
	refused(t, in, shape, 0, place(func(s *apigen.Secret) { s.Fs.Key = "next"; s.Value = []byte("two") }))
	refused(t, in, shape, 0, place(func(s *apigen.Secret) {
		s.Fs.Key = "next"
		s.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: 1, Ciphertext: []byte("x"), Nonce: []byte{1}})
	}))
	refused(t, in, shape, 0, newSecret("second", "v"))
	refused(t, in, shape, 0, mutation(pq.Delete, secretT, id, w.Version(secretT, id), apigen.CoreEntityValueOneof{}))
	refused(t, in, state.ErrUnchanged, 0, place(func(*apigen.Secret) {}))
	refused(t, in, laws.ErrValueAlreadyExists, 0, rename("taken"))
	refused(t, in, laws.ErrValueSpaceMoveUnsupported, 0, place(func(s *apigen.Secret) { s.SpaceID = 0 }))
	refused(t, in, laws.ErrVaultDirectoryNotFound, 0, place(func(s *apigen.Secret) { s.Fs.DirectoryID = apigen.Some(uint64(999)) }))
	breaksValue(t, in, breaks(apigen.LawFileNameNoSeparator, ".2.1"), rename("bad/name"))
	stale := rename("renamed")
	stale.Header.Version++
	refused(t, in, state.ErrVersion, 0, stale)
	// A rename is not a write of the group of entity writes.
	refused(t, w, state.ErrNotWritable, 0, rename("renamed"))

	other := created(mustRun(t, w, space(pq.Create, 0, 1, "team")), 0)
	foreign := created(mustRun(t, w, dir(pq.Create, 0, 1, other, 0, "theirs")), 0)
	refused(t, in, laws.ErrValueSpaceMoveUnsupported, 0, place(func(s *apigen.Secret) { s.Fs.DirectoryID = apigen.Some(foreign) }))

	before, _ := sealedOf(t, store, id)
	folder := created(mustRun(t, w, dir(pq.Create, 0, 1, nodes.DefaultSpaceID, 0, "prod")), 0)
	mustRun(t, in, place(func(s *apigen.Secret) { s.Fs = apigen.SecretFs{Key: "renamed", DirectoryID: apigen.Some(folder)} }))
	after, version := sealedOf(t, store, id)
	if version != 1 || after.Fs.Key != "renamed" || after.Fs.DirectoryID != apigen.Some(folder) {
		t.Fatalf("the secret after its rename and its move = %+v at value version %d", after, version)
	}
	if !bytes.Equal(after.Sealed.Value.Ciphertext, before.Sealed.Value.Ciphertext) || !bytes.Equal(after.Sealed.Value.Nonce, before.Sealed.Value.Nonce) {
		t.Fatal("a write of the place of a secret changed its sealed value")
	}
	// The locked secrets do not stop a write that states no value.
	store.SetSecretSealer(func(uint64, []byte) (apigen.SealedSecret, bool) { return apigen.SealedSecret{}, false })
	mustRun(t, in, rename("again"))
}

func TestASecretOfAnInternalNameIsThePrimarysOwn(t *testing.T) {
	w, store := open(t)
	statetest.SealInTheClear(store)
	internal := statetest.SecretValueWrite(nil, apigen.Secret{Fs: apigen.SecretFs{Key: laws.InternalSecretPrefix + "key"}}, []byte("one"))
	id := created(mustRun(t, w.in(secretValue), internal), 0)
	mustRun(t, w.in(secretValue), statetest.SecretValueWrite(store, apigen.Secret{ID: id}, []byte("two")))
	if _, version := sealedOf(t, store, id); version != 2 {
		t.Fatalf("value version = %d, want 2", version)
	}
	if _, err := w.in(secretValue).run(apigen.UserAuthor(1), []apigen.Mutation{statetest.SecretValueWrite(store, apigen.Secret{ID: id}, []byte("three"))}); err == nil {
		t.Fatal("a user with no permission gave an internal secret a value")
	}
}

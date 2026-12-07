package state_test

import (
	"context"
	"errors"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// writes runs entity writes against an engine. A write of the node of the
// primary holds every permission, and a user holds what its grants give:
// none here.
type writes struct {
	Engine *state.Engine
	// Group is the operation group of the writes, the group of entity
	// writes when it is not set.
	Group apigen.OperationGroup
}

// in is the writes of an operation group against the same engine.
func (w *writes) in(group apigen.OperationGroup) *writes {
	return &writes{Engine: w.Engine, Group: group}
}

func (w *writes) Version(t apigen.CoreEntityType, id uint64) uint32 {
	md, err := w.Engine.Queries().MetadataOf(context.Background(), t, id)
	if err != nil {
		panic(err)
	}
	if md == nil {
		return 1
	}
	return md.Authorship.Version + 1
}

func (w *writes) run(author apigen.Author, ms []apigen.Mutation) ([]apigen.Applied, error) {
	ctx := context.Background()
	group := w.Group
	if group == apigen.OperationGroup_OPERATION_GROUP_UNSPECIFIED {
		group = apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES
	}
	receipt, err := w.Engine.Submit(ctx, state.Operation{Author: author, Group: group, Mutations: ms}).Wait(ctx)
	if err != nil {
		return nil, err
	}
	return receipt.Applied, nil
}

const (
	spaceT             = apigen.CoreEntityType_CORE_ENTITY_SPACE
	deploymentT        = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	nodeT              = apigen.CoreEntityType_CORE_ENTITY_NODE
	secretT            = apigen.CoreEntityType_CORE_ENTITY_SECRET
	plainValueT        = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	assetT             = apigen.CoreEntityType_CORE_ENTITY_ASSET
	assetDirectoryT    = apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY
	systemConfigT      = apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG
	networkPolicyT     = apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY
	spaceDomainPolicyT = apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY
	nodeAccessPolicyT  = apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY
	grantT             = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT
	grantTemplateT     = apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE
	userT              = apigen.CoreEntityType_CORE_ENTITY_USER
)

const dirT = apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY

func open(t *testing.T) (*writes, *state.Engine) {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { store.Close() })
	store.OnFatal = func(_ context.Context, err error) { panic(err) }
	return &writes{Engine: store}, store
}

func mutation(kind apigen.MutationKind, typ apigen.CoreEntityType, id uint64, version uint32, v apigen.CoreEntityValueOneof) apigen.Mutation {
	m := apigen.Mutation{Header: apigen.MutationHeader{EntityType: typ, Kind: kind, EntityID: id, Version: version}}
	if kind != pq.Delete {
		m.Body.Payload = apigen.Some(apigen.CoreEntity{Value: v})
	}
	return m
}

func space(kind apigen.MutationKind, id uint64, version uint32, name string) apigen.Mutation {
	return mutation(kind, spaceT, id, version, apigen.CoreEntityValueOneof{Space: &apigen.Space{ID: id, Name: name}})
}

func dir(kind apigen.MutationKind, id uint64, version uint32, spaceID, parent uint64, key string) apigen.Mutation {
	d := &apigen.VaultDirectory{ID: id, SpaceID: spaceID, Key: key}
	if parent != 0 {
		d.ParentID = apigen.Some(parent)
	}
	return mutation(kind, dirT, id, version, apigen.CoreEntityValueOneof{VaultDirectory: d})
}

func mustRun(t *testing.T, w *writes, ms ...apigen.Mutation) []apigen.Applied {
	t.Helper()
	applied, err := w.run(w.Engine.Self(), ms)
	if err != nil {
		t.Fatalf("write: %v", err)
	}
	return applied
}

func refused(t *testing.T, w *writes, want error, index int, ms ...apigen.Mutation) {
	t.Helper()
	before := lastBlock(t, w.Engine)
	_, err := w.run(w.Engine.Self(), ms)
	var refusal *state.OperationError
	if !errors.As(err, &refusal) || !errors.Is(err, want) || refusal.Refusals[0].Index != index {
		t.Fatalf("write error = %v, want mutation %d refused with %v", err, index, want)
	}
	if after := lastBlock(t, w.Engine); after != before {
		t.Fatalf("a refused write moved the last block from %d to %d", before, after)
	}
	if err := w.Engine.CheckProjection(context.Background()); err != nil {
		t.Fatalf("a refused write left the state held in memory changed: %v", err)
	}
}

func lastBlock(t *testing.T, store *state.Engine) int64 {
	t.Helper()
	seq, err := store.Queries().LastBlockSeq(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	return seq
}

func TestACreateTakesTheNextIDAndVersionOne(t *testing.T) {
	w, store := open(t)
	applied := mustRun(t, w, space(pq.Create, 0, 1, "team"))
	id := applied[0].Mutation.EntityID()
	got, err := store.Queries().GetSpace(context.Background(), id)
	if err != nil || got.Name != "team" || got.ID != id {
		t.Fatalf("stored space = %+v, %v", got, err)
	}
	if v := applied[0].Metadata.Authorship.Version; v != 1 {
		t.Fatalf("version = %d, want 1", v)
	}
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestAnUpdateStatesTheVersionAfterTheOneTheEntityIsAt(t *testing.T) {
	w, _ := open(t)
	id := mustRun(t, w, space(pq.Create, 0, 1, "team"))[0].Mutation.EntityID()
	refused(t, w, state.ErrVersion, 0, space(pq.Update, id, 3, "crew"))
	refused(t, w, state.ErrVersion, 0, space(pq.Update, id, 1, "crew"))
	applied := mustRun(t, w, space(pq.Update, id, 2, "crew"))
	if v := applied[0].Metadata.Authorship.Version; v != 2 {
		t.Fatalf("version = %d, want 2", v)
	}
	refused(t, w, state.ErrVersion, 0, space(pq.Update, id, 2, "band"))
	refused(t, w, state.ErrVersion, 0, mutation(pq.Delete, spaceT, id, 2, apigen.CoreEntityValueOneof{}))
	mustRun(t, w, mutation(pq.Delete, spaceT, id, 3, apigen.CoreEntityValueOneof{}))
}

func TestEntityLocalRulesRefuseBeforeAnyLookup(t *testing.T) {
	w, _ := open(t)
	breaksValue(t, w, breaks(apigen.LawLabelTrimmed, ".2"), space(pq.Create, 0, 1, " team"))
	breaksValue(t, w, breaks(apigen.LawLabelNotEmpty, ".2"), space(pq.Create, 0, 1, ""))
	refused(t, w, state.ErrShape, 0, space(pq.Create, 0, 2, "team"))
	refused(t, w, state.ErrShape, 0, space(pq.Create, 9, 1, "team"))
	refused(t, w, state.ErrShape, 0, mutation(pq.Update, spaceT, 5, 2, apigen.CoreEntityValueOneof{VaultDirectory: &apigen.VaultDirectory{ID: 5}}))
	refused(t, w, state.ErrNotWritable, 0, mutation(pq.Update, apigen.CoreEntityType_CORE_ENTITY_INSTANCE, 5, 2, apigen.CoreEntityValueOneof{Instance: &apigen.Instance{ID: 5}}))
	breaksValue(t, w, breaks(apigen.LawFileNameNoSeparator, ".3"), dir(pq.Create, 0, 1, 1, 0, "a/b"))
}

// breaksValue runs a write that is refused for the value laws it breaks,
// before the engine reads any state.
func breaksValue(t *testing.T, w *writes, want string, ms ...apigen.Mutation) {
	t.Helper()
	before := lastBlock(t, w.Engine)
	_, err := w.run(w.Engine.Self(), ms)
	var refusal *state.OperationError
	if !errors.As(err, &refusal) || !errors.Is(err, state.ErrValue) || !refusal.Complete {
		t.Fatalf("write error = %v, want a refusal for every value law the write breaks", err)
	}
	wantClass(t, "value laws", rejected(t, w, ms...), want)
	if after := lastBlock(t, w.Engine); after != before {
		t.Fatalf("a refused write moved the last block from %d to %d", before, after)
	}
}

func TestAnUpdateThatChangesNothingIsRefused(t *testing.T) {
	w, _ := open(t)
	id := mustRun(t, w, space(pq.Create, 0, 1, "team"))[0].Mutation.EntityID()
	refused(t, w, state.ErrUnchanged, 0, space(pq.Update, id, 2, "team"))
}

func TestASeededSpaceIsNotWritten(t *testing.T) {
	w, _ := open(t)
	refused(t, w, laws.ErrSpaceInvalid, 0, space(pq.Update, 1, 2, "renamed"))
	refused(t, w, laws.ErrSpaceInvalid, 0, mutation(pq.Delete, spaceT, 1, 2, apigen.CoreEntityValueOneof{}))
}

func TestAWriteNeedsThePermissionOfEachMutation(t *testing.T) {
	w, _ := open(t)
	id := mustRun(t, w, space(pq.Create, 0, 1, "team"))[0].Mutation.EntityID()
	if _, err := w.run(apigen.UserAuthor(2), []apigen.Mutation{space(pq.Create, 0, 1, "other")}); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("create without permission = %v, want state.ErrDenied", err)
	}
	if _, err := w.run(apigen.UserAuthor(2), []apigen.Mutation{space(pq.Update, id, 2, "other")}); !errors.Is(err, laws.ErrSpaceNotFound) {
		t.Fatalf("update of a space the author cannot view = %v, want laws.ErrSpaceNotFound", err)
	}
}

func TestANameIsUniqueInTheStateAWriteLeaves(t *testing.T) {
	w, _ := open(t)
	applied := mustRun(t, w, space(pq.Create, 0, 1, "a"), space(pq.Create, 0, 1, "b"))
	a, b := applied[0].Mutation.EntityID(), applied[1].Mutation.EntityID()
	if a == b {
		t.Fatalf("two creates of one write took one id %d", a)
	}
	refused(t, w, state.ErrSpaceNameTaken, 0, space(pq.Create, 0, 1, "a"))
	refused(t, w, state.ErrSpaceNameTaken, 0, space(pq.Create, 0, 1, "c"), space(pq.Create, 0, 1, "c"))
	refused(t, w, state.ErrSpaceNameTaken, 0, space(pq.Update, a, 2, "b"))
	// A swap has no order in which every step is valid. The state it leaves is.
	mustRun(t, w, space(pq.Update, a, 2, "b"), space(pq.Update, b, 2, "a"))
	// A name that a delete of the same write frees is free.
	mustRun(t, w, mutation(pq.Delete, spaceT, a, 3, apigen.CoreEntityValueOneof{}), space(pq.Create, 0, 1, "b"))
}

func TestAReferenceNamesAnEntityThatExistsInTheStateAWriteLeaves(t *testing.T) {
	w, _ := open(t)
	team := mustRun(t, w, space(pq.Create, 0, 1, "team"))[0].Mutation.EntityID()
	refused(t, w, laws.ErrSpaceNotFound, 0, dir(pq.Create, 0, 1, 99, 0, "certs"))
	certs := mustRun(t, w, dir(pq.Create, 0, 1, team, 0, "certs"))[0].Mutation.EntityID()

	var inUse *state.InUseError
	_, err := w.run(w.Engine.Self(), []apigen.Mutation{mutation(pq.Delete, spaceT, team, 2, apigen.CoreEntityValueOneof{})})
	if !errors.As(err, &inUse) || inUse.Uses[dirT] != 1 {
		t.Fatalf("delete of a space that holds a directory = %v, want it refused as in use by one vault directory", err)
	}

	inner := mustRun(t, w, dir(pq.Create, 0, 1, team, certs, "prod"))[0].Mutation.EntityID()
	refused(t, w, laws.ErrVaultDirectoryNotEmpty, 0, mutation(pq.Delete, dirT, certs, 2, apigen.CoreEntityValueOneof{}))
	// The directory, what it holds and the space go in one write.
	mustRun(t, w,
		mutation(pq.Delete, dirT, certs, 2, apigen.CoreEntityValueOneof{}),
		mutation(pq.Delete, dirT, inner, 2, apigen.CoreEntityValueOneof{}),
		mutation(pq.Delete, spaceT, team, 2, apigen.CoreEntityValueOneof{}),
	)
}

func TestADirectoryHoldsNoCycleAndStaysInItsSpace(t *testing.T) {
	w, _ := open(t)
	other := mustRun(t, w, space(pq.Create, 0, 1, "other"))[0].Mutation.EntityID()
	applied := mustRun(t, w, dir(pq.Create, 0, 1, 1, 0, "a"), dir(pq.Create, 0, 1, 1, 0, "b"), dir(pq.Create, 0, 1, other, 0, "c"))
	a, b, c := applied[0].Mutation.EntityID(), applied[1].Mutation.EntityID(), applied[2].Mutation.EntityID()

	breaksValue(t, w, breaks(apigen.LawVaultDirectoryNotOwnParent, ".4"), dir(pq.Update, a, 2, 1, a, "a"))
	refused(t, w, laws.ErrVaultDirectoryCycle, 0, dir(pq.Update, a, 2, 1, b, "a"), dir(pq.Update, b, 2, 1, a, "b"))
	refused(t, w, laws.ErrValueSpaceMoveUnsupported, 0, dir(pq.Update, a, 2, 1, c, "a"))
	refused(t, w, laws.ErrValueSpaceMoveUnsupported, 0, dir(pq.Update, a, 2, other, 0, "a"))
	refused(t, w, laws.ErrVaultDirectoryNotFound, 0, dir(pq.Create, 0, 1, 1, c, "d"))
	refused(t, w, laws.ErrValueAlreadyExists, 0, dir(pq.Update, b, 2, 1, 0, "a"))

	mustRun(t, w, dir(pq.Update, a, 2, 1, b, "a"))
	refused(t, w, laws.ErrVaultDirectoryCycle, 0, dir(pq.Update, b, 2, 1, a, "b"))
}

func TestOneWriteIsOneEventOfItsAuthor(t *testing.T) {
	w, store := open(t)
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	mustRun(t, w, space(pq.Create, 0, 1, "a"), space(pq.Create, 0, 1, "b"))
	block := <-sub
	statetest.AssertBlockMatchesLog(t, store, block)
	if n := len(block.Core.Value.Events); n != 1 || len(block.Core.Value.Events[0].Mutations) != 2 {
		t.Fatalf("block = %+v, want one event of two mutations", block)
	}
}

package secrets

import (
	"context"
	"database/sql"
	"errors"
	"net/netip"
	"path/filepath"
	"reflect"
	"slices"
	"testing"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func openTestStore(t *testing.T) *state.Engine {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	return store
}

func testSealFunc(value byte) SealFunc {
	return func(uint64) (SealedValue, error) {
		return SealedValue{SMKVersion: 1, Ciphertext: []byte{value}, Nonce: []byte{value}}, nil
	}
}

func expectedSeqs(records ...*apigen.DeploymentRecord) []apigen.DeploymentExpectedBlockSeq {
	var out []apigen.DeploymentExpectedBlockSeq
	for _, r := range records {
		out = append(out, apigen.DeploymentExpectedBlockSeq{DeploymentID: r.Deployment.ID, ExpectedBlockSeq: r.BlockSeq()})
	}
	return out
}

func mutationsOf(block *apigen.Block, typ apigen.CoreEntityType) []*apigen.Mutation {
	var out []*apigen.Mutation
	for m := range block.Mutations() {
		if m.Type() == typ {
			out = append(out, m)
		}
	}
	return out
}

func latestDeploymentEvent(t *testing.T, store *state.Engine, id uint64) *apigen.DeploymentRecord {
	t.Helper()
	return erru.Must(store.Queries().GetLatestDeployment(context.Background(), id))
}

func TestInsertSecretAtomicallyUpdatesAllHistoricalReferences(t *testing.T) {
	store := openTestStore(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")

	first, err := CreateWithVersion(store, "token", nodes.DefaultSpaceID, 0, store.Self(), testSealFunc(1))
	if err != nil {
		t.Fatal(err)
	}
	second, _, err := appendVersionWithDeploymentUpdates(store, first.SecretID, store.Self(), testSealFunc(2), false, nil, nil)
	if err != nil {
		t.Fatal(err)
	}
	create := func(name string, secret apigen.ValueRef) *apigen.DeploymentRecord {
		return statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, name, node.ID, statetest.EnvRefSpec(nil, map[string]apigen.ValueRef{"TOKEN": secret}))
	}
	firstDeployment := create("first", first.ref())
	secondDeployment := create("second", second.ref())

	third, updatedIDs, err := appendVersionWithDeploymentUpdates(store, first.SecretID, store.Self(), testSealFunc(3), true, expectedSeqs(firstDeployment, secondDeployment), nil)
	if err != nil {
		t.Fatalf("insert secret with deployment updates: %v", err)
	}
	if third.Version != 3 || len(updatedIDs) != 2 {
		t.Fatalf("secret = %+v, updated deployments = %v", third, updatedIDs)
	}
	if got := statetest.DeploymentEnvRef(t, latestDeploymentEvent(t, store, firstDeployment.Deployment.ID), "TOKEN", true); got != third.ref() {
		t.Fatalf("first deployment secret ref = %v, want %v", got, third.ref())
	}
	if got := statetest.DeploymentEnvRef(t, latestDeploymentEvent(t, store, secondDeployment.Deployment.ID), "TOKEN", true); got != third.ref() {
		t.Fatalf("second deployment secret ref = %v, want %v", got, third.ref())
	}

	_, _, err = appendVersionWithDeploymentUpdates(store, first.SecretID, store.Self(), testSealFunc(4), true, expectedSeqs(latestDeploymentEvent(t, store, firstDeployment.Deployment.ID)), nil)
	if !errors.Is(err, values.ErrReferencingDeploymentsChanged) {
		t.Fatalf("incomplete update error = %v, want ErrReferencingDeploymentsChanged", err)
	}
	if rows := ListVersionRecords(store.Queries()); len(rows) != 3 {
		t.Fatalf("secret rows after rollback = %d, want 3", len(rows))
	}
}

func TestRotationIgnoresDeletedDeploymentReferences(t *testing.T) {
	store := openTestStore(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")

	first, err := CreateWithVersion(store, "pgpassword", nodes.DefaultSpaceID, 0, store.Self(), testSealFunc(1))
	if err != nil {
		t.Fatal(err)
	}
	create := func(name string) *apigen.DeploymentRecord {
		return statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, name, node.ID, statetest.EnvRefSpec(nil, map[string]apigen.ValueRef{"POSTGRES_PASSWORD": first.ref()}))
	}
	original := create("original")
	live := create("live")
	statetest.DeleteDeployment(store, apigen.Context{}, original.Deployment.ID)

	second, updatedIDs, err := appendVersionWithDeploymentUpdates(store, first.SecretID, store.Self(), testSealFunc(2), true, expectedSeqs(live), nil)
	if err != nil {
		t.Fatalf("rotation rejected: %v", err)
	}
	if len(updatedIDs) != 1 || updatedIDs[0] != live.Deployment.ID {
		t.Fatalf("updated deployments = %v, want only %d", updatedIDs, live.Deployment.ID)
	}
	if got := statetest.DeploymentEnvRef(t, latestDeploymentEvent(t, store, live.Deployment.ID), "POSTGRES_PASSWORD", true); got != second.ref() {
		t.Fatalf("live deployment secret ref = %v, want %v", got, second.ref())
	}
	if _, err := store.Queries().GetLatestDeployment(context.Background(), original.Deployment.ID); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("deleted deployment still live: %v", err)
	}
	tombstones := erru.Must(store.Queries().ListDeletedDeployments(context.Background()))
	if len(tombstones) != 1 || tombstones[0].Last.Deployment.ID != original.Deployment.ID || !tombstones[0].Deleted.Deleted {
		t.Fatalf("deleted listing = %+v", tombstones)
	}
	tombstone := tombstones[0].Last
	if got := statetest.DeploymentEnvRef(t, tombstone, "POSTGRES_PASSWORD", true); got != first.ref() {
		t.Fatalf("tombstone secret ref = %v, want it left at %v", got, first.ref())
	}
	if tombstone.Version() != original.Version() {
		t.Fatalf("tombstone = v%d, want v%d", tombstone.Version(), original.Version())
	}
}

func TestRotationChecksExpectedSeqsBeforeSealingAndPreservesRenames(t *testing.T) {
	store := openTestStore(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	secret, err := CreateWithVersion(store, "token", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(1))
	if err != nil {
		t.Fatal(err)
	}
	first := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "first", node.ID, statetest.EnvRefSpec(nil, map[string]apigen.ValueRef{"TOKEN": secret.ref()}))
	second := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "second", node.ID, statetest.EnvRefSpec(nil, map[string]apigen.ValueRef{"TOKEN": secret.ref()}))
	renamed := statetest.RenameDeployment(store, apigen.Context{}, second.Deployment.ID, "renamed")
	if renamed.BlockSeq() <= second.BlockSeq() {
		t.Fatal("test requires the rename to advance the deployment's block")
	}
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	sealed := false
	seal := func(id uint64) (SealedValue, error) {
		sealed = true
		return testSealFunc(2)(id)
	}
	expected := expectedSeqs(first, second)
	ctx := context.Background()
	seqBefore := erru.Must(store.Queries().LastBlockSeq(ctx))
	before := statetest.Snapshot(t, store.Queries())
	_, _, err = appendVersionWithDeploymentUpdates(store, secret.SecretID, apigen.UserAuthor(1), seal, true, expected, nil)
	if !errors.Is(err, values.ErrReferencingDeploymentsChanged) || sealed {
		t.Fatalf("stale rotation: err=%v, sealed=%v", err, sealed)
	}
	if erru.Must(store.Queries().LastBlockSeq(ctx)) != seqBefore || !reflect.DeepEqual(before, statetest.Snapshot(t, store.Queries())) || len(ListVersionRecords(store.Queries())) != 1 {
		t.Fatal("stale rotation changed state, the last block or sealed rows")
	}
	select {
	case <-sub:
		t.Fatal("stale rotation published")
	default:
	}
	expected[1].ExpectedBlockSeq = renamed.BlockSeq()
	rotated, ids, err := appendVersionWithDeploymentUpdates(store, secret.SecretID, apigen.UserAuthor(1), seal, true, expected, nil)
	if err != nil || !sealed || len(ids) != 2 {
		t.Fatalf("valid rotation: err=%v, sealed=%v, ids=%v", err, sealed, ids)
	}
	current := latestDeploymentEvent(t, store, second.Deployment.ID)
	if current.Deployment.Name != "renamed" || current.Version() != renamed.Version()+1 || statetest.DeploymentEnvRef(t, current, "TOKEN", true) != rotated.ref() {
		t.Fatalf("rotation lost the latest deployment state: %+v", current)
	}
	statetest.AssertBlockMatchesLog(t, store, <-sub)
}

func TestTransactionUpdateIncludesRotationAndAllDeploymentEvents(t *testing.T) {
	store := openTestStore(t)
	store.HoldScheduler(true)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	secret, err := CreateWithVersion(store, "password", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(1))
	if err != nil {
		t.Fatal(err)
	}
	var deployments []*apigen.DeploymentRecord
	for _, name := range []string{"one", "two"} {
		deployments = append(deployments, statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, name, node.ID, statetest.EnvRefSpec(nil, map[string]apigen.ValueRef{"PASSWORD": secret.ref()})))
	}
	seqBefore := erru.Must(store.Queries().LastBlockSeq(context.Background()))
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	if _, _, err = appendVersionWithDeploymentUpdates(store, secret.SecretID, apigen.UserAuthor(1), testSealFunc(2), true, expectedSeqs(deployments...), nil); err != nil {
		t.Fatal(err)
	}
	update := <-sub
	statetest.AssertBlockMatchesLog(t, store, update)
	secretMutations := mutationsOf(update, apigen.CoreEntityType_CORE_ENTITY_SECRET)
	deploymentMutations := mutationsOf(update, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
	if update.BlockSeq != seqBefore+1 || len(slices.Collect(update.Mutations())) != 3 || len(secretMutations) != 1 || len(deploymentMutations) != 2 {
		t.Fatalf("incomplete transaction: %+v", update)
	}
	sealed := secretMutations[0].Entity().Value.Secret.Sealed
	if !sealed.Present || len(sealed.Value.Ciphertext) == 0 || sealed.Value.SmkVersion == 0 {
		t.Fatalf("secret mutation = %+v, want the sealed value on the payload", secretMutations[0].Entity().Value.Secret)
	}
	rotated, ok := Get(store.Queries(), secretMutations[0].EntityID())
	if !ok {
		t.Fatal("the rotated secret is missing")
	}
	pin := apigen.ValueRef{ID: rotated.SecretID, Version: rotated.ValueVersion}
	if pin != (apigen.ValueRef{ID: secret.SecretID, Version: 2}) {
		t.Fatalf("published pin = %v, want version 2 of secret %d", pin, secret.SecretID)
	}
	for _, m := range deploymentMutations {
		d := latestDeploymentEvent(t, store, m.EntityID())
		published := &apigen.DeploymentRecord{Deployment: *m.Entity().Value.Deployment}
		if d.BlockSeq() != update.BlockSeq || m.Kind() != apigen.MutationKind_MUTATION_KIND_UPDATE || statetest.DeploymentEnvRef(t, published, "PASSWORD", true) != pin || statetest.DeploymentEnvRef(t, d, "PASSWORD", true) != pin {
			t.Fatalf("deployment was not frozen with rotation: %+v", m)
		}
	}
	select {
	case extra := <-sub:
		t.Fatalf("transaction published twice: %+v", extra)
	default:
	}
}

func TestSecretSoftDeleteHidesRowAndFreesName(t *testing.T) {
	store := openTestStore(t)
	sec, err := CreateWithVersion(store, "token", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(1))
	if err != nil {
		t.Fatalf("create secret: %v", err)
	}
	if err := state.Write(store, apigen.UserAuthor(1), func(_ *pq.Queries, b *state.Block) error {
		b.Apply(context.Background(), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET, sec.SecretID))
		return nil
	}); err != nil {
		t.Fatalf("delete secret: %v", err)
	}
	if _, ok := IDByName(store.Queries(), nodes.DefaultSpaceID, "token"); ok {
		t.Fatal("deleted secret still resolves by name")
	}
	if got := ListVersionRecords(store.Queries()); len(got) != 0 {
		t.Fatalf("deleted secret leaked %d records into the manager load", len(got))
	}
	if _, err := CreateWithVersion(store, "token", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(2)); err != nil {
		t.Fatalf("recreate secret with freed name: %v", err)
	}
}

func TestACreateWhoseSealFailsTakesNoID(t *testing.T) {
	store := openTestStore(t)
	first, err := CreateWithVersion(store, "first", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(1))
	if err != nil {
		t.Fatal(err)
	}
	refused := errors.New("no key")
	if _, err := CreateWithVersion(store, "unsealed", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), func(uint64) (SealedValue, error) { return SealedValue{}, refused }); !errors.Is(err, refused) {
		t.Fatalf("a create whose seal fails = %v, want %v", err, refused)
	}
	second, err := CreateWithVersion(store, "second", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), testSealFunc(2))
	if err != nil || second.SecretID != first.SecretID+1 {
		t.Fatalf("the create after a failed seal = secret %d, %v, want %d: a failed create takes no id", second.SecretID, err, first.SecretID+1)
	}
}

package state

import (
	"context"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type cloneForTest struct {
	typ           apigen.CoreEntityType
	source, clone uint64
}

func cloneEveryMovableKindForTest(s *Engine, ctx apigen.Context, to uint64, deployment, secret, plainValue, asset uint64) []cloneForTest {
	var clones []cloneForTest
	commitForTest(s, ctx.Author(), func(q *pq.Queries, b *Block) error {
		clones = nil
		var ms []pq.Mutation
		next := func(typ apigen.CoreEntityType, source uint64) (uint64, error) {
			id, err := q.NextEntityID(ctx, typ)
			clones = append(clones, cloneForTest{typ, source, id})
			return id, err
		}

		current, err := q.GetLatestDeployment(ctx, deployment)
		if err != nil {
			return err
		}
		id, err := q.NextDeploymentID(ctx)
		if err != nil {
			return err
		}
		clones = append(clones, cloneForTest{apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, deployment, id})
		def := current.Deployment
		def.ID, def.SpaceID = id, to
		ms = append(ms, pq.CloneMutation(pq.DeploymentMutation(pq.Create, &def), deployment), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, deployment))

		secretRow, secretVersion, err := currentSecretForTest(ctx, q, secret)
		if err != nil {
			return err
		}
		if id, err = next(apigen.CoreEntityType_CORE_ENTITY_SECRET, secret); err != nil {
			return err
		}
		sealed := pq.SecretEntity(secretRow, secretVersion)
		sealed.SpaceID = to
		ms = append(ms, pq.CloneMutation(pq.SecretMutation(pq.Create, id, sealed), secret), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET, secret))

		value, err := currentPlainValueForTest(ctx, q, plainValue)
		if err != nil {
			return err
		}
		if id, err = next(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, plainValue); err != nil {
			return err
		}
		value.SpaceID = to
		ms = append(ms, pq.CloneMutation(pq.PlainValueMutation(pq.Create, id, value), plainValue), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, plainValue))

		assetRow, err := q.GetAssetRowByID(ctx, asset)
		if err != nil {
			return err
		}
		assetVersion, err := q.GetAssetVersion(ctx, apigen.ValueRef{ID: assetRow.ID, Version: assetRow.ValueVersion})
		if err != nil {
			return err
		}
		if id, err = next(apigen.CoreEntityType_CORE_ENTITY_ASSET, asset); err != nil {
			return err
		}
		content := pq.AssetEntity(assetRow, assetVersion)
		content.SpaceID = to
		ms = append(ms, pq.CloneMutation(pq.AssetMutation(pq.Create, id, content), asset), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_ASSET, asset))

		b.Apply(ctx, ms...)
		return nil
	})
	return clones
}

func TestACloneAndTheDeleteOfItsSourceInOneCommit(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	s := Open(dbPath)
	defer s.Close()
	ctx := apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: 1}}
	node := testNode(s, "node-a")
	team := createSpaceForTest(s, "team")
	deployment := mustCreateDeploymentForNodeRunning(s, ctx, defaultSpaceID, "web", node.ID, false, testSpecWithVersion("v1"))
	updateDeploymentSpec(s, ctx, deployment.Deployment.ID, testSpecWithVersion("v2"))
	secret := createSecretForTest(s, "token")
	appendSecretVersionForTest(s, secret, []byte{5})
	plainValue := createPlainValueForTest(s, "level", "one")
	writePlainValueForTest(s, plainValue, pq.Update, "two")
	setAssetByKeyForTest(s, "bundle", []byte("x"))
	asset := setAssetByKeyForTest(s, "bundle", []byte("xy"))

	sub, unsub := subscribePublished(s)
	defer unsub()
	clones := cloneEveryMovableKindForTest(s, ctx, team.ID, deployment.Deployment.ID, secret, plainValue, asset.AssetID)
	block := <-sub
	assertBlockMatchesLog(t, s, block)
	if block.Reported.Present || len(block.Core.Value.Events) != 1 || !reflect.DeepEqual(block.Core.Value.Events[0].Header.AuthorOf(), ctx.Author()) {
		t.Fatalf("the clones and the deletes are not one event of the user: %+v", block.Block)
	}
	header, mutations := &block.Core.Value.Events[0].Header, block.Core.Value.Events[0].Mutations
	if len(mutations) != 2*len(clones) || len(clones) != 4 {
		t.Fatalf("the block published %d mutations for %d clones", len(mutations), len(clones))
	}
	for i, c := range clones {
		cloned, deleted := &mutations[2*i], &mutations[2*i+1]
		if source, ok := cloned.SourceID(); cloned.Kind() != apigen.MutationKind_MUTATION_KIND_CLONE || !ok || source != c.source || cloned.Type() != c.typ || cloned.EntityID() != c.clone {
			t.Fatalf("%v: published clone = %+v, want %d made from %d", c.typ, cloned, c.clone, c.source)
		}
		if deleted.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE || deleted.Type() != c.typ || deleted.EntityID() != c.source {
			t.Fatalf("%v: published delete = %+v, want the delete of %d", c.typ, deleted, c.source)
		}
		md := block.rows[entityKey{c.typ, c.clone}]
		if md.CreatedTime != header.Time || md.BlockSeq() != block.BlockSeq || md.Authorship.Version != 1 || cloned.Header.Version != 1 {
			t.Fatalf("%v: the clone does not start at version 1 under the block: %+v", c.typ, md)
		}
		latest := erru.Must(s.q.LatestMutation(ctx, c.typ, c.clone))
		if source, ok := latest.SourceID(); !ok || source != c.source {
			t.Fatalf("%v: the log holds %+v for the clone", c.typ, latest)
		}
		if latest := erru.Must(s.q.LatestMutation(ctx, c.typ, c.source)); latest.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE {
			t.Fatalf("%v: the log holds %+v for the source", c.typ, latest)
		}
	}

	live := snapshotFold(t, s.q)
	for _, c := range clones {
		if live[c.typ][c.source] != nil {
			t.Fatalf("%v: the tables still hold the source %d", c.typ, c.source)
		}
		if live[c.typ][c.clone] == nil {
			t.Fatalf("%v: the tables do not hold the clone %d", c.typ, c.clone)
		}
	}
	if d := live[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT][clones[0].clone].Value.Deployment; d.SpaceID != team.ID || d.Name != "web" || d.Spec.WorkloadVersion() != "v2" {
		t.Fatalf("deployment clone = %+v", d)
	}
	if v := live[apigen.CoreEntityType_CORE_ENTITY_SECRET][clones[1].clone].Value.Secret; v.SpaceID != team.ID || v.Fs.Key != "token" || !reflect.DeepEqual(v.Sealed.Value.Ciphertext, []byte{5}) {
		t.Fatalf("secret clone = %+v", v)
	}
	if v := live[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE][clones[2].clone].Value.PlainValue; v.SpaceID != team.ID || v.Fs.Key != "level" || v.Value != "two" {
		t.Fatalf("plain value clone = %+v", v)
	}
	if v := live[apigen.CoreEntityType_CORE_ENTITY_ASSET][clones[3].clone].Value.Asset; v.SpaceID != team.ID || v.Fs.Key != "bundle" || v.StorageKey != asset.Value.StorageKey || v.SizeBytes != 2 {
		t.Fatalf("asset clone = %+v", v)
	}
	if record := fetchDeploymentForTest(s, deployment.Deployment.ID); record != nil && !record.Deleted {
		t.Fatalf("the source deployment is still live: %+v", record)
	}
	for _, entries := range [][]*apigen.EntityRow{
		snapshotEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_SECRET, clones[1].clone),
		snapshotEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, clones[2].clone),
		snapshotEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_ASSET, clones[3].clone),
	} {
		if len(entries) != 1 || entries[0].ValueVersion != 1 {
			t.Fatalf("a value clone holds %d versions, want version 1 alone", len(entries))
		}
	}

	assertFoldMatchesLiveTables(t, s, fullFold(t, s.q))
	assertSnapshotMatchesRebuild(t, s.q)
	tables := materialisedTablesForTest
	before := dumpTables(t, dbPath, tables)
	if err := s.q.Tx(ctx, func(tx *pq.Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
		t.Fatal(err)
	}
	after := dumpTables(t, dbPath, tables)
	for _, table := range tables {
		if !reflect.DeepEqual(before[table], after[table]) {
			t.Fatalf("%s differs after the rebuild\nlive:\n%s\nrebuilt:\n%s", table, strings.Join(before[table], "\n"), strings.Join(after[table], "\n"))
		}
	}

	updateDeploymentSpec(s, ctx, clones[0].clone, testSpecWithVersion("v3"))
	assertBlockMatchesLog(t, s, <-sub)
	writePlainValueForTest(s, clones[2].clone, pq.Update, "three")
	next := <-sub
	assertBlockMatchesLog(t, s, next)
	if m := mutationsOfBlock(next.Block)[0]; m.Kind() != apigen.MutationKind_MUTATION_KIND_UPDATE || m.Header.Version != 2 || erru.Must(s.q.GetPlainValueRowByID(ctx, clones[2].clone)).ValueVersion != 2 {
		t.Fatalf("an update of a clone = %+v", m)
	}
	if latest := erru.Must(s.q.LatestMutation(ctx, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, clones[2].clone)); latest.Kind() != apigen.MutationKind_MUTATION_KIND_UPDATE {
		t.Fatalf("the newest mutation of an updated clone = %+v", latest)
	}
	assertSnapshotMatchesRebuild(t, s.q)
}

package state

import (
	"context"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type cloneForTest struct {
	typ           apigen.CoreEntityType
	source, clone uint64
}

func cloneEveryMovableKindForTest(s *Service, ctx apigen.Context, to uint64, deployment, secret, plainValue, asset uint64) []cloneForTest {
	var clones []cloneForTest
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		clones = nil
		now := time.Now()
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: now.UnixMilli(), Author: ctx.AttributionUserID(), EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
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
		def.SpaceID = to
		removed, err := q.DeploymentDeleteRecord(ctx, deployment, u.Seq, now)
		if err != nil {
			return err
		}
		ms = append(ms, pq.CloneMutation(pq.DeploymentMutation(pq.DeploymentCreateRecord(ctx, id, u.Seq, now, &def)), deployment), pq.DeploymentMutation(removed))

		secretRow, secretVersion, err := currentSecretForTest(ctx, q, secret)
		if err != nil {
			return err
		}
		if id, err = next(apigen.CoreEntityType_CORE_ENTITY_SECRET, secret); err != nil {
			return err
		}
		sealed := pq.SecretEntity(secretRow, secretVersion)
		sealed.SpaceID = to
		ms = append(ms, pq.CloneMutation(pq.SecretMutation(meta, id, sealed), secret), pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_SECRET, secret))

		value, err := currentPlainValueForTest(ctx, q, plainValue)
		if err != nil {
			return err
		}
		if id, err = next(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, plainValue); err != nil {
			return err
		}
		value.SpaceID = to
		ms = append(ms, pq.CloneMutation(pq.PlainValueMutation(meta, id, value), plainValue), pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, plainValue))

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
		ms = append(ms, pq.CloneMutation(pq.AssetMutation(meta, id, content), asset), pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_ASSET, asset))

		return q.Apply(ctx, u, ms...)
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
	writePlainValueForTest(s, plainValue, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, "two")
	setAssetByKeyForTest(s, "bundle", []byte("x"))
	asset := setAssetByKeyForTest(s, "bundle", []byte("xy"))

	sub, unsub := s.SubscribeUpdates()
	defer unsub()
	clones := cloneEveryMovableKindForTest(s, ctx, team.ID, deployment.Deployment.ID, secret, plainValue, asset.AssetID)
	update := <-sub
	assertUpdateMatchesRows(t, s, update)
	if len(update.Mutations) != 2*len(clones) || len(clones) != 4 {
		t.Fatalf("the commit published %d mutations for %d clones", len(update.Mutations), len(clones))
	}
	for i, c := range clones {
		cloned, deleted := &update.Mutations[2*i], &update.Mutations[2*i+1]
		if source, ok := cloned.SourceID(); cloned.Value.Clone == nil || !ok || source != c.source || cloned.Type() != c.typ || cloned.EntityID() != c.clone {
			t.Fatalf("%v: published clone = %+v, want %d made from %d", c.typ, cloned, c.clone, c.source)
		}
		if deleted.Value.Delete == nil || deleted.Type() != c.typ || deleted.EntityID() != c.source {
			t.Fatalf("%v: published delete = %+v, want the delete of %d", c.typ, deleted, c.source)
		}
		meta := cloned.Meta()
		if meta.CreatedTime != update.Time || meta.UpdatedSeq != update.Seq || meta.Version > 1 || meta.SpecVersion > 1 || meta.ValueVersion > 1 {
			t.Fatalf("%v: the clone does not start at version 1 under the commit: %+v", c.typ, meta)
		}
		latest := erru.Must(s.q.LatestMutation(ctx, c.typ, c.clone))
		if source, ok := latest.SourceID(); !ok || source != c.source {
			t.Fatalf("%v: the log holds %+v for the clone", c.typ, latest)
		}
		if latest := erru.Must(s.q.LatestMutation(ctx, c.typ, c.source)); latest.Value.Delete == nil {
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
	if record := fetchDeploymentForTest(s, deployment.Deployment.ID); record != nil && !record.Deleted() {
		t.Fatalf("the source deployment is still live: %+v", record)
	}
	for _, entries := range [][]*apigen.MaterialisedEntity{
		snapshotEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_SECRET, clones[1].clone),
		snapshotEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, clones[2].clone),
		snapshotEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_ASSET, clones[3].clone),
	} {
		if len(entries) != 1 || entries[0].Meta.ValueVersion != 1 {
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
	assertUpdateMatchesRows(t, s, <-sub)
	writePlainValueForTest(s, clones[2].clone, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, "three")
	next := <-sub
	assertUpdateMatchesRows(t, s, next)
	if m := &next.Mutations[0]; m.Value.Update == nil || m.Meta().ValueVersion != 2 {
		t.Fatalf("an update of a clone = %+v", m)
	}
	if latest := erru.Must(s.q.LatestMutation(ctx, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, clones[2].clone)); latest.Value.Update == nil {
		t.Fatalf("the newest mutation of an updated clone = %+v", latest)
	}
	assertSnapshotMatchesRebuild(t, s.q)
}

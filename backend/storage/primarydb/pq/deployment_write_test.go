package pq

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestDeploymentWritesKeepTheAuthorAndTheVersionOfEachWrite(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	agent := apigen.UserAuthor(7).InAgentSession(4)
	write := func(at int64, m Mutation) *apigen.DeploymentRecord {
		t.Helper()
		var applied []apigen.Applied
		if err := q.Tx(ctx, func(tx *Queries) error {
			last, seal, err := tx.LastSeal(ctx)
			if err != nil {
				return err
			}
			w := tx.OpenBlock(last, seal)
			w.Begin(agent.Header(at))
			applied = w.Apply(ctx, m)
			w.End(ctx)
			_, err = w.Seal(ctx)
			return err
		}); err != nil {
			t.Fatal(err)
		}
		return applied[0].DeploymentRecord()
	}
	stated := func(r *apigen.DeploymentRecord, block int64, version uint32, at, created int64) bool {
		a, w := r.Metadata.Authorship, r.Metadata.Acceptance
		return w.BlockSeq == block && w.Time == at && r.Metadata.CreatedTime == created && a.Version == version && r.Version() == version &&
			a.AuthorKind == apigen.AuthorKind_AUTHOR_KIND_USER && a.Author == 7 && a.User() == 7 && a.Session.Value.Value.AgentSession != nil && *a.Session.Value.Value.AgentSession == 4
	}
	def := deploymentForTest(42, "app")
	created := write(1000, DeploymentMutation(Create, def))
	if created.Deployment.ID != 42 || created.Deleted || !stated(created, 2, 1, 1000, 1000) {
		t.Fatalf("the record of the create = %+v", created)
	}
	if row, err := q.GetDeploymentVersion(ctx, 42, 1); err != nil || !reflect.DeepEqual(row, created) {
		t.Fatalf("the create reads back as %+v, %v, want %+v", row, err, created)
	}
	if next, err := q.DeploymentUpdate(ctx, 42, def); !errors.Is(err, ErrDeploymentUnchanged) || next != nil {
		t.Fatalf("an update that changes nothing: %+v %v", next, err)
	}
	renamed := deploymentForTest(42, "renamed")
	renamed.VolumeID = apigen.Some(uint64(99))
	next, err := q.DeploymentUpdate(ctx, 42, renamed)
	if err != nil || next.Name != "renamed" || next.ID != 42 || next.VolumeID.Present {
		t.Fatalf("the document of the update = %+v, %v", next, err)
	}
	updated := write(2000, DeploymentMutation(Update, next))
	if updated.Deleted || !stated(updated, 3, 2, 2000, 1000) {
		t.Fatalf("the record of the update = %+v", updated.Metadata)
	}
	if rows, err := q.ListViewDeploymentVersions(ctx); err != nil || len(rows) != 1 || rows[0].Version() != 2 {
		t.Fatalf("a superseded version that nothing pins is in the view state: %+v, %v", rows, err)
	}
	if rows, err := q.ListAllDeploymentVersions(ctx); err != nil || len(rows) != 2 {
		t.Fatalf("a superseded version is not kept: %+v, %v", rows, err)
	}
	var stored []byte
	if err := q.db.QueryRowContext(ctx, `SELECT value FROM deployment_versions WHERE deployment_id = 42 AND version = 2`).Scan(&stored); err != nil {
		t.Fatal(err)
	}
	if blob, err := apigen.DecodeDeployment(stored); err != nil || blob.Name != "renamed" || blob.ID != 0 {
		t.Fatalf("stored document = %+v %v", blob, err)
	}
	if md, err := q.MetadataOf(ctx, deploymentType, 42); err != nil || !reflect.DeepEqual(*md, updated.Metadata) {
		t.Fatalf("the metadata of the row = %+v, %v, want %+v", md, err, updated.Metadata)
	}
	deleted := write(3000, DeleteMutation(deploymentType, 42))
	if !deleted.Deleted || deleted.Deployment.ID != 42 || !stated(deleted, 4, 3, 3000, 1000) {
		t.Fatalf("the record of the delete = %+v", deleted)
	}
	if _, err := q.GetLatestDeployment(ctx, 42); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("a deleted deployment is still current: %v", err)
	}
	if rows, err := q.ListViewDeploymentVersions(ctx); err != nil || len(rows) != 0 {
		t.Fatalf("versions that nothing pins are in the view state after the delete: %d, %v", len(rows), err)
	}
	if rows, err := q.ListAllDeploymentVersions(ctx); err != nil || len(rows) != 3 || !rows[2].Deleted {
		t.Fatalf("the versions of a deleted deployment are not kept: %+v, %v", rows, err)
	}
	for _, id := range []uint64{42, 43} {
		if next, err := q.DeploymentUpdate(ctx, id, def); !errors.Is(err, sql.ErrNoRows) || next != nil {
			t.Fatalf("the update of deleted or missing deployment %d: %+v %v", id, next, err)
		}
	}
	history, err := q.ListDeploymentVersions(ctx, 42)
	if err != nil || len(history) != 3 {
		t.Fatalf("history = %d rows, %v", len(history), err)
	}
	if !reflect.DeepEqual(history[0], created) || !reflect.DeepEqual(history[1], updated) {
		t.Fatalf("the history differs from the writes\n%+v\n%+v", history[0], history[1])
	}
	if last := history[2]; !last.Deleted || !reflect.DeepEqual(last.Metadata, deleted.Metadata) || !reflect.DeepEqual(last.Deployment, updated.Deployment) {
		t.Fatalf("the history ends with %+v, want the delete with the document it removed", last)
	}
	if version, err := q.GetDeploymentVersion(ctx, 42, 1); err != nil || !reflect.DeepEqual(version, created) {
		t.Fatalf("version 1 of the deleted deployment = %+v, %v", version, err)
	}
	tombstones, err := q.ListDeletedDeployments(ctx)
	if err != nil || len(tombstones) != 1 || !reflect.DeepEqual(tombstones[0].Deleted, history[2]) || !reflect.DeepEqual(tombstones[0].Last, updated) {
		t.Fatalf("deleted listing = %+v, %v", tombstones, err)
	}
	if seq, err := q.LastBlockSeq(ctx); err != nil || seq != 4 {
		t.Fatalf("the last block = %d, %v", seq, err)
	}
}

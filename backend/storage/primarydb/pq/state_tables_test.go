package pq

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"reflect"
	"testing"
	"time"
)

// No rule prunes a version, an instance, a status or a deleted deployment:
// what leaves the view state stays in the tables.
func TestTheTablesHoldWhatLeftTheViewState(t *testing.T) {
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	q := openForTest(dbPath)
	defer q.Close()
	stateForTest(t, q)

	versions, err := q.ListDeploymentVersions(ctx, 42)
	if err != nil || len(versions) != 2 || versions[0].Version() != 1 || versions[1].Deployment.Name != "renamed" {
		t.Fatalf("the versions of the deployment = %+v, %v", versions, err)
	}
	if view, err := q.ListViewVersionsOf(ctx, 42); err != nil || len(view) != 1 || view[0].Version() != 2 {
		t.Fatalf("the versions of the view state = %+v, %v", view, err)
	}
	instances, err := q.ListInstancesOfDeployment(ctx, 42)
	if err != nil || len(instances) != 2 {
		t.Fatalf("the instances of the deployment = %+v, %v", instances, err)
	}
	if view, err := q.ListNonFinalInstancesForDeployment(ctx, 42); err != nil || len(view) != 1 || view[0].InstanceID != 6 {
		t.Fatalf("the instances of the view state = %+v, %v", view, err)
	}
	if tallies, err := q.DeploymentTallies(ctx, 42); err != nil || tallies[42].Versions != 2 || tallies[42].Instances != 2 {
		t.Fatalf("the tally of the deployment = %+v, %v", tallies, err)
	}

	if _, err := q.GetLatestDeployment(ctx, 43); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("a deleted deployment is still current: %v", err)
	}
	gone, err := q.ListDeploymentVersions(ctx, 43)
	if err != nil || len(gone) != 2 || gone[0].Deleted || !gone[1].Deleted || gone[1].Deployment.Name != "gone" {
		t.Fatalf("the versions of the deleted deployment = %+v, %v", gone, err)
	}
	if view, err := q.ListViewVersionsOf(ctx, 43); err != nil || len(view) != 0 {
		t.Fatalf("the deleted deployment is in the view state: %+v, %v", view, err)
	}
	if kept, err := q.GetInstance(ctx, 7); err != nil || !kept.Value.State.IsFinal() {
		t.Fatalf("the instance of the deleted deployment = %+v, %v", kept, err)
	}
	if deleted, err := q.ListDeletedDeployments(ctx); err != nil || len(deleted) != 1 || deleted[0].Last.Deployment.ID != 43 || !reflect.DeepEqual(deleted[0].Deleted, gone[1]) {
		t.Fatalf("the deleted deployments = %+v, %v", deleted, err)
	}
	if version, err := q.GetDeploymentVersion(ctx, 43, 1); err != nil || !reflect.DeepEqual(version, gone[0]) {
		t.Fatalf("version 1 of the deleted deployment = %+v, %v", version, err)
	}

	want := dumpTablesForTest(t, dbPath, entityTablesForTest)
	rebuildForTest(t, q)
	if differ := differingTablesForTest(want, dumpTablesForTest(t, dbPath, entityTablesForTest)); len(differ) != 0 {
		t.Fatalf("a rebuild from the log gives other rows in %v", differ)
	}
}

// Every status an instance or a node had is kept in the order it was taken.
// A report with an older clock than the latest status is not one of them.
func TestEveryStatusIsKept(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	stateForTest(t, q)

	history, err := q.ListInstanceStatusHistorySince(ctx, 6, time.Time{})
	if err != nil || len(history) != 2 || history[0].Runner.Value.NumberOfRestarts != 0 || history[1].Runner.Value.NumberOfRestarts != 1 {
		t.Fatalf("the statuses the instance had = %+v, %v", history, err)
	}
	latest, err := q.GetLatestInstanceStatus(ctx, 6)
	if err != nil || !reflect.DeepEqual(latest, history[1]) {
		t.Fatalf("the latest status = %+v, %v, want the last of its history", latest, err)
	}
	if later, err := q.ListInstanceStatusHistorySince(ctx, 6, time.UnixMilli(1_800_000_000_500)); err != nil || len(later) != 1 || later[0].Runner.Value.NumberOfRestarts != 1 {
		t.Fatalf("the statuses after the first = %+v, %v", later, err)
	}
	for instance, want := range map[uint64]uint64{5: 3, 6: 2, 7: 1} {
		if n, err := q.CountInstanceStatusHistory(ctx, instance); err != nil || n != want {
			t.Fatalf("instance %d had %d statuses, %v, want %d", instance, n, err, want)
		}
	}
	if all, err := q.ListInstanceStatusHistoryOfDeployment(ctx, 42); err != nil || len(all) != 5 {
		t.Fatalf("the statuses of the deployment = %d, %v, want those of both instances", len(all), err)
	}

	nodes, err := q.ListNodeObservedStatusHistorySince(ctx, 9, time.Time{})
	if err != nil || len(nodes) != 2 || !nodes[0].IsConnected || nodes[1].IsConnected {
		t.Fatalf("the statuses the node had = %+v, %v", nodes, err)
	}
	if n, err := q.CountNodeObservedStatusHistory(ctx, 9); err != nil || n != 2 {
		t.Fatalf("the node had %d statuses, %v", n, err)
	}
	if latest, err := q.LatestNodeObservedStatus(ctx, 9); err != nil || !reflect.DeepEqual(latest, nodes[1]) {
		t.Fatalf("the latest status of the node = %+v, %v", latest, err)
	}
}

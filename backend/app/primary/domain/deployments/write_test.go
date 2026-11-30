package deployments

import (
	"context"
	"errors"
	"net/netip"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func TestUpdateCannotUseStaleAuthorizedDeployment(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := nodes.EnsurePrimaryNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	svc := &Service{Store: store}
	ctx := apigen.Context{Ctx: context.Background()}
	initial, err := svc.Create(ctx, &apigen.Deployment{
		Name: "web", SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec: remoteDeploymentSpec("nginx", virtualNetworking()),
	})
	if err != nil {
		t.Fatal(err)
	}
	// An administrator adds host access after another request has loaded and
	// authorized the initial, unprivileged deployment.
	hostSpec := remoteDeploymentSpec("nginx", hostNetworking())
	privileged, err := svc.Update(ctx, initial, &apigen.DeploymentUpdateRequest{
		DeploymentID: initial.Deployment.ID, ExpectedSeq: initial.Meta.UpdatedSeq,
		Update: apigen.DeploymentUpdateRequestUpdateOneof{Spec: &apigen.SpecUpdate{Spec: hostSpec}},
	})
	if err != nil {
		t.Fatal(err)
	}
	for _, existing := range []*apigen.DeploymentRecord{initial, privileged} {
		_, err := svc.Update(ctx, existing, &apigen.DeploymentUpdateRequest{
			DeploymentID: initial.Deployment.ID, ExpectedSeq: initial.Meta.UpdatedSeq,
			Update: apigen.DeploymentUpdateRequestUpdateOneof{VersionOnly: &apigen.VersionOnlyUpdate{TargetVersion: "1.29"}},
		})
		if err == nil || !strings.Contains(err.Error(), "changed since it was loaded") {
			t.Fatalf("stale token against the row at seq %d: %v", existing.Meta.UpdatedSeq, err)
		}
	}
	latest, err := store.Queries().GetLatestDeployment(ctx, initial.Deployment.ID)
	if err != nil {
		t.Fatal(err)
	}
	if latest.Meta.Version != privileged.Meta.Version || latest.Deployment.Spec.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_HOST {
		t.Fatal("stale update overwrote the host-access deployment")
	}
}

func TestRestartUpdateWritesTheUnchangedDefinition(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := nodes.EnsurePrimaryNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	svc := &Service{Store: store}
	ctx := apigen.Context{Ctx: context.Background()}
	initial, err := svc.Create(ctx, &apigen.Deployment{
		Name: "web", SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec: remoteDeploymentSpec("nginx", virtualNetworking()),
	})
	if err != nil {
		t.Fatal(err)
	}
	restart := func(existing *apigen.DeploymentRecord) (*apigen.DeploymentRecord, error) {
		return svc.Update(ctx, existing, &apigen.DeploymentUpdateRequest{
			DeploymentID: existing.Deployment.ID, ExpectedSeq: existing.Meta.UpdatedSeq,
			Update: apigen.DeploymentUpdateRequestUpdateOneof{Restart: &apigen.RestartUpdate{}},
		})
	}
	if _, err := restart(initial); err == nil || !strings.Contains(err.Error(), "not running") {
		t.Fatalf("restart of a stopped deployment: %v, want rejection", err)
	}
	running, err := svc.Update(ctx, initial, &apigen.DeploymentUpdateRequest{
		DeploymentID: initial.Deployment.ID, ExpectedSeq: initial.Meta.UpdatedSeq,
		Update: apigen.DeploymentUpdateRequestUpdateOneof{VersionOnly: &apigen.VersionOnlyUpdate{TargetVersion: "1.29"}},
	})
	if err != nil {
		t.Fatal(err)
	}
	restarted, err := restart(running)
	if err != nil {
		t.Fatal(err)
	}
	if restarted.Meta.Version != running.Meta.Version+1 || restarted.Meta.UpdatedSeq <= running.Meta.UpdatedSeq {
		t.Fatalf("version/seq = %d/%d, want %d and a later seq than %d", restarted.Meta.Version, restarted.Meta.UpdatedSeq, running.Meta.Version+1, running.Meta.UpdatedSeq)
	}
	if restarted.Deployment.Scheduling.RestartGeneration != running.Deployment.Scheduling.RestartGeneration+1 {
		t.Fatalf("generation = %d, want %d", restarted.Deployment.Scheduling.RestartGeneration, running.Deployment.Scheduling.RestartGeneration+1)
	}
	if restarted.Meta.SpecVersion != running.Meta.SpecVersion || restarted.Deployment.SpaceID != running.Deployment.SpaceID || restarted.Deployment.Name != running.Deployment.Name {
		t.Fatalf("facets moved: spec %d->%d space %d->%d name %q->%q",
			running.Meta.SpecVersion, restarted.Meta.SpecVersion, running.Deployment.SpaceID, restarted.Deployment.SpaceID, running.Deployment.Name, restarted.Deployment.Name)
	}
	if !pq.DeploymentSpecsEqual(&restarted.Deployment.Spec, &running.Deployment.Spec) ||
		restarted.Deployment.Name != running.Deployment.Name || restarted.Deployment.SpaceID != running.Deployment.SpaceID || restarted.Deployment.PlacementNodeID() != running.Deployment.PlacementNodeID() {
		t.Fatal("restart changed the definition")
	}
	if restarted.Meta.Deleted {
		t.Fatal("restart produced a delete")
	}
	again, err := restart(restarted)
	if err != nil {
		t.Fatal(err)
	}
	if again.Meta.Version != restarted.Meta.Version+1 || again.Meta.SpecVersion != restarted.Meta.SpecVersion {
		t.Fatalf("second restart version/spec = %d/%d, want %d/%d", again.Meta.Version, again.Meta.SpecVersion, restarted.Meta.Version+1, restarted.Meta.SpecVersion)
	}
	if _, err := restart(restarted); err == nil || !strings.Contains(err.Error(), "changed since it was loaded") {
		t.Fatalf("stale restart: %v, want a stale token rejection", err)
	}
}

func TestRestartUpdateRejectsTheSelfDeployment(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := nodes.EnsurePrimaryNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	EnsureSystem(store, node.ID, "v0.0.1")
	var self *apigen.DeploymentRecord
	for _, cfg := range Active(store.Queries(), nil) {
		if internaldeploy.IsSelfConfig(&cfg) {
			c := cfg
			self = &c
		}
	}
	if self == nil {
		t.Fatal("self deployment not created")
	}
	svc := &Service{Store: store}
	_, err := svc.Update(apigen.Context{Ctx: context.Background()}, self, &apigen.DeploymentUpdateRequest{
		DeploymentID: self.Deployment.ID, ExpectedSeq: self.Meta.UpdatedSeq,
		Update: apigen.DeploymentUpdateRequestUpdateOneof{Restart: &apigen.RestartUpdate{}},
	})
	if err == nil || !strings.Contains(err.Error(), "cannot be restarted") {
		t.Fatalf("self restart: %v, want rejection", err)
	}
}

func createHoldingVolume(t *testing.T, store *state.Service, name string, nodeID, volumeID uint64) *apigen.DeploymentRecord {
	t.Helper()
	ctx := apigen.Context{Ctx: context.Background()}
	var record *apigen.DeploymentRecord
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
		id, err := q.NextDeploymentID(ctx)
		if err != nil {
			return err
		}
		record = pq.DeploymentCreateRecord(ctx, id, u.Seq, time.Now(), &apigen.Deployment{
			Name: name, SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, nodeID),
			Spec: remoteDeploymentSpec("nginx", virtualNetworking()), VolumeID: apigen.Some(volumeID),
		})
		return q.Apply(ctx, u, pq.DeploymentMutation(record))
	}); err != nil {
		t.Fatal(err)
	}
	return record
}

func holdsVolumeErr(err error) bool {
	var e apigen.ApiErr
	return errors.As(err, &e) && e.InternalErr == VolumeHeldErr.InternalErr && e.Code == VolumeHeldErr.Code
}

func TestCreateRefusesAVolumeID(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := nodes.EnsurePrimaryNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	svc := &Service{Store: store}
	ctx := apigen.Context{Ctx: context.Background()}
	before, err := store.Queries().GetGlobalSeq(ctx)
	if err != nil {
		t.Fatal(err)
	}
	_, err = svc.Create(ctx, &apigen.Deployment{
		Name: "web", SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec: remoteDeploymentSpec("nginx", virtualNetworking()), VolumeID: apigen.Some[uint64](7),
	})
	if !errors.Is(err, VolumeIDNotAllowedErr) {
		t.Fatalf("create with a volume id: %v, want %v", err, VolumeIDNotAllowedErr)
	}
	if after, err := store.Queries().GetGlobalSeq(ctx); err != nil || after != before {
		t.Fatalf("a refused create moved the sequence from %d to %d (%v)", before, after, err)
	}
	created, err := svc.Create(ctx, &apigen.Deployment{
		Name: "web", SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec: remoteDeploymentSpec("nginx", virtualNetworking()),
	})
	if err != nil {
		t.Fatal(err)
	}
	if created.Deployment.VolumeID.Present || created.Deployment.ResolvedVolumeID() != created.Deployment.ID {
		t.Fatalf("a created deployment has volume %+v, want none and its own id %d as the resolved volume", created.Deployment.VolumeID, created.Deployment.ID)
	}
}

func TestUpdateKeepsTheStoredVolumeID(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := nodes.EnsurePrimaryNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	svc := &Service{Store: store}
	ctx := apigen.Context{Ctx: context.Background()}
	const volume uint64 = 900
	current := createHoldingVolume(t, store, "moved", node.ID, volume)
	if current.Deployment.ResolvedVolumeID() != volume {
		t.Fatalf("resolved volume = %d, want %d", current.Deployment.ResolvedVolumeID(), volume)
	}

	second, err := nodes.CreateSpace(store, "second", 0)
	if err != nil {
		t.Fatal(err)
	}
	updates := map[string]apigen.DeploymentUpdateRequestUpdateOneof{
		"spec":    {Spec: &apigen.SpecUpdate{Spec: remoteDeploymentSpec("nginx:2", virtualNetworking())}},
		"version": {VersionOnly: &apigen.VersionOnlyUpdate{TargetVersion: "1.29"}},
		"restart": {Restart: &apigen.RestartUpdate{}},
		"running": {RunningOnly: &apigen.RunningOnlyUpdate{DesiredRunning: false}},
	}
	for _, name := range []string{"spec", "version", "restart", "running"} {
		next, err := svc.Update(ctx, current, &apigen.DeploymentUpdateRequest{DeploymentID: current.Deployment.ID, ExpectedSeq: current.Meta.UpdatedSeq, Update: updates[name]})
		if err != nil {
			t.Fatalf("%s update: %v", name, err)
		}
		if next.Meta.Version != current.Meta.Version+1 {
			t.Fatalf("%s update wrote version %d, want %d", name, next.Meta.Version, current.Meta.Version+1)
		}
		stored, err := store.Queries().GetLatestDeployment(ctx, current.Deployment.ID)
		if err != nil {
			t.Fatal(err)
		}
		for which, record := range map[string]*apigen.DeploymentRecord{"returned": next, "stored": stored} {
			if !record.Deployment.VolumeID.Present || record.Deployment.VolumeID.Value != volume {
				t.Fatalf("%s update: the %s record has volume %+v, want %d", name, which, record.Deployment.VolumeID, volume)
			}
		}
		current = next
	}

	elsewhere := *current
	elsewhere.Deployment.SpaceID = second.ID
	if _, err := svc.Update(ctx, &elsewhere, &apigen.DeploymentUpdateRequest{
		DeploymentID: current.Deployment.ID, ExpectedSeq: current.Meta.UpdatedSeq,
		Update: apigen.DeploymentUpdateRequestUpdateOneof{VersionOnly: &apigen.VersionOnlyUpdate{TargetVersion: "1.30"}},
	}); !errors.Is(err, SpaceFixedErr) {
		t.Fatalf("update with another space: %v, want %v", err, SpaceFixedErr)
	}

	for name, forged := range map[string]apigen.Maybe[uint64]{"dropped": {}, "changed": apigen.Some[uint64](901)} {
		doctored := *current
		doctored.Deployment.VolumeID = forged
		_, err := svc.Update(ctx, &doctored, &apigen.DeploymentUpdateRequest{
			DeploymentID: current.Deployment.ID, ExpectedSeq: current.Meta.UpdatedSeq,
			Update: apigen.DeploymentUpdateRequestUpdateOneof{VersionOnly: &apigen.VersionOnlyUpdate{TargetVersion: "1.30"}},
		})
		if !errors.Is(err, VolumeIDFixedErr) {
			t.Fatalf("update with the volume id %s: %v, want %v", name, err, VolumeIDFixedErr)
		}
		def := current.Deployment
		def.VolumeID = forged
		def.Name = "renamed-" + name
		var record *apigen.DeploymentRecord
		if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
			var err error
			if record, err = q.DeploymentUpdateRecord(ctx, current.Deployment.ID, u.Seq, time.Now(), &def); err != nil {
				return err
			}
			return q.Apply(ctx, u, pq.DeploymentMutation(record))
		}); err != nil {
			t.Fatal(err)
		}
		stored, err := store.Queries().GetLatestDeployment(ctx, current.Deployment.ID)
		if err != nil {
			t.Fatal(err)
		}
		if stored.Deployment.Name != def.Name || !stored.Deployment.VolumeID.Present || stored.Deployment.VolumeID.Value != volume {
			t.Fatalf("an update record built with the volume id %s stored %q on volume %+v, want %q on %d", name, stored.Deployment.Name, stored.Deployment.VolumeID, def.Name, volume)
		}
		current = stored
	}
	if err := store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestNoTwoLiveDeploymentsHoldOneVolume(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := nodes.EnsurePrimaryNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	svc := &Service{Store: store}
	ctx := apigen.Context{Ctx: context.Background()}
	create := func(name string) (*apigen.DeploymentRecord, error) {
		return svc.Create(ctx, &apigen.Deployment{
			Name: name, SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID),
			Spec: remoteDeploymentSpec("nginx", virtualNetworking()),
		})
	}
	first, err := create("first")
	if err != nil {
		t.Fatal(err)
	}
	squatter := createHoldingVolume(t, store, "squatter", node.ID, first.Deployment.ID+2)
	before, err := store.Queries().GetGlobalSeq(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := create("collides"); !holdsVolumeErr(err) {
		t.Fatalf("create of the deployment whose id is a held volume: %v, want %v", err, VolumeHeldErr)
	}
	if after, err := store.Queries().GetGlobalSeq(ctx); err != nil || after != before {
		t.Fatalf("a refused create moved the sequence from %d to %d (%v)", before, after, err)
	}
	if err := store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}

	live, err := nodes.ReadLiveState(ctx, store.Queries())
	if err != nil {
		t.Fatal(err)
	}
	if err := validateVolumeHolder(live, 99, first.Deployment.ID); !holdsVolumeErr(err) {
		t.Fatalf("a second holder of the volume of deployment %d: %v, want %v", first.Deployment.ID, err, VolumeHeldErr)
	}
	if err := validateVolumeHolder(live, first.Deployment.ID, first.Deployment.ID); err != nil {
		t.Fatalf("a deployment was refused its own volume: %v", err)
	}
	delete(live.Deployments, first.Deployment.ID)
	if err := validateVolumeHolder(live, 99, first.Deployment.ID); err != nil {
		t.Fatalf("a volume whose holder is left out of the live state was refused: %v", err)
	}

	if err := svc.Delete(ctx, squatter.Deployment.ID, 0); err != nil {
		t.Fatal(err)
	}
	if _, err := create("collides"); err != nil {
		t.Fatalf("create once the holder of the volume is deleted: %v", err)
	}
}

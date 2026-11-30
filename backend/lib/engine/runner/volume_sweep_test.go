package runner

import (
	"context"
	"os"
	"path/filepath"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
)

func volumeTree(t *testing.T, names ...string) string {
	t.Helper()
	root := t.TempDir()
	for _, name := range names {
		dir := filepath.Join(root, name, "default", "nested")
		if err := os.MkdirAll(dir, 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(dir, "data"), []byte("x"), 0o400); err != nil {
			t.Fatal(err)
		}
	}
	return root
}

func volumeNames(t *testing.T, root string) []string {
	t.Helper()
	entries, err := os.ReadDir(root)
	if err != nil {
		t.Fatal(err)
	}
	names := make([]string, 0, len(entries))
	for _, entry := range entries {
		names = append(names, entry.Name())
	}
	slices.Sort(names)
	return names
}

func placedOn(ids ...uint64) func() map[uint64]uint64 {
	return func() map[uint64]uint64 {
		out := make(map[uint64]uint64, len(ids))
		for _, id := range ids {
			out[id] = id
		}
		return out
	}
}

func ownVolumes(ids ...uint64) []apigen.LiveDeployment {
	out := make([]apigen.LiveDeployment, 0, len(ids))
	for _, id := range ids {
		out = append(out, apigen.LiveDeployment{DeploymentID: id, VolumeID: id})
	}
	return out
}

func TestVolumeSweepKeepsEverythingUntilTheLiveSetIsKnown(t *testing.T) {
	root := volumeTree(t, "7", "8", "9.deleting")
	s := newVolumeSweeper(root, placedOn())
	s.sweep(context.Background())
	if got := volumeNames(t, root); !slices.Equal(got, []string{"7", "8"}) {
		t.Fatalf("volumes before the live set is known = %v, want [7 8]", got)
	}
}

func TestVolumeSweepRemovesOnlyDeletedDeployments(t *testing.T) {
	root := volumeTree(t, "7", "8", "9", "10", "07", "0", "lost+found", "11.deleting")
	outside := volumeTree(t, "kept")
	if err := os.WriteFile(filepath.Join(root, "12"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(filepath.Join(outside, "kept"), filepath.Join(root, "13")); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(filepath.Join(outside, "kept"), filepath.Join(root, "9", "default", "link")); err != nil {
		t.Fatal(err)
	}
	s := newVolumeSweeper(root, placedOn(8))
	s.SetLive(ownVolumes(7))
	s.sweep(context.Background())
	want := []string{"0", "07", "12", "13", "7", "8", "lost+found"}
	if got := volumeNames(t, root); !slices.Equal(got, want) {
		t.Fatalf("volumes after the sweep = %v, want %v", got, want)
	}
	if _, err := os.Stat(filepath.Join(outside, "kept", "default", "nested", "data")); err != nil {
		t.Fatalf("the sweep followed a symlink out of the volume root: %v", err)
	}

	s = newVolumeSweeper(root, placedOn())
	s.SetLive(ownVolumes(7))
	s.sweep(context.Background())
	want = []string{"0", "07", "12", "13", "7", "lost+found"}
	if got := volumeNames(t, root); !slices.Equal(got, want) {
		t.Fatalf("volumes once deployment 8 has no placement = %v, want %v", got, want)
	}
}

func TestVolumeSweepRunsWhenTheLiveSetChanges(t *testing.T) {
	root := volumeTree(t, "7", "8")
	s := newVolumeSweeper(root, placedOn())
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	go s.Run(ctx)
	s.SetLive(ownVolumes(7, 8))
	s.SetLive(ownVolumes(7))
	deadline := time.Now().Add(5 * time.Second)
	for {
		got := volumeNames(t, root)
		if slices.Equal(got, []string{"7"}) {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("volumes after deployment 8 left the live set = %v, want [7]", got)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func TestVolumeSweepKeepsAVolumeWhileADeploymentHoldsIt(t *testing.T) {
	root := volumeTree(t, "5", "7", "9")
	placed := map[uint64]uint64{}
	s := newVolumeSweeper(root, func() map[uint64]uint64 { return placed })

	s.SetLive([]apigen.LiveDeployment{{DeploymentID: 7, VolumeID: 7}, {DeploymentID: 9, VolumeID: 5}})
	s.sweep(context.Background())
	if got := volumeNames(t, root); !slices.Equal(got, []string{"5", "7"}) {
		t.Fatalf("volumes with deployment 9 on volume 5 = %v, want [5 7]: the directory named 9 belongs to no deployment", got)
	}
	if got := s.VolumeOf(9); got != 5 {
		t.Fatalf("volume of deployment 9 = %d, want 5", got)
	}
	if holders := s.Holders(); holders[5] != 9 || holders[7] != 7 || len(holders) != 2 {
		t.Fatalf("holders = %v, want volume 5 held by 9 and volume 7 by 7", holders)
	}

	s.SetLive([]apigen.LiveDeployment{{DeploymentID: 7, VolumeID: 7}, {DeploymentID: 12, VolumeID: 5}})
	s.sweep(context.Background())
	if got := volumeNames(t, root); !slices.Equal(got, []string{"5", "7"}) {
		t.Fatalf("volumes after volume 5 passed from deployment 9 to 12 = %v, want [5 7]", got)
	}

	placed = map[uint64]uint64{12: 5}
	s.SetLive(ownVolumes(7))
	s.sweep(context.Background())
	if got := volumeNames(t, root); !slices.Equal(got, []string{"5", "7"}) {
		t.Fatalf("volumes while deleted deployment 12 still has an instance = %v, want [5 7]", got)
	}

	placed = map[uint64]uint64{}
	s.sweep(context.Background())
	if got := volumeNames(t, root); !slices.Equal(got, []string{"7"}) {
		t.Fatalf("volumes once nothing holds volume 5 = %v, want [7]", got)
	}
}

func TestVolumeOfBeforeTheLiveSetIsKnown(t *testing.T) {
	s := newVolumeSweeper(t.TempDir(), func() map[uint64]uint64 { return map[uint64]uint64{12: 5} })
	if got := s.VolumeOf(12); got != 5 {
		t.Fatalf("volume of a placed deployment = %d, want 5 from its pinned config", got)
	}
	if got := s.VolumeOf(8); got != 8 {
		t.Fatalf("volume of a deployment the node knows nothing of = %d, want its own id", got)
	}
	if holders := s.Holders(); len(holders) != 1 || holders[5] != 12 {
		t.Fatalf("holders before the live set is known = %v, want volume 5 held by the placed deployment 12", holders)
	}
}

type placedStore struct {
	storage.OperatorStore
	states []apigen.InstanceState
}

func (p placedStore) MustFetchScheduledSnapshotAndSubscribe(storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func()) {
	return p.states, nil, func() {}
}

func TestPlacedVolumesComeFromThePinnedConfig(t *testing.T) {
	moved := apigen.InstanceState{Instance: apigen.Instance{ID: 1, Deployment: apigen.DeploymentRef{DeploymentID: 12, Version: 1}}}
	moved.Config.Deployment.ID = 12
	moved.Config.Deployment.VolumeID = apigen.Some[uint64](5)
	plain := apigen.InstanceState{Instance: apigen.Instance{ID: 2, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: 3}}}
	s := NewVolumeSweeper(placedStore{states: []apigen.InstanceState{moved, plain}}, nil)
	if got := s.placed(); len(got) != 2 || got[12] != 5 || got[7] != 7 {
		t.Fatalf("placed volumes = %v, want deployment 12 on volume 5 and deployment 7 on its own", got)
	}
}

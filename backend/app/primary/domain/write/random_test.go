package write

import (
	"context"
	"fmt"
	"math/rand"
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// Random writes of spaces, vault directories, plain values and deployments over a small
// set of ids and names. The laws checked for the dirty keys give the verdict of the laws
// checked for every key, and the state an accepted write leaves holds every
// law when read from the tables.
func TestTheDirtyKeysGiveTheVerdictOfAFullCheck(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	// The seam runs on the goroutine of the engine, which a failed test must
	// not end.
	var mismatch string
	w.compare = func(dirty, all error) {
		if (dirty == nil) != (all == nil) && mismatch == "" {
			mismatch = fmt.Sprintf("the dirty keys give %v and a full check gives %v", dirty, all)
		}
	}
	rng := rand.New(rand.NewSource(1))
	names := []string{"a", "b", "c", "d", "e", "f"}
	// pick is mostly an id that exists and sometimes one that does not.
	pick := func(ids []uint64) uint64 {
		if len(ids) == 0 || rng.Intn(8) == 0 {
			return uint64(rng.Intn(40)) + 1
		}
		return ids[rng.Intn(len(ids))]
	}
	accepted, refused := 0, 0
	for i := 0; i < 1500; i++ {
		var ms []apigen.Mutation
		var spaceIDs, dirIDs, deploymentIDs, valueIDs []uint64
		for _, p := range values.ListPlainValues(store.Queries()) {
			valueIDs = append(valueIDs, p.PlainValueID)
		}
		records, _ := store.Queries().ListActiveDeployments(context.Background())
		for _, r := range records {
			deploymentIDs = append(deploymentIDs, r.Deployment.ID)
		}
		spaces, _ := store.Queries().ListSpaces(context.Background())
		for _, s := range spaces {
			spaceIDs = append(spaceIDs, s.ID)
		}
		dirs, _ := store.Queries().ListVaultDirectories(context.Background())
		for _, d := range dirs {
			dirIDs = append(dirIDs, d.ID)
		}
		named := map[string]bool{}
		for n := rng.Intn(3) + 1; n > 0; n-- {
			typ, id := spaceT, pick(spaceIDs)
			switch rng.Intn(7) {
			case 0, 1:
				typ, id = dirT, pick(dirIDs)
			case 2, 3:
				typ, id = deploymentT, pick(deploymentIDs)
			case 4, 5:
				typ, id = plainValueT, pick(valueIDs)
			}
			kind := []apigen.MutationKind{pq.Create, pq.Create, pq.Update, pq.Update, pq.Delete}[rng.Intn(5)]
			version := uint32(1)
			if kind == pq.Create {
				id = 0
			} else {
				if key := fmt.Sprint(typ, id); named[key] {
					continue
				} else {
					named[key] = true
				}
				version = w.Version(typ, id)
			}
			name := names[rng.Intn(len(names))]
			if typ == spaceT {
				ms = append(ms, space(kind, id, version, name))
				continue
			}
			if typ == deploymentT {
				d := stopped(name, node.ID)
				d.SpaceID = pick(spaceIDs)
				if stored, err := store.Queries().GetLatestDeployment(context.Background(), id); kind == pq.Update && err == nil {
					d = &stored.Deployment
					d.Spec.Container().Version = fmt.Sprint("1.", rng.Intn(3))
				}
				d.ID = id
				ms = append(ms, mutation(kind, deploymentT, id, version, apigen.CoreEntityValueOneof{Deployment: d}))
				continue
			}
			spaceID, parent := pick(spaceIDs), uint64(0)
			if rng.Intn(2) == 0 {
				parent = pick(dirIDs)
			}
			if typ == plainValueT {
				p := &apigen.PlainValue{ID: id, SpaceID: spaceID, Fs: apigen.PlainValueFs{Key: name}, Value: fmt.Sprint(rng.Intn(2))}
				if stored, ok := values.GetPlainValue(store.Queries(), id); kind == pq.Update && ok {
					p.SpaceID = stored.SpaceID()
				}
				if parent != 0 {
					p.Fs.DirectoryID = apigen.Some(parent)
				}
				ms = append(ms, mutation(kind, plainValueT, id, version, apigen.CoreEntityValueOneof{PlainValue: p}))
				continue
			}
			if kind == pq.Update {
				if d, err := store.Queries().GetVaultDirectoryByID(context.Background(), id); err == nil {
					spaceID = d.SpaceID
				}
			}
			ms = append(ms, dir(kind, id, version, spaceID, parent, name))
		}
		if len(ms) == 0 {
			continue
		}
		_, err := w.Run(apigen.UserAuthor(1), allowAll{}, ms)
		if mismatch != "" {
			t.Fatalf("write %d %+v: %s", i, ms, mismatch)
		}
		if err != nil {
			refused++
			continue
		}
		accepted++
		lawsHold(t, store)
	}
	if accepted < 100 || refused < 100 {
		t.Fatalf("%d writes accepted and %d refused: the test does not exercise both", accepted, refused)
	}
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func lawsHold(t *testing.T, store *state.Engine) {
	t.Helper()
	ctx, q := context.Background(), store.Queries()
	spaces, err := q.ListSpaces(ctx)
	if err != nil {
		t.Fatal(err)
	}
	dirs, err := q.ListVaultDirectories(ctx)
	if err != nil {
		t.Fatal(err)
	}
	spaceNames, exists := map[string]uint64{}, map[uint64]bool{}
	for _, s := range spaces {
		if other, taken := spaceNames[s.Name]; taken {
			t.Fatalf("spaces %d and %d share the name %q", other, s.ID, s.Name)
		}
		spaceNames[s.Name], exists[s.ID] = s.ID, true
	}
	records, err := q.ListActiveDeployments(ctx)
	if err != nil {
		t.Fatal(err)
	}
	identities, volumes := map[string]uint64{}, map[uint64]uint64{}
	for _, r := range records {
		d := &r.Deployment
		if !exists[d.SpaceID] {
			t.Fatalf("deployment %d is in space %d, which does not exist", d.ID, d.SpaceID)
		}
		identity := fmt.Sprint(d.PlacementNodeID(), "/", d.SpaceID, "/", d.Name)
		if other, taken := identities[identity]; taken {
			t.Fatalf("deployments %d and %d share the identity %s", other, d.ID, identity)
		}
		if other, held := volumes[d.ResolvedVolumeID()]; held {
			t.Fatalf("deployments %d and %d hold the volume %d", other, d.ID, d.ResolvedVolumeID())
		}
		identities[identity], volumes[d.ResolvedVolumeID()] = d.ID, d.ID
	}
	byID, keys := map[uint64]*apigen.VaultDirectory{}, map[string]uint64{}
	for _, d := range dirs {
		byID[d.ID] = d
	}
	for _, d := range dirs {
		if !exists[d.SpaceID] {
			t.Fatalf("directory %d is in space %d, which does not exist", d.ID, d.SpaceID)
		}
		key := fmt.Sprint(d.SpaceID, "/", d.ParentID.Value, "/", d.Key)
		if other, taken := keys[key]; taken {
			t.Fatalf("directories %d and %d share the key %s", other, d.ID, key)
		}
		keys[key] = d.ID
		for cur, steps := d, 0; cur.ParentID.Present; steps++ {
			parent := byID[cur.ParentID.Value]
			if parent == nil || parent.SpaceID != d.SpaceID {
				t.Fatalf("directory %d has an ancestor %d that does not exist in its space", d.ID, cur.ParentID.Value)
			}
			if steps > len(dirs) {
				t.Fatalf("directory %d is in a cycle", d.ID)
			}
			cur = parent
		}
	}
	for _, p := range values.ListPlainValues(q) {
		v := &p.Value
		if !exists[v.SpaceID] {
			t.Fatalf("plain value %d is in space %d, which does not exist", p.PlainValueID, v.SpaceID)
		}
		if v.Fs.DirectoryID.Present {
			if d := byID[v.Fs.DirectoryID.Value]; d == nil || d.SpaceID != v.SpaceID {
				t.Fatalf("plain value %d is in the directory %d, which is not a directory of its space", p.PlainValueID, v.Fs.DirectoryID.Value)
			}
		}
		key := fmt.Sprint(v.SpaceID, "/", v.Fs.DirectoryID.Value, "/", v.Fs.Key)
		if other, taken := keys[key]; taken {
			t.Fatalf("plain value %d shares the key %s with %d", p.PlainValueID, key, other)
		}
		keys[key] = p.PlainValueID
	}
}

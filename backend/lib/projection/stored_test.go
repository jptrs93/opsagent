package projection

import (
	"bytes"
	"math/rand"
	"sort"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type storedModel struct {
	spine []byte
	rows  map[string]StoredNode
}

func (m *storedModel) write(w *Stored) {
	if w.Full || m.rows == nil {
		m.rows = make(map[string]StoredNode)
	}
	for _, p := range w.DeleteUnder {
		for key := range m.rows {
			if strings.HasPrefix(key, p.Key()) {
				delete(m.rows, key)
			}
		}
	}
	for _, p := range w.DeleteAt {
		delete(m.rows, p.Key())
	}
	for _, n := range w.Put {
		m.rows[n.Path.Key()] = n
	}
	m.spine = w.Spine
}

func (m *storedModel) nodes() []StoredNode {
	out := make([]StoredNode, 0, len(m.rows))
	for _, n := range m.rows {
		out = append(out, n)
	}
	sort.Slice(out, func(i, j int) bool { return ComparePaths(out[i].Path, out[j].Path) < 0 })
	return out
}

func sameStored(a, b []StoredNode) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if ComparePaths(a[i].Path, b[i].Path) != 0 || a[i].Branch != b[i].Branch || !bytes.Equal(a[i].Leaf, b[i].Leaf) {
			return false
		}
	}
	return true
}

func keep(t testing.TB, follower *Follower, held *Received, frame *apigen.ProjectionFrame, model *storedModel, f *fixture, stage string) {
	t.Helper()
	follower.held = held
	follower.remember(frame)
	write, err := follower.Stored(false)
	if err != nil {
		t.Fatalf("%s: %v", stage, err)
	}
	if write.Full != frame.Snapshot {
		t.Fatalf("%s: a full write = %v for a frame with snapshot = %v", stage, write.Full, frame.Snapshot)
	}
	model.write(write)
	full, err := follower.Stored(true)
	if err != nil {
		t.Fatalf("%s: %v", stage, err)
	}
	want := (&storedModel{}).nodesOf(full)
	if got := model.nodes(); !sameStored(got, want) {
		t.Fatalf("%s: the stored rows after the write differ from a full write: %d rows, want %d", stage, len(got), len(want))
	}
	restored, err := Restore(testNode, model.spine, model.nodes())
	if err != nil {
		t.Fatalf("%s: the stored tree does not read back: %v", stage, err)
	}
	if restored.BlockSeq != held.BlockSeq {
		t.Fatalf("%s: the stored tree reads back at block %d, the held tree is at %d", stage, restored.BlockSeq, held.BlockSeq)
	}
	f.assertHeld(t, restored)
}

func (m *storedModel) nodesOf(w *Stored) []StoredNode {
	m.write(w)
	return m.nodes()
}

func TestStoredTreeFollowsEveryFrame(t *testing.T) {
	for _, seed := range []int64{1, 2, 3, 4, 5, 6} {
		rng := rand.New(rand.NewSource(seed))
		f := newFixture()
		follower, model := NewFollower(testNode), &storedModel{}
		frame := f.snapshot(t)
		held, err := Receive(nil, testNode, frame)
		if err != nil {
			t.Fatal(err)
		}
		keep(t, follower, held, frame, model, f, "snapshot")
		emptyBranches := 0
		for step := 0; step < 400; step++ {
			f.blockSeq++
			for edits := 1 + rng.Intn(4); edits > 0; edits-- {
				space := uint64(10 * (1 + rng.Intn(4)))
				dep := space*10 + uint64(rng.Intn(3))
				switch rng.Intn(9) {
				case 0, 1:
					f.put(Path{BranchRoutes, space, dep, RoutePlacement, uint64(1 + rng.Intn(2))}, route(uint64(1+rng.Intn(9))))
				case 2, 3:
					f.del(Path{BranchRoutes, space, dep, RoutePlacement, uint64(1 + rng.Intn(2))})
				case 4:
					f.put(Path{BranchDns, space, dep}, []byte{byte(rng.Intn(4))})
				case 5:
					f.del(Path{BranchDns, space, dep})
				case 6:
					f.put(Path{BranchNodeExclusive, testNode, NodeAssigned, uint64(1000 + rng.Intn(3))}, []byte{byte(rng.Intn(5))})
				case 7:
					f.del(Path{BranchNodeExclusive, testNode, NodeAssigned, uint64(1000 + rng.Intn(3))})
				case 8:
					switch rng.Intn(4) {
					case 0:
						f.setScope(testNode, ownScope(Path{BranchRoutes, space}, Path{BranchDns, space}))
					case 1:
						other := Path{BranchNodeExclusive, 2}
						f.setScope(2, NormalizeScope([]Path{{BranchCluster}, other, {BranchRoutes, space, dep}, {BranchDns, space, dep}}))
					}
				}
			}
			frame := f.next(t)
			if frame == nil {
				continue
			}
			held, err = Receive(held, testNode, frame)
			if err != nil {
				t.Fatalf("seed %d step %d: %v", seed, step, err)
			}
			keep(t, follower, held, frame, model, f, "a frame")
			for _, n := range model.rows {
				if n.Branch {
					emptyBranches++
				}
			}
		}
		if emptyBranches == 0 {
			t.Fatalf("seed %d: no stored tree held a branch with no child", seed)
		}
	}
}

func TestRestoreRefusesStoredRowsThatDoNotMatchTheSpine(t *testing.T) {
	f := newFixture()
	follower, model := NewFollower(testNode), &storedModel{}
	frame := f.snapshot(t)
	held, err := Receive(nil, testNode, frame)
	if err != nil {
		t.Fatal(err)
	}
	keep(t, follower, held, frame, model, f, "snapshot")
	rows := model.nodes()
	if len(rows) < 2 {
		t.Fatalf("the fixture stores %d rows", len(rows))
	}
	if _, err := Restore(testNode, model.spine, rows[1:]); err == nil {
		t.Fatal("stored rows with one missing were read back")
	}
	changed := append([]StoredNode{}, rows...)
	for i := range changed {
		if !changed[i].Branch {
			changed[i].Leaf = append(append([]byte{}, changed[i].Leaf...), 1)
			break
		}
	}
	if _, err := Restore(testNode, model.spine, changed); err == nil {
		t.Fatal("stored rows with a changed leaf were read back")
	}
	if _, err := Restore(testNode, nil, rows); err == nil {
		t.Fatal("stored rows with no spine were read back")
	}
}

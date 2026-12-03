package projection

import (
	"fmt"
	"math/rand"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const testNode = 3

type fixture struct {
	*Fold
}

func route(node uint64) []byte {
	r := apigen.ProjectionRoute{HostingNodeID: node, Ordinal: 1, Serving: true}
	return r.Encode()
}

func ownScope(paths ...Path) []Path {
	return NormalizeScope(append([]Path{{BranchCluster}, {BranchNodeExclusive, testNode}}, paths...))
}

func newFixture() *fixture {
	f := &fixture{Fold: NewFold()}
	f.blockSeq = 1
	f.nodes[testNode] = &apigen.Node{ID: testNode}
	f.put(Path{BranchCluster}, []byte("fd00:0:1::/48"))
	for node := uint64(1); node <= 8; node++ {
		f.put(Path{BranchNodeExclusive, node, NodeAssigned, 1000 + node}, []byte(fmt.Sprintf("assigned-%d", node)))
		f.put(Path{BranchNodeExclusive, node, NodeLive}, []byte{byte(node)})
	}
	for space := uint64(10); space <= 50; space += 10 {
		for dep := space * 10; dep < space*10+4; dep++ {
			f.put(Path{BranchPeers, PeersBySpace, space, dep%8 + 1}, []byte(fmt.Sprintf("peer-%d", dep%8+1)))
			f.put(Path{BranchRoutes, space, dep, RoutePlacement, 1}, route(dep%8+1))
			f.put(Path{BranchDns, space, dep}, []byte(fmt.Sprintf("dns-%d", dep)))
			f.put(Path{BranchRules, RulesBySource, space, dep, 7}, []byte("rule"))
			f.put(Path{BranchRules, RulesByDest, space, dep, 7}, []byte("rule"))
		}
	}
	f.setScope(testNode, ownScope(Path{BranchRoutes, 10}, Path{BranchPeers, PeersBySpace, 10}, Path{BranchDns, 10}, Path{BranchRules, RulesBySource, 10}, Path{BranchRules, RulesByDest, 10}, Path{BranchRoutes, 20, 201}, Path{BranchDns, 20, 201}))
	f.Take()
	return f
}

func wire(t testing.TB, frame *apigen.ProjectionFrame, err error) *apigen.ProjectionFrame {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
	decoded, err := apigen.DecodeProjectionFrame(frame.Encode())
	if err != nil {
		t.Fatal(err)
	}
	return decoded
}

func (f *fixture) snapshot(t testing.TB) *apigen.ProjectionFrame {
	t.Helper()
	frame, err := Snapshot(f.tree, f.scopes[testNode], f.blockSeq)
	return wire(t, frame, err)
}

func (f *fixture) next(t testing.TB) *apigen.ProjectionFrame {
	t.Helper()
	delta := f.Take().Deltas[testNode]
	switch {
	case delta == nil:
		return nil
	case delta.Snapshot:
		return f.snapshot(t)
	}
	frame, err := Update(f.tree, f.scopes[testNode], f.blockSeq, delta.Changes)
	return wire(t, frame, err)
}

func (f *fixture) assertTaken(t testing.TB, got *Received) {
	t.Helper()
	if len(got.Scope) != len(f.scopes[testNode]) {
		t.Fatalf("the received scope has %d paths, the fold holds %d", len(got.Scope), len(f.scopes[testNode]))
	}
	for _, p := range f.scopes[testNode] {
		want, exists := f.tree.HashAt(p)
		have, held := got.Tree.HashAt(p)
		if exists != held || want != have {
			t.Fatalf("taken path %v differs from the full tree", p)
		}
		var full, pruned []string
		f.tree.Walk(p, func(at Path, leaf []byte) { full = append(full, at.Key()+string(leaf)) })
		got.Tree.Walk(p, func(at Path, leaf []byte) { pruned = append(pruned, at.Key()+string(leaf)) })
		if strings.Join(full, "|") != strings.Join(pruned, "|") {
			t.Fatalf("leaves under taken path %v differ from the full tree", p)
		}
	}
}

func (f *fixture) assertHeld(t testing.TB, got *Received) {
	t.Helper()
	if got.Tree.Root() != f.tree.Root() {
		t.Fatalf("the received tree hashes to %x, the full tree to %x", got.Tree.Root(), f.tree.Root())
	}
	f.assertTaken(t, got)
}

func leaves(n *apigen.ProjectionNode) int {
	count := 0
	if n.Kind == apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_LEAF {
		count = 1
	}
	for i := range n.Children {
		count += leaves(&n.Children[i])
	}
	return count
}

func TestSnapshotHoldsWhatTheNodeTakesAndHashesOfTheRest(t *testing.T) {
	f := newFixture()
	frame := f.snapshot(t)
	got, err := Receive(nil, testNode, frame)
	if err != nil {
		t.Fatal(err)
	}
	f.assertHeld(t, got)
	if _, ok := got.Tree.Leaf(Path{BranchRoutes, 30, 300, RoutePlacement, 1}); ok {
		t.Fatal("the node holds a route of a space it does not take")
	}
	if _, ok := got.Tree.Leaf(Path{BranchNodeExclusive, 4, NodeLive}); ok {
		t.Fatal("the node holds the branch of another node")
	}
	if _, ok := got.Tree.Leaf(Path{BranchRoutes, 20, 200, RoutePlacement, 1}); ok {
		t.Fatal("the node holds a deployment beside the one it takes")
	}
	if _, ok := got.Tree.Leaf(Path{BranchRoutes, 20, 201, RoutePlacement, 1}); !ok {
		t.Fatal("the node does not hold the one deployment it takes in space 20")
	}
}

func TestUpdateCarriesTheLevelsAboveTheScopeAndTheChanges(t *testing.T) {
	f := newFixture()
	held, err := Receive(nil, testNode, f.snapshot(t))
	if err != nil {
		t.Fatal(err)
	}

	f.blockSeq++
	f.put(Path{BranchDns, 30, 300}, []byte("elsewhere"))
	f.put(Path{BranchNodeExclusive, 5, NodeLive}, []byte("other node"))
	if frame := f.next(t); frame != nil {
		t.Fatalf("a commit outside the scope produced a frame with %d changes", len(frame.Changes))
	}

	f.blockSeq++
	f.put(Path{BranchDns, 10, 101}, []byte("dns-changed"))
	f.put(Path{BranchDns, 10, 102}, []byte("dns-102"))
	f.put(Path{BranchDns, 40, 400}, []byte("elsewhere"))
	f.del(Path{BranchRoutes, 10, 103, RoutePlacement, 1})
	frame := f.next(t)
	if frame == nil || frame.Snapshot {
		t.Fatalf("frame = %+v, want an update", frame)
	}
	if got := leaves(&frame.Tree.Value); got != 0 {
		t.Fatalf("the levels above the scope carry %d leaves", got)
	}
	if len(frame.Changes) != 2 {
		t.Fatalf("changes = %+v, want the one leaf that changed and the one branch that went", frame.Changes)
	}
	for _, change := range frame.Changes {
		at := Path(change.Path.Elements)
		switch {
		case ComparePaths(at, Path{BranchDns, 10, 101}) == 0 && !change.Removed && string(change.Node.Value.Leaf) == "dns-changed":
		case ComparePaths(at, Path{BranchRoutes, 10, 103}) == 0 && change.Removed:
		default:
			t.Fatalf("unexpected change %v removed=%v", at, change.Removed)
		}
	}
	held, err = Receive(held, testNode, frame)
	if err != nil {
		t.Fatal(err)
	}
	f.assertHeld(t, held)
	if held.Tree.Has(Path{BranchRoutes, 10, 103}) {
		t.Fatal("a removed deployment is still held")
	}
}

func TestAPathWrittenBackIsNotAChange(t *testing.T) {
	f := newFixture()
	f.blockSeq++
	f.put(Path{BranchDns, 10, 101}, []byte("other"))
	f.put(Path{BranchDns, 10, 101}, []byte("dns-101"))
	f.del(Path{BranchDns, 10, 102})
	f.put(Path{BranchDns, 10, 102}, []byte("dns-102"))
	f.put(Path{BranchDns, 10, 150}, []byte("new"))
	f.del(Path{BranchDns, 10, 150})
	if delta := f.Take().Deltas[testNode]; delta != nil {
		t.Fatalf("delta = %+v, want none", delta)
	}
}

func TestScopeChangeIsSentAsASnapshot(t *testing.T) {
	f := newFixture()
	held, err := Receive(nil, testNode, f.snapshot(t))
	if err != nil {
		t.Fatal(err)
	}
	f.blockSeq++
	f.setScope(testNode, ownScope(Path{BranchRoutes, 10}, Path{BranchPeers, PeersBySpace, 10}, Path{BranchRoutes, 30}, Path{BranchDns, 30}))
	frame := f.next(t)
	if frame == nil || !frame.Snapshot {
		t.Fatal("a scope change was not sent as a snapshot")
	}
	held, err = Receive(held, testNode, frame)
	if err != nil {
		t.Fatal(err)
	}
	f.assertHeld(t, held)
	if _, ok := held.Tree.Leaf(Path{BranchDns, 10, 100}); ok {
		t.Fatal("a path that left the scope is still held")
	}
	if _, ok := held.Tree.Leaf(Path{BranchRoutes, 30, 300, RoutePlacement, 1}); !ok {
		t.Fatal("a path that joined the scope is not held")
	}
}

func TestRandomEditsKeepTheReceivedTreeEqualToTheFullTree(t *testing.T) {
	for _, seed := range []int64{1, 2, 3, 4, 5, 6} {
		rng := rand.New(rand.NewSource(seed))
		f := newFixture()
		held, err := Receive(nil, testNode, f.snapshot(t))
		if err != nil {
			t.Fatal(err)
		}
		sent, skipped := 0, 0
		for step := 0; step < 400; step++ {
			f.blockSeq++
			for edits := 1 + rng.Intn(4); edits > 0; edits-- {
				space := uint64(10 * (1 + rng.Intn(6)))
				dep := space*10 + uint64(rng.Intn(6))
				switch rng.Intn(10) {
				case 0:
					f.put(Path{BranchRoutes, space, dep, RoutePlacement, uint64(1 + rng.Intn(2))}, route(uint64(1+rng.Intn(9))))
				case 1:
					f.del(Path{BranchRoutes, space, dep, RoutePlacement, uint64(1 + rng.Intn(2))})
				case 2:
					f.put(Path{BranchDns, space, dep}, []byte(fmt.Sprintf("dns-%d", rng.Intn(4))))
				case 3:
					f.del(Path{BranchDns, space, dep})
				case 4:
					f.put(Path{BranchRules, uint64(1 + rng.Intn(2)), space, dep, uint64(rng.Intn(3))}, []byte{byte(rng.Intn(3))})
				case 5:
					f.del(Path{BranchRules, uint64(1 + rng.Intn(2)), space, dep, uint64(rng.Intn(3))})
				case 6:
					node := uint64(1 + rng.Intn(9))
					if rng.Intn(3) == 0 {
						f.del(Path{BranchPeers, PeersBySpace, space, node})
					} else {
						f.put(Path{BranchPeers, PeersBySpace, space, node}, []byte(fmt.Sprintf("peer-%d-%d", node, rng.Intn(3))))
					}
				case 7:
					node := uint64(1 + rng.Intn(8))
					f.put(Path{BranchNodeExclusive, node, NodeAssigned, uint64(1000 + rng.Intn(5))}, []byte{byte(rng.Intn(5))})
				case 8:
					node := uint64(1 + rng.Intn(8))
					f.del(Path{BranchNodeExclusive, node, NodeAssigned, uint64(1000 + rng.Intn(5))})
				case 9:
					if rng.Intn(4) == 0 {
						other := uint64(10 * (1 + rng.Intn(6)))
						f.setScope(testNode, ownScope(Path{BranchRoutes, space}, Path{BranchPeers, PeersBySpace, space}, Path{BranchDns, space}, Path{BranchRules, RulesBySource, space}, Path{BranchRoutes, other, other*10 + 1}, Path{BranchDns, other, other * 10}))
					}
				}
			}
			frame := f.next(t)
			if frame == nil {
				skipped++
				f.assertTaken(t, held)
				continue
			}
			sent++
			held, err = Receive(held, testNode, frame)
			if err != nil {
				t.Fatalf("seed %d step %d: %v", seed, step, err)
			}
			f.assertHeld(t, held)
		}
		if sent == 0 || skipped == 0 {
			t.Fatalf("seed %d: %d frames sent and %d commits skipped, want both", seed, sent, skipped)
		}
	}
}

func find(n *apigen.ProjectionNode, kind apigen.ProjectionNodeKind, path Path, want Path) *apigen.ProjectionNode {
	if n.Kind == kind && (want == nil || ComparePaths(path, want) == 0) {
		return n
	}
	for i := range n.Children {
		if got := find(&n.Children[i], kind, append(append(Path{}, path...), n.Children[i].Key), want); got != nil {
			return got
		}
	}
	return nil
}

func withSibling(n *apigen.ProjectionNode) *apigen.ProjectionNode {
	if len(n.Siblings) > 0 {
		return n
	}
	for i := range n.Children {
		if got := withSibling(&n.Children[i]); got != nil {
			return got
		}
	}
	return nil
}

func TestReceiveRefusesATreeThatDoesNotMatchItsRoot(t *testing.T) {
	f := newFixture()
	leaf := apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_LEAF
	branch := apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_BRANCH
	cases := map[string]func(*apigen.ProjectionFrame){
		"a changed leaf": func(frame *apigen.ProjectionFrame) {
			find(&frame.Tree.Value, leaf, nil, Path{BranchDns, 10, 100}).Leaf = []byte("forged")
		},
		"a changed hash of a branch that is not taken": func(frame *apigen.ProjectionFrame) {
			withSibling(&frame.Tree.Value).Siblings[0][0] ^= 1
		},
		"a leaf moved to another key": func(frame *apigen.ProjectionFrame) {
			find(&frame.Tree.Value, leaf, nil, Path{BranchDns, 10, 100}).Key = 109
		},
		"another root": func(frame *apigen.ProjectionFrame) {
			frame.Root[5] ^= 1
		},
		"a removed child": func(frame *apigen.ProjectionFrame) {
			routes := find(&frame.Tree.Value, branch, nil, Path{BranchRoutes, 10})
			routes.Children = routes.Children[1:]
		},
		"a list of changes": func(frame *apigen.ProjectionFrame) {
			frame.Changes = []apigen.ProjectionChange{{Path: apigen.ProjectionPath{Elements: Path{BranchDns, 10, 100}}, Removed: true}}
		},
		"no tree": func(frame *apigen.ProjectionFrame) {
			frame.Tree = apigen.Maybe[apigen.ProjectionNode]{}
		},
	}
	for name, tamper := range cases {
		frame := f.snapshot(t)
		tamper(frame)
		if _, err := Receive(nil, testNode, frame); err == nil {
			t.Errorf("a frame with %s was accepted", name)
		}
	}
	if _, err := Receive(nil, testNode, f.snapshot(t)); err != nil {
		t.Fatal(err)
	}
}

func TestReceiveRefusesAScopePathWithAChildWithheld(t *testing.T) {
	f := newFixture()
	narrow := make([]Path, 0, len(f.scopes[testNode]))
	for _, p := range f.scopes[testNode] {
		if ComparePaths(p, Path{BranchRoutes, 10}) == 0 {
			p = Path{BranchRoutes, 10, 100}
		}
		narrow = append(narrow, p)
	}
	frame, err := Snapshot(f.tree, narrow, f.blockSeq)
	_, err = Receive(nil, testNode, wire(t, frame, err))
	if err == nil || !strings.Contains(err.Error(), "not received in full") {
		t.Fatalf("a frame that hashes to the root but withholds a route in scope: %v", err)
	}
}

func TestReceiveRefusesAnUpdateItCannotApply(t *testing.T) {
	change := func(f *fixture) *apigen.ProjectionFrame {
		f.blockSeq++
		f.put(Path{BranchDns, 10, 101}, []byte("dns-changed"))
		return f.next(t)
	}
	held := func(f *fixture) *Received {
		got, err := Receive(nil, testNode, f.snapshot(t))
		if err != nil {
			t.Fatal(err)
		}
		return got
	}

	f := newFixture()
	if _, err := Receive(nil, testNode, change(f)); err == nil {
		t.Fatal("an update was accepted with no tree held")
	}

	f = newFixture()
	other := newFixture()
	other.put(Path{BranchDns, 10, 102}, []byte("diverged"))
	if _, err := Receive(held(other), testNode, change(f)); err == nil {
		t.Fatal("an update was accepted over a tree it was not built for")
	}

	f = newFixture()
	base := held(f)
	update := change(f)
	update.BlockSeq = base.BlockSeq
	if _, err := Receive(base, testNode, update); err == nil {
		t.Fatal("an update at the block of the held tree was accepted")
	}

	cases := map[string]func(*apigen.ProjectionFrame){
		"a change outside the scope": func(frame *apigen.ProjectionFrame) {
			frame.Changes[0].Path.Elements = Path{BranchDns, 30, 300}
		},
		"a change of the scope leaf": func(frame *apigen.ProjectionFrame) {
			frame.Changes[0].Path.Elements = Path{BranchNodeExclusive, testNode, NodeScope}
			frame.Changes[0].Node.Value.Key = NodeScope
		},
		"a change with the content of another key": func(frame *apigen.ProjectionFrame) {
			frame.Changes[0].Node.Value.Key++
		},
		"a change with other content": func(frame *apigen.ProjectionFrame) {
			frame.Changes[0].Node.Value.Leaf = []byte("forged")
		},
		"a change left out": func(frame *apigen.ProjectionFrame) {
			frame.Changes = nil
		},
		"a removal of a path that is not held": func(frame *apigen.ProjectionFrame) {
			frame.Changes = append(frame.Changes, apigen.ProjectionChange{Path: apigen.ProjectionPath{Elements: Path{BranchDns, 10, 999}}, Removed: true})
		},
		"a removal of a path that is still there": func(frame *apigen.ProjectionFrame) {
			frame.Changes = append(frame.Changes, apigen.ProjectionChange{Path: apigen.ProjectionPath{Elements: Path{BranchDns, 10, 100}}, Removed: true})
		},
	}
	for name, tamper := range cases {
		f := newFixture()
		base := held(f)
		update := change(f)
		tamper(update)
		if _, err := Receive(base, testNode, update); err == nil {
			t.Errorf("an update with %s was accepted", name)
		}
	}
}

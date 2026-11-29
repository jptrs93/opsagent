package projection

import (
	"fmt"
	"math/rand"
	"testing"
)

func TestRootDependsOnContentNotOnTheOrderOfEdits(t *testing.T) {
	rng := rand.New(rand.NewSource(3))
	type entry struct {
		path Path
		leaf []byte
	}
	var entries []entry
	used := make(map[string]bool)
	for i := 0; len(entries) < 400; i++ {
		path := Path{uint64(2 + rng.Intn(6)), uint64(rng.Intn(9)), rng.Uint64() >> uint(rng.Intn(60))}
		extra := Path{path[0], path[1], path[2] ^ 1}
		if used[path.Key()] || used[extra.Key()] {
			continue
		}
		used[path.Key()], used[extra.Key()] = true, true
		entries = append(entries, entry{path: path, leaf: []byte(fmt.Sprintf("leaf-%d", i))})
	}
	build := func(order []int, noise bool) Hash {
		tree := NewTree()
		for _, i := range order {
			e := entries[i]
			if noise {
				extra := append(append(Path{}, e.path[:2]...), e.path[2]^1)
				tree.Put(extra, []byte("gone"))
				tree.Put(e.path, []byte("first"))
				tree.Put(e.path, e.leaf)
				tree.Delete(extra)
				continue
			}
			tree.Put(e.path, e.leaf)
		}
		return tree.Root()
	}
	order := rng.Perm(len(entries))
	want := build(order, false)
	for round := 0; round < 5; round++ {
		rng.Shuffle(len(order), func(i, j int) { order[i], order[j] = order[j], order[i] })
		if got := build(order, round%2 == 1); got != want {
			t.Fatalf("round %d: the root depends on the order of edits", round)
		}
	}
}

func TestPutAndDeleteReportAChangeOfContent(t *testing.T) {
	tree := NewTree()
	if !tree.Put(Path{BranchRoutes, 10, 100, 1}, []byte("a")) {
		t.Fatal("a put of a new leaf reported nothing")
	}
	before := tree.Root()
	if tree.Put(Path{BranchRoutes, 10, 100, 1}, []byte("a")) || tree.Root() != before {
		t.Fatal("a put of the same bytes changed the tree")
	}
	if !tree.Put(Path{BranchRoutes, 10, 100, 1}, []byte("b")) || tree.Root() == before {
		t.Fatal("a put of other bytes did not change the root")
	}
	if !tree.Delete(Path{BranchRoutes, 10, 100, 1}) {
		t.Fatal("delete of a leaf reported nothing")
	}
	if tree.Has(Path{BranchRoutes}) {
		t.Fatal("a branch left empty stayed in the tree")
	}
	if tree.Delete(Path{BranchRoutes, 10, 100, 1}) {
		t.Fatal("a delete of an absent leaf reported a change")
	}
	if tree.Root() != NewTree().Root() {
		t.Fatal("a tree emptied by deletes does not hash as an empty tree")
	}
}

func TestHeldBranchOutlivesItsLastLeaf(t *testing.T) {
	tree := NewTree()
	tree.Hold(Path{BranchRoutes, 10})
	if !tree.Has(Path{BranchRoutes, 10}) {
		t.Fatal("a held path is not in the tree")
	}
	held := tree.Root()
	if held == NewTree().Root() {
		t.Fatal("a held empty branch hashes as nothing")
	}
	tree.Put(Path{BranchRoutes, 10, 100, 1}, []byte("a"))
	tree.Delete(Path{BranchRoutes, 10, 100, 1})
	if !tree.Has(Path{BranchRoutes, 10}) || tree.Root() != held {
		t.Fatal("a held branch did not return to its empty state with its last leaf")
	}
	tree.Release(Path{BranchRoutes, 10})
	if tree.Has(Path{BranchRoutes}) || tree.Root() != NewTree().Root() {
		t.Fatal("releasing an empty branch did not remove it")
	}
}

func TestRemoveDropsEverythingUnderAPath(t *testing.T) {
	tree := NewTree()
	tree.Hold(Path{BranchRoutes, 10})
	empty := tree.Root()
	tree.Put(Path{BranchRoutes, 10, 100, 4, 1}, []byte("a"))
	tree.Put(Path{BranchRoutes, 10, 100, 5, 1, 2}, []byte("b"))
	if !tree.Remove(Path{BranchRoutes, 10, 100}) || tree.Root() != empty {
		t.Fatal("removing a branch did not leave the held parent empty")
	}
	if tree.Remove(Path{BranchRoutes, 10, 100}) {
		t.Fatal("removing an absent path reported a change")
	}
}

func TestNormalizeScopeDropsCoveredPaths(t *testing.T) {
	got := NormalizeScope([]Path{{BranchRoutes, 10, 100}, {BranchDns, 10}, {BranchRoutes, 10}, {BranchRoutes, 10}, {BranchRoutes, 20, 200}, {BranchDns, 10, 5}})
	want := []Path{{BranchRoutes, 10}, {BranchRoutes, 20, 200}, {BranchDns, 10}}
	if len(got) != len(want) {
		t.Fatalf("normalized scope = %v, want %v", got, want)
	}
	for i := range want {
		if ComparePaths(got[i], want[i]) != 0 {
			t.Fatalf("normalized scope = %v, want %v", got, want)
		}
	}
}

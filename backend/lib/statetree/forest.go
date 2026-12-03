package statetree

import (
	"bytes"
	"encoding/json"
	"fmt"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

// Change is one change of a commit to a tree. A removed path is gone with
// everything under it. Any other change is the leaf now at the path: Leaf as
// the tree holds it and Public as a viewer receives it.
type Change struct {
	Ref
	Removed bool
	Leaf    []byte
	Public  []byte
}

type before struct {
	leaf []byte
	was  bool
}

// Forest is the state trees with the set of leaves changed since the
// last Take. It is not safe for concurrent use.
type Forest struct {
	trees   map[apigen.StateTree]*projection.Tree
	touched map[string]before
}

func NewForest() *Forest {
	f := &Forest{trees: make(map[apigen.StateTree]*projection.Tree), touched: make(map[string]before)}
	for _, t := range Trees {
		f.trees[t] = projection.NewTree()
	}
	return f
}

func (f *Forest) touch(r Ref) {
	key := r.key()
	if _, seen := f.touched[key]; seen {
		return
	}
	leaf, was := f.trees[r.Tree].Leaf(r.Path)
	f.touched[key] = before{leaf: leaf, was: was}
}

func (f *Forest) Put(r Ref, leaf []byte) {
	f.touch(r)
	f.trees[r.Tree].Put(r.Path, leaf)
}

func (f *Forest) Delete(r Ref) {
	f.touch(r)
	f.trees[r.Tree].Delete(r.Path)
}

func (f *Forest) Has(r Ref) bool { return f.trees[r.Tree].Has(r.Path) }

func (f *Forest) Leaf(r Ref) ([]byte, bool) { return f.trees[r.Tree].Leaf(r.Path) }

// Children lists the keys under r in key order.
func (f *Forest) Children(r Ref) []uint64 { return f.trees[r.Tree].Children(r.Path) }

// Walk visits every leaf at or under r in path order.
func (f *Forest) Walk(r Ref, fn func(Ref, []byte)) {
	f.trees[r.Tree].Walk(r.Path, func(p Path, leaf []byte) { fn(Ref{Tree: r.Tree, Path: p}, leaf) })
}

// Sync makes the leaves under r exactly the given ones, keyed by Ref key.
func (f *Forest) Sync(r Ref, leaves map[string][]byte) {
	var gone []Ref
	f.Walk(r, func(at Ref, _ []byte) {
		if _, keep := leaves[at.key()]; !keep {
			gone = append(gone, at)
		}
	})
	for _, at := range gone {
		f.Delete(at)
	}
	for key, leaf := range leaves {
		f.Put(refOf(key), leaf)
	}
}

// Leaves collects leaves for Sync.
type Leaves map[string][]byte

func (l Leaves) Set(r Ref, leaf []byte) { l[r.key()] = leaf }

// Take returns the changes since the last Take, in tree then path order.
func (f *Forest) Take() []Change {
	var out []Change
	removed := make(map[string]struct{})
	for key, was := range f.touched {
		r := refOf(key)
		tree := f.trees[r.Tree]
		leaf, is := tree.Leaf(r.Path)
		switch {
		case is && (!was.was || !bytes.Equal(was.leaf, leaf)):
			out = append(out, Change{Ref: r, Leaf: leaf, Public: PublicLeaf(leaf)})
		case !is && was.was:
			top := r.Path
			for len(top) > 1 && !tree.Has(top[:len(top)-1]) {
				top = top[:len(top)-1]
			}
			gone := Ref{Tree: r.Tree, Path: top}
			if _, seen := removed[gone.key()]; !seen {
				removed[gone.key()] = struct{}{}
				out = append(out, Change{Ref: gone, Removed: true})
			}
		}
	}
	clear(f.touched)
	slices.SortFunc(out, func(a, b Change) int { return compareRefs(a.Ref, b.Ref) })
	return out
}

// Discard forgets the changes since the last Take.
func (f *Forest) Discard() { clear(f.touched) }

// Dump is every leaf of the trees by Ref key.
func (f *Forest) Dump() map[string][]byte {
	out := make(map[string][]byte)
	for _, t := range Trees {
		f.Walk(Ref{Tree: t}, func(r Ref, leaf []byte) { out[r.key()] = leaf })
	}
	return out
}

// Describe names the path a Dump key stands for.
func Describe(key string) string {
	r := refOf(key)
	return fmt.Sprintf("%v %v", r.Tree, []uint64(r.Path))
}

// DescribeLeaf prints a leaf for a failure message.
func DescribeLeaf(leaf []byte) string {
	decoded, err := apigen.DecodeStateLeaf(leaf)
	if err != nil {
		return fmt.Sprintf("%x (%v)", leaf, err)
	}
	out, err := json.Marshal(decoded.Value)
	if err != nil {
		return fmt.Sprintf("%x (%v)", leaf, err)
	}
	return string(out)
}

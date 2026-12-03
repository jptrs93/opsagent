package projection

import (
	"bytes"
	"fmt"
	"slices"
	"sort"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const (
	opChild = 0xFE
	opHash  = 0xFF
)

type pruner struct {
	taken    map[string]struct{}
	above    map[string][]uint64
	snapshot bool
}

func newPruner(scope []Path, snapshot bool) *pruner {
	b := &pruner{taken: make(map[string]struct{}), above: make(map[string][]uint64), snapshot: snapshot}
	for _, p := range scope {
		b.taken[p.Key()] = struct{}{}
		for i := 0; i < len(p); i++ {
			key := p[:i].Key()
			b.above[key] = append(b.above[key], p[i])
		}
	}
	return b
}

func (b *pruner) node(n *treeNode, p Path) apigen.ProjectionNode {
	key := p.Key()
	if _, ok := b.taken[key]; ok {
		if b.snapshot {
			return whole(n)
		}
		return apigen.ProjectionNode{Key: n.key, Kind: apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_KEEP}
	}
	out := apigen.ProjectionNode{Key: n.key, Kind: apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_BRANCH}
	listed := b.above[key]
	slices.Sort(listed)
	b.skeleton(n.kids, slices.Compact(listed), p, &out)
	return out
}

func whole(n *treeNode) apigen.ProjectionNode {
	if n.kind == kindLeaf {
		return apigen.ProjectionNode{Key: n.key, Kind: apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_LEAF, Leaf: n.leaf}
	}
	out := apigen.ProjectionNode{Key: n.key, Kind: apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_BRANCH}
	critWalk(n.kids, func(c *treeNode) { out.Children = append(out.Children, whole(c)) })
	return out
}

func (b *pruner) skeleton(c *crit, listed []uint64, p Path, out *apigen.ProjectionNode) {
	if c == nil {
		return
	}
	if len(listed) == 0 || (c.node != nil && listed[0] != c.node.key) {
		hash := c.sum()
		out.Skeleton = append(out.Skeleton, opHash)
		out.Siblings = append(out.Siblings, hash[:])
		return
	}
	if c.node != nil {
		out.Skeleton = append(out.Skeleton, opChild)
		out.Children = append(out.Children, b.node(c.node, append(append(Path{}, p...), c.node.key)))
		return
	}
	out.Skeleton = append(out.Skeleton, c.bit)
	split := sort.Search(len(listed), func(i int) bool { return bitOf(listed[i], c.bit) })
	b.skeleton(c.l, listed[:split:split], p, out)
	b.skeleton(c.r, listed[split:], p, out)
}

func frame(t *Tree, scope []Path, blockSeq int64, snapshot bool) (*apigen.ProjectionFrame, error) {
	if len(scope) == 0 {
		return nil, fmt.Errorf("the scope is empty")
	}
	for _, p := range scope {
		if len(p) == 0 || !t.Has(p) {
			return nil, fmt.Errorf("scope path %v is not in the tree", p)
		}
	}
	root := t.Root()
	return &apigen.ProjectionFrame{
		BlockSeq: blockSeq,
		Root:     root[:],
		Snapshot: snapshot,
		Tree:     apigen.Some(newPruner(scope, snapshot).node(t.root, nil)),
	}, nil
}

func Snapshot(t *Tree, scope []Path, blockSeq int64) (*apigen.ProjectionFrame, error) {
	return frame(t, scope, blockSeq, true)
}

func Update(t *Tree, scope []Path, blockSeq int64, changes []Change) (*apigen.ProjectionFrame, error) {
	out, err := frame(t, scope, blockSeq, false)
	if err != nil {
		return nil, err
	}
	for _, change := range changes {
		item := apigen.ProjectionChange{Path: apigen.ProjectionPath{Elements: change.Path}, Removed: change.Removed}
		if !change.Removed {
			n := t.at(change.Path)
			if n == nil {
				return nil, fmt.Errorf("changed path %v is not in the tree", change.Path)
			}
			item.Node = apigen.Some(whole(n))
		}
		out.Changes = append(out.Changes, item)
	}
	return out, nil
}

type skeletonReader struct {
	ops      []byte
	children []*treeNode
	siblings [][]byte
}

// fold recomputes the trie hash from the skeleton. It checks that every
// listed child sits where the bits of its key place it, so that a child
// cannot be shown in one place and hidden in another.
func (r *skeletonReader) fold(parentBit int) (Hash, []uint64, error) {
	if len(r.ops) == 0 {
		return Hash{}, nil, fmt.Errorf("skeleton ends early")
	}
	op := r.ops[0]
	r.ops = r.ops[1:]
	switch {
	case op == opHash:
		if len(r.siblings) == 0 || len(r.siblings[0]) != len(Hash{}) {
			return Hash{}, nil, fmt.Errorf("skeleton names a sibling hash that is missing")
		}
		var hash Hash
		copy(hash[:], r.siblings[0])
		r.siblings = r.siblings[1:]
		return hash, nil, nil
	case op == opChild:
		if len(r.children) == 0 {
			return Hash{}, nil, fmt.Errorf("skeleton names a child that is missing")
		}
		child := r.children[0]
		r.children = r.children[1:]
		return trieLeafHash(child.key, child.sum()), []uint64{child.key}, nil
	case int(op) <= parentBit || op > 63:
		return Hash{}, nil, fmt.Errorf("skeleton fork at bit %d under bit %d", op, parentBit)
	}
	left, leftKeys, err := r.fold(int(op))
	if err != nil {
		return Hash{}, nil, err
	}
	right, rightKeys, err := r.fold(int(op))
	if err != nil {
		return Hash{}, nil, err
	}
	keys := append(leftKeys, rightKeys...)
	for _, key := range leftKeys {
		if bitOf(key, op) {
			return Hash{}, nil, fmt.Errorf("child %d is on the wrong side of bit %d", key, op)
		}
	}
	for _, key := range rightKeys {
		if !bitOf(key, op) {
			return Hash{}, nil, fmt.Errorf("child %d is on the wrong side of bit %d", key, op)
		}
	}
	if len(keys) > 1 && op > 0 && keys[0]>>(64-uint(op)) != keys[len(keys)-1]>>(64-uint(op)) {
		return Hash{}, nil, fmt.Errorf("children under bit %d do not share its prefix", op)
	}
	return trieBranchHash(op, left, right), keys, nil
}

func build(in *apigen.ProjectionNode) (*treeNode, error) {
	switch in.Kind {
	case apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_LEAF:
		return &treeNode{key: in.Key, kind: kindLeaf, leaf: in.Leaf}, nil
	case apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_BRANCH:
	default:
		return nil, fmt.Errorf("content at %d has kind %d", in.Key, in.Kind)
	}
	if len(in.Skeleton) > 0 || len(in.Siblings) > 0 {
		return nil, fmt.Errorf("content at %d is pruned", in.Key)
	}
	n := &treeNode{key: in.Key, kind: kindBranch}
	for i := range in.Children {
		if i > 0 && in.Children[i-1].Key >= in.Children[i].Key {
			return nil, fmt.Errorf("children of %d are not in key order", in.Key)
		}
		child, err := build(&in.Children[i])
		if err != nil {
			return nil, err
		}
		n.addChild(child)
	}
	return n, nil
}

func merge(held *treeNode, in *apigen.ProjectionNode) (*treeNode, error) {
	switch in.Kind {
	case apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_KEEP:
		if held == nil || held.pruned || held.kind == kindStub {
			return nil, fmt.Errorf("update keeps %d, which is not held in full", in.Key)
		}
		return held, nil
	case apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_STUB:
		if len(in.Hash) != len(Hash{}) {
			return nil, fmt.Errorf("stub %d has a hash of %d bytes", in.Key, len(in.Hash))
		}
		n := &treeNode{key: in.Key, kind: kindStub}
		copy(n.hash[:], in.Hash)
		return n, nil
	case apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_LEAF:
		return build(in)
	case apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_BRANCH:
	default:
		return nil, fmt.Errorf("node %d has unknown kind %d", in.Key, in.Kind)
	}
	if len(in.Skeleton) == 0 {
		return build(in)
	}
	n := &treeNode{key: in.Key, kind: kindBranch, pruned: true}
	reader := &skeletonReader{ops: in.Skeleton, siblings: in.Siblings}
	for i := range in.Children {
		child := &in.Children[i]
		if i > 0 && in.Children[i-1].Key >= child.Key {
			return nil, fmt.Errorf("children of %d are not in key order", in.Key)
		}
		var below *treeNode
		if held != nil && held.kind == kindBranch {
			below = held.child(child.Key)
		}
		merged, err := merge(below, child)
		if err != nil {
			return nil, err
		}
		n.addChild(merged)
		reader.children = append(reader.children, merged)
	}
	children, _, err := reader.fold(-1)
	if err != nil {
		return nil, fmt.Errorf("branch %d: %w", in.Key, err)
	}
	if len(reader.ops) > 0 || len(reader.children) > 0 || len(reader.siblings) > 0 {
		return nil, fmt.Errorf("branch %d: skeleton does not account for every child and sibling", in.Key)
	}
	n.hash = branchHash(children)
	return n, nil
}

func (t *Tree) whole(p Path) bool {
	n := t.at(p)
	return n != nil && n.kind != kindStub && !n.pruned
}

func (t *Tree) place(p Path, n *treeNode) {
	nodes := t.ensure(p[:len(p)-1])
	parent := nodes[len(nodes)-1]
	if parent.child(n.key) != nil {
		parent.removeChild(n.key)
	}
	parent.addChild(n)
	stale(nodes)
}

func under(scope []Path, p Path) bool {
	for _, taken := range scope {
		if p.HasPrefix(taken) {
			return true
		}
	}
	return false
}

type Received struct {
	Tree     *Tree
	Scope    []Path
	BlockSeq int64
}

// An update edits the held tree in place, so after an error the held tree is
// not to be used again.
func Receive(prev *Received, nodeID uint64, in *apigen.ProjectionFrame) (*Received, error) {
	if !in.Tree.Present {
		return nil, fmt.Errorf("projection frame has no tree")
	}
	var held *treeNode
	if in.Snapshot {
		if len(in.Changes) > 0 {
			return nil, fmt.Errorf("projection snapshot lists changes")
		}
	} else {
		if prev == nil {
			return nil, fmt.Errorf("projection update arrived before a snapshot")
		}
		if in.BlockSeq <= prev.BlockSeq {
			return nil, fmt.Errorf("projection update at block %d does not follow the tree held at block %d", in.BlockSeq, prev.BlockSeq)
		}
		scopeLeaf := Path{BranchNodeExclusive, nodeID, NodeScope}
		for i := range in.Changes {
			change := &in.Changes[i]
			at := Path(change.Path.Elements)
			if len(at) == 0 || !under(prev.Scope, at) {
				return nil, fmt.Errorf("changed path %v is under no path of the scope", at)
			}
			if ComparePaths(at, scopeLeaf) == 0 || scopeLeaf.HasPrefix(at) {
				return nil, fmt.Errorf("an update changes the scope of node %d", nodeID)
			}
			if change.Removed {
				if !prev.Tree.Remove(at) {
					return nil, fmt.Errorf("removed path %v is not held", at)
				}
				continue
			}
			if !change.Node.Present {
				return nil, fmt.Errorf("changed path %v has no content", at)
			}
			if change.Node.Value.Key != at[len(at)-1] {
				return nil, fmt.Errorf("changed path %v carries the content of key %d", at, change.Node.Value.Key)
			}
			n, err := build(&change.Node.Value)
			if err != nil {
				return nil, fmt.Errorf("changed path %v: %w", at, err)
			}
			prev.Tree.place(at, n)
		}
		held = prev.Tree.root
	}
	root, err := merge(held, &in.Tree.Value)
	if err != nil {
		return nil, err
	}
	if root.kind != kindBranch || !root.pruned {
		return nil, fmt.Errorf("projection frame does not hold the levels above the scope")
	}
	if sum := root.sum(); !bytes.Equal(sum[:], in.Root) {
		return nil, fmt.Errorf("projection tree hashes to %x, the frame states %x", sum[:8], in.Root)
	}
	tree := &Tree{root: root}
	leaf, ok := tree.Leaf(Path{BranchNodeExclusive, nodeID, NodeScope})
	if !ok {
		return nil, fmt.Errorf("projection tree has no scope for node %d", nodeID)
	}
	scope, err := DecodeScope(leaf)
	if err != nil {
		return nil, fmt.Errorf("decoding the scope of node %d: %w", nodeID, err)
	}
	own := false
	for i, p := range scope {
		if len(p) == 0 || (i > 0 && (ComparePaths(scope[i-1], p) >= 0 || p.HasPrefix(scope[i-1]))) {
			return nil, fmt.Errorf("the scope of node %d is not a list of separate paths in order", nodeID)
		}
		if !tree.whole(p) {
			return nil, fmt.Errorf("scope path %v was not received in full", p)
		}
		own = own || ComparePaths(p, Path{BranchNodeExclusive, nodeID}) == 0
	}
	if !own {
		return nil, fmt.Errorf("the scope of node %d does not hold its own branch", nodeID)
	}
	return &Received{Tree: tree, Scope: scope, BlockSeq: in.BlockSeq}, nil
}

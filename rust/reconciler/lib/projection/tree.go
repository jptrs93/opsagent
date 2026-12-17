// Package projection holds the node projection tree, described in
// docs/engineering/networking.md.
package projection

import (
	"bytes"
	"crypto/sha256"
	"math/bits"
)

const (
	BranchCluster       = 2
	BranchNodeExclusive = 3
	BranchPeers         = 4
	BranchRoutes        = 5
	BranchDns           = 6
	BranchRules         = 7
	BranchAcme          = 8

	NodeAssigned = 4
	NodeLive     = 5
	NodeScope    = 6
	NodeSelf     = 7
	NodeEntity   = 8
	NodeProfile  = 9

	PeersBySpace   = 4
	PeersByIngress = 5

	RoutePlacement = 4
	RouteServing   = 5

	RulesBySource = 1
	RulesByDest   = 2
)

type Hash = [sha256.Size]byte

type Path []uint64

type treeNode struct {
	key   uint64
	leaf  []byte
	kind  nodeKind
	held  bool
	kids  *crit
	count int
	hash  Hash
	clean bool

	// pruned marks a branch of a pruned copy. Its hash comes from the
	// skeleton it was received with and is fixed when it is merged.
	pruned   bool
	complete bool
}

type nodeKind uint8

const (
	kindBranch nodeKind = iota
	kindLeaf
	kindStub
)

// crit is a node of the binary trie over the keys of the children of one
// branch. Its shape depends on the set of keys alone.
type crit struct {
	bit   uint8
	l, r  *crit
	node  *treeNode
	hash  Hash
	clean bool
}

func bitOf(key uint64, bit uint8) bool { return key>>(63-bit)&1 == 1 }

func critGet(c *crit, key uint64) *treeNode {
	for c != nil && c.node == nil {
		if bitOf(key, c.bit) {
			c = c.r
		} else {
			c = c.l
		}
	}
	if c != nil && c.node.key == key {
		return c.node
	}
	return nil
}

func critPut(c *crit, n *treeNode) *crit {
	if c == nil {
		return &crit{node: n}
	}
	near := c
	for near.node == nil {
		if bitOf(n.key, near.bit) {
			near = near.r
		} else {
			near = near.l
		}
	}
	return critInsert(c, n, uint8(bits.LeadingZeros64(near.node.key^n.key)))
}

func critInsert(c *crit, n *treeNode, differ uint8) *crit {
	if c.node != nil || c.bit > differ {
		branch := &crit{bit: differ}
		if bitOf(n.key, differ) {
			branch.l, branch.r = c, &crit{node: n}
		} else {
			branch.l, branch.r = &crit{node: n}, c
		}
		return branch
	}
	c.clean = false
	if bitOf(n.key, c.bit) {
		c.r = critInsert(c.r, n, differ)
	} else {
		c.l = critInsert(c.l, n, differ)
	}
	return c
}

func critDirty(c *crit, key uint64) {
	for c != nil {
		c.clean = false
		if c.node != nil {
			return
		}
		if bitOf(key, c.bit) {
			c = c.r
		} else {
			c = c.l
		}
	}
}

func critWalk(c *crit, fn func(*treeNode)) {
	if c == nil {
		return
	}
	if c.node != nil {
		fn(c.node)
		return
	}
	critWalk(c.l, fn)
	critWalk(c.r, fn)
}

func (n *treeNode) child(key uint64) *treeNode { return critGet(n.kids, key) }

func (n *treeNode) addChild(c *treeNode) {
	n.kids = critPut(n.kids, c)
	n.count++
}

// Tree is the projection tree, or a pruned copy of it. It is not safe for
// concurrent use.
type Tree struct {
	root *treeNode
}

func NewTree() *Tree { return &Tree{root: &treeNode{}} }

func (t *Tree) at(p Path) *treeNode {
	current := t.root
	for _, key := range p {
		if current = current.child(key); current == nil {
			return nil
		}
	}
	return current
}

func (t *Tree) ensure(p Path) []*treeNode {
	nodes := make([]*treeNode, 1, len(p)+1)
	nodes[0] = t.root
	current := t.root
	for _, key := range p {
		next := current.child(key)
		if next == nil {
			next = &treeNode{key: key}
			current.addChild(next)
		}
		nodes = append(nodes, next)
		current = next
	}
	return nodes
}

func stale(nodes []*treeNode) {
	for i, n := range nodes {
		n.clean = false
		if i+1 < len(nodes) {
			critDirty(n.kids, nodes[i+1].key)
		}
	}
}

func (t *Tree) Put(p Path, leaf []byte) bool {
	nodes := t.ensure(p)
	n := nodes[len(nodes)-1]
	if n.kind == kindLeaf && bytes.Equal(n.leaf, leaf) {
		return false
	}
	n.kind, n.leaf = kindLeaf, append([]byte{}, leaf...)
	stale(nodes)
	return true
}

func (t *Tree) Leaf(p Path) ([]byte, bool) {
	n := t.at(p)
	if n == nil || n.kind != kindLeaf {
		return nil, false
	}
	return n.leaf, true
}

func (t *Tree) Walk(p Path, fn func(Path, []byte)) {
	n := t.at(p)
	if n == nil {
		return
	}
	walkLeaves(n, append(Path{}, p...), fn)
}

func walkLeaves(n *treeNode, p Path, fn func(Path, []byte)) {
	if n.kind == kindStub {
		return
	}
	if n.kind == kindLeaf {
		fn(append(Path{}, p...), n.leaf)
		return
	}
	critWalk(n.kids, func(c *treeNode) {
		walkLeaves(c, append(p, c.key), fn)
	})
}

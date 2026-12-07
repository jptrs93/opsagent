// Package projection holds the node projection tree, described in
// docs/engineering/networking.md.
package projection

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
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

func (p Path) Key() string {
	b := make([]byte, 8*len(p))
	for i, v := range p {
		binary.BigEndian.PutUint64(b[8*i:], v)
	}
	return string(b)
}

func PathOf(key string) Path {
	p := make(Path, len(key)/8)
	for i := range p {
		p[i] = binary.BigEndian.Uint64([]byte(key[8*i:]))
	}
	return p
}

func (p Path) HasPrefix(prefix Path) bool {
	if len(prefix) > len(p) {
		return false
	}
	for i, v := range prefix {
		if p[i] != v {
			return false
		}
	}
	return true
}

func ComparePaths(a, b Path) int {
	for i := 0; i < len(a) && i < len(b); i++ {
		if a[i] != b[i] {
			if a[i] < b[i] {
				return -1
			}
			return 1
		}
	}
	return len(a) - len(b)
}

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

func critDelete(c *crit, key uint64) *crit {
	if c == nil {
		return nil
	}
	if c.node != nil {
		if c.node.key == key {
			return nil
		}
		return c
	}
	c.clean = false
	if bitOf(key, c.bit) {
		if c.r = critDelete(c.r, key); c.r == nil {
			return c.l
		}
	} else {
		if c.l = critDelete(c.l, key); c.l == nil {
			return c.r
		}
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

func (n *treeNode) removeChild(key uint64) {
	n.kids = critDelete(n.kids, key)
	n.count--
}

func (n *treeNode) empty() bool { return n.kind == kindBranch && n.count == 0 }

// Tree is the projection tree, or a pruned copy of it. It is not safe for
// concurrent use.
type Tree struct {
	root *treeNode
}

func NewTree() *Tree { return &Tree{root: &treeNode{}} }

func (t *Tree) walkTo(p Path) []*treeNode {
	nodes := make([]*treeNode, 1, len(p)+1)
	nodes[0] = t.root
	current := t.root
	for _, key := range p {
		current = current.child(key)
		if current == nil {
			return nil
		}
		nodes = append(nodes, current)
	}
	return nodes
}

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

func trim(nodes []*treeNode) []*treeNode {
	for len(nodes) > 1 {
		last := nodes[len(nodes)-1]
		if !last.empty() || last.held {
			break
		}
		nodes[len(nodes)-2].removeChild(last.key)
		nodes = nodes[:len(nodes)-1]
	}
	return nodes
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

func (t *Tree) Delete(p Path) bool {
	nodes := t.walkTo(p)
	if nodes == nil || nodes[len(nodes)-1].kind != kindLeaf {
		return false
	}
	n := nodes[len(nodes)-1]
	n.kind, n.leaf = kindBranch, nil
	stale(trim(nodes))
	return true
}

func (t *Tree) Remove(p Path) bool {
	nodes := t.walkTo(p)
	if nodes == nil || len(nodes) < 2 {
		return false
	}
	nodes[len(nodes)-2].removeChild(p[len(p)-1])
	stale(nodes[:len(nodes)-1])
	return true
}

func (t *Tree) Hold(p Path) {
	if existing := t.at(p); existing != nil {
		existing.held = true
		return
	}
	nodes := t.ensure(p)
	nodes[len(nodes)-1].held = true
	stale(nodes)
}

func (t *Tree) Release(p Path) {
	nodes := t.walkTo(p)
	if nodes == nil {
		return
	}
	n := nodes[len(nodes)-1]
	n.held = false
	if !n.empty() {
		return
	}
	stale(trim(nodes))
}

func (t *Tree) Has(p Path) bool { return t.at(p) != nil }

func (t *Tree) probe(p Path) (exists, leaf bool, hash Hash) {
	n := t.at(p)
	if n == nil {
		return false, false, Hash{}
	}
	if n.kind != kindLeaf {
		return true, false, Hash{}
	}
	return true, true, n.sum()
}

// Children lists the keys under a branch in key order.
func (t *Tree) Children(p Path) []uint64 {
	n := t.at(p)
	if n == nil {
		return nil
	}
	var out []uint64
	critWalk(n.kids, func(c *treeNode) { out = append(out, c.key) })
	return out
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

func (t *Tree) Paths() map[string][]byte {
	out := make(map[string][]byte)
	var visit func(n *treeNode, p Path)
	visit = func(n *treeNode, p Path) {
		switch n.kind {
		case kindLeaf:
			out[p.Key()] = append([]byte{1}, n.leaf...)
		default:
			out[p.Key()] = []byte{0}
		}
		critWalk(n.kids, func(c *treeNode) { visit(c, append(append(Path{}, p...), c.key)) })
	}
	visit(t.root, nil)
	return out
}

const (
	tagLeaf       = 0
	tagBranch     = 1
	tagTrieLeaf   = 2
	tagTrieBranch = 3
)

func leafHash(leaf []byte) Hash {
	h := sha256.New()
	h.Write([]byte{tagLeaf})
	h.Write(leaf)
	var out Hash
	h.Sum(out[:0])
	return out
}

func branchHash(children Hash) Hash {
	var b [1 + sha256.Size]byte
	b[0] = tagBranch
	copy(b[1:], children[:])
	return sha256.Sum256(b[:])
}

func trieLeafHash(key uint64, child Hash) Hash {
	var b [9 + sha256.Size]byte
	b[0] = tagTrieLeaf
	binary.BigEndian.PutUint64(b[1:], key)
	copy(b[9:], child[:])
	return sha256.Sum256(b[:])
}

func trieBranchHash(bit uint8, l, r Hash) Hash {
	var b [2 + 2*sha256.Size]byte
	b[0], b[1] = tagTrieBranch, bit
	copy(b[2:], l[:])
	copy(b[2+sha256.Size:], r[:])
	return sha256.Sum256(b[:])
}

func (c *crit) sum() Hash {
	if c == nil {
		return Hash{}
	}
	if c.node != nil {
		return trieLeafHash(c.node.key, c.node.sum())
	}
	if !c.clean {
		c.hash = trieBranchHash(c.bit, c.l.sum(), c.r.sum())
		c.clean = true
	}
	return c.hash
}

func (n *treeNode) sum() Hash {
	if n.kind == kindStub || n.pruned || n.clean {
		return n.hash
	}
	if n.kind == kindLeaf {
		n.hash = leafHash(n.leaf)
	} else {
		n.hash = branchHash(n.kids.sum())
	}
	n.clean = true
	return n.hash
}

func (t *Tree) Root() Hash { return t.root.sum() }

func (t *Tree) HashAt(p Path) (Hash, bool) {
	n := t.at(p)
	if n == nil {
		return Hash{}, false
	}
	return n.sum(), true
}

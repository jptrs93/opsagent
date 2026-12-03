package projection

import (
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type StoredNode struct {
	Path   Path
	Leaf   []byte
	Branch bool
}

type Stored struct {
	Spine       []byte
	Full        bool
	DeleteUnder []Path
	DeleteAt    []Path
	Put         []StoredNode
}

func (t *Tree) entries(p Path, fn func(StoredNode)) {
	n := t.at(p)
	if n == nil {
		return
	}
	var visit func(n *treeNode, at Path)
	visit = func(n *treeNode, at Path) {
		switch {
		case n.kind == kindLeaf:
			fn(StoredNode{Path: append(Path{}, at...), Leaf: n.leaf})
		case n.kind == kindBranch && n.count == 0:
			fn(StoredNode{Path: append(Path{}, at...), Branch: true})
		default:
			critWalk(n.kids, func(c *treeNode) { visit(c, append(at, c.key)) })
		}
	}
	visit(n, append(Path{}, p...))
}

func spineOf(in *apigen.ProjectionNode, at Path, scope map[string]struct{}) apigen.ProjectionNode {
	if _, taken := scope[at.Key()]; taken {
		return apigen.ProjectionNode{Key: in.Key, Kind: apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_KEEP}
	}
	out := *in
	out.Children = make([]apigen.ProjectionNode, len(in.Children))
	for i := range in.Children {
		out.Children[i] = spineOf(&in.Children[i], append(append(Path{}, at...), in.Children[i].Key), scope)
	}
	return out
}

func (f *Follower) remember(in *apigen.ProjectionFrame) {
	scope := make(map[string]struct{}, len(f.held.Scope))
	for _, p := range f.held.Scope {
		scope[p.Key()] = struct{}{}
	}
	f.spine = &apigen.ProjectionFrame{BlockSeq: in.BlockSeq, Root: in.Root, Tree: apigen.Some(spineOf(&in.Tree.Value, nil, scope))}
	f.snapshot = in.Snapshot
	f.changed = f.changed[:0]
	for i := range in.Changes {
		f.changed = append(f.changed, append(Path{}, in.Changes[i].Path.Elements...))
	}
}

// Stored describes the last frame applied. A caller that did not store the
// write for every frame since the last full one asks for a full one.
func (f *Follower) Stored(full bool) (*Stored, error) {
	if f.held == nil || f.spine == nil {
		return nil, fmt.Errorf("the follower holds no tree")
	}
	out := &Stored{Spine: f.spine.Encode(), Full: full || f.snapshot}
	add := func(n StoredNode) { out.Put = append(out.Put, n) }
	tree := f.held.Tree
	if out.Full {
		for _, p := range f.held.Scope {
			tree.entries(p, add)
		}
		return out, nil
	}
	seen := make(map[string]struct{})
	for _, at := range f.changed {
		out.DeleteUnder = append(out.DeleteUnder, at)
		tree.entries(at, add)
		for i := len(at) - 1; i >= 1 && under(f.held.Scope, at[:i]); i-- {
			parent := at[:i]
			if _, done := seen[parent.Key()]; done {
				continue
			}
			seen[parent.Key()] = struct{}{}
			out.DeleteAt = append(out.DeleteAt, parent)
			if n := tree.at(parent); n != nil && n.empty() {
				add(StoredNode{Path: append(Path{}, parent...), Branch: true})
			}
		}
	}
	return out, nil
}

func Restore(nodeID uint64, spine []byte, nodes []StoredNode) (*Received, error) {
	frame, err := apigen.DecodeProjectionFrame(spine)
	if err != nil {
		return nil, fmt.Errorf("decoding the stored spine: %w", err)
	}
	if !frame.Tree.Present {
		return nil, fmt.Errorf("the stored spine has no tree")
	}
	held := NewTree()
	for _, n := range nodes {
		if n.Branch {
			held.Hold(n.Path)
		} else {
			held.Put(n.Path, n.Leaf)
		}
	}
	var fill func(in *apigen.ProjectionNode, at Path) error
	fill = func(in *apigen.ProjectionNode, at Path) error {
		if in.Kind == apigen.ProjectionNodeKind_PROJECTION_NODE_KIND_KEEP {
			n := held.at(at)
			if n == nil {
				return fmt.Errorf("the stored tree has nothing at %v", at)
			}
			*in = whole(n)
			return nil
		}
		for i := range in.Children {
			if err := fill(&in.Children[i], append(append(Path{}, at...), in.Children[i].Key)); err != nil {
				return err
			}
		}
		return nil
	}
	if err := fill(&frame.Tree.Value, nil); err != nil {
		return nil, err
	}
	frame.Snapshot = true
	frame.Changes = nil
	return Receive(nil, nodeID, frame)
}

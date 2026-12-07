package core

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

type treeFixture struct {
	t        *testing.T
	nodeID   uint64
	tree     *projection.Tree
	scope    []projection.Path
	blockSeq int64
	self     apigen.ProjectionPeer
}

func newTreeFixture(t *testing.T, nodeID uint64, prefix network.Prefix) *treeFixture {
	t.Helper()
	f := &treeFixture{t: t, nodeID: nodeID, tree: projection.NewTree()}
	f.scope = projection.NormalizeScope([]projection.Path{{projection.BranchCluster}, f.own()})
	f.self = apigen.ProjectionPeer{NodeID: nodeID, UnderlayAddress: "192.0.2.1", WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=", WgListenPort: 51833}
	f.tree.Put(projection.Path{projection.BranchCluster}, prefix.Bytes())
	f.tree.Put(f.own(projection.NodeScope), projection.EncodeScope(f.scope))
	f.tree.Hold(f.own())
	f.setSelf()
	f.setLive()
	return f
}

func (f *treeFixture) own(rest ...uint64) projection.Path {
	return append(projection.Path{projection.BranchNodeExclusive, f.nodeID}, rest...)
}

func (f *treeFixture) setPrefix(prefix network.Prefix) projection.Change {
	p := projection.Path{projection.BranchCluster}
	f.tree.Put(p, prefix.Bytes())
	return projection.Change{Path: p}
}

func (f *treeFixture) setSelf() projection.Change {
	f.tree.Put(f.own(projection.NodeSelf), f.self.Encode())
	return projection.Change{Path: f.own(projection.NodeSelf)}
}

func (f *treeFixture) setLive(ids ...uint64) projection.Change {
	live := apigen.NodeDeployments{}
	for _, id := range ids {
		live.Live = append(live.Live, apigen.LiveDeployment{DeploymentID: id, VolumeID: id})
	}
	f.tree.Put(f.own(projection.NodeLive), live.Encode())
	return projection.Change{Path: f.own(projection.NodeLive)}
}

func (f *treeFixture) assign(row apigen.NodeInstance) projection.Change {
	p := f.own(projection.NodeAssigned, row.Instance.ID)
	f.tree.Put(p, row.Encode())
	return projection.Change{Path: p}
}

func (f *treeFixture) unassign(id uint64) projection.Change {
	p := f.own(projection.NodeAssigned, id)
	f.tree.Delete(p)
	if !f.tree.Has(p[:3]) {
		return projection.Change{Path: p[:3], Removed: true}
	}
	return projection.Change{Path: p, Removed: true}
}

func (f *treeFixture) wire(frame *apigen.ProjectionFrame, err error) *apigen.NodeProjection {
	f.t.Helper()
	if err != nil {
		f.t.Fatal(err)
	}
	decoded, err := apigen.DecodeProjectionFrame(frame.Encode())
	if err != nil {
		f.t.Fatal(err)
	}
	return &apigen.NodeProjection{BlockSeq: frame.BlockSeq, Tree: apigen.Some(*decoded)}
}

func (f *treeFixture) snapshot() *apigen.NodeProjection {
	f.t.Helper()
	f.blockSeq++
	return f.wire(projection.Snapshot(f.tree, f.scope, f.blockSeq))
}

func (f *treeFixture) update(changes ...projection.Change) *apigen.NodeProjection {
	f.t.Helper()
	f.blockSeq++
	return f.wire(projection.Update(f.tree, f.scope, f.blockSeq, changes))
}

func (f *treeFixture) setNode(node apigen.Node, version uint32) projection.Change {
	node.ID = f.nodeID
	leaf := apigen.NodeEntityLeaf{Node: node, Version: version}
	f.tree.Put(f.own(projection.NodeEntity), leaf.EncodeUnchecked())
	return projection.Change{Path: f.own(projection.NodeEntity)}
}

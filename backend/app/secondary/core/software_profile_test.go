package core

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

func TestTheCoreBuildsTheProxyAndCarriesTheProfileOfTheNode(t *testing.T) {
	const nodeID uint64 = 4
	tree := projection.NewTree()
	blockSeq := int64(1)
	own := projection.Path{projection.BranchNodeExclusive, nodeID}
	scope := projection.NormalizeScope([]projection.Path{{projection.BranchCluster}, own})
	entityPath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeEntity}
	profilePath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeProfile}
	livePath := projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeLive}
	tree.Put(projection.Path{projection.BranchCluster}, network.GeneratePrefix().Bytes())
	tree.Put(projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeSelf}, (&apigen.ProjectionPeer{NodeID: nodeID, WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=", WgListenPort: 51833}).Encode())
	tree.Put(projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeScope}, projection.EncodeScope(scope))
	tree.Put(livePath, (&apigen.NodeDeployments{}).Encode())
	tree.Hold(own)
	release := apigen.SoftwareRelease{Version: "v1.2.3"}
	node := apigen.NodeEntityLeaf{Node: apigen.Node{ID: nodeID, Software: apigen.Some(apigen.NodeSoftware{Agent: release, Net: release}), Profile: apigen.Some[uint64](9)}, Version: 3}
	tree.Put(entityPath, node.EncodeUnchecked())
	putProfile := func(version uint64) {
		p := apigen.DesiredProfile{Profile: apigen.NodeProfile{ID: 9, Name: "ops", Ssh: apigen.Some(apigen.SshServer{Mode: apigen.SshKeysMode_SSH_KEYS_MODE_EXACT, PasswordAuthentication: true})}, Version: version}
		tree.Put(profilePath, p.Encode())
	}
	putProfile(1)
	wire := func(frame *apigen.ProjectionFrame, err error) *apigen.NodeProjection {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		decoded, err := apigen.DecodeProjectionFrame(frame.Encode())
		if err != nil {
			t.Fatal(err)
		}
		return &apigen.NodeProjection{BlockSeq: blockSeq, Tree: apigen.Some(*decoded)}
	}
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	sess := tc.newSession()

	d := tc.frame(t, sess, wire(projection.Snapshot(tree, scope, blockSeq)))
	if !d.Software.Present || d.Software.Value.Net.Version != "v1.2.3" || d.NodeVersion != 3 {
		t.Fatalf("the software of a snapshot: %+v at version %d of the node, want v1.2.3 at version 3", d.Software, d.NodeVersion)
	}
	if len(d.Instances) != 1 || d.Instances[0].Instance.ID != nodesoftware.NetproxyInstanceID || d.Instances[0].Config.WorkloadVersion() != "v1.2.3" {
		t.Fatalf("the instances of a snapshot: %+v, want the proxy at v1.2.3", d.Instances)
	}
	if !d.Profile.Present || d.Profile.Value.Profile.ID != 9 || d.Profile.Value.Version != 1 {
		t.Fatalf("the profile of a snapshot: %+v", d.Profile)
	}

	blockSeq = 2
	putProfile(2)
	d = tc.frame(t, sess, wire(projection.Update(tree, scope, blockSeq, []projection.Change{{Path: profilePath}})))
	if !d.Profile.Present || d.Profile.Value.Version != 2 || len(d.Instances) != 0 {
		t.Fatalf("a change of the profile: %+v", d)
	}

	blockSeq = 3
	tree.Put(livePath, (&apigen.NodeDeployments{Live: []apigen.LiveDeployment{{DeploymentID: 8, VolumeID: 8}}}).Encode())
	d = tc.frame(t, sess, wire(projection.Update(tree, scope, blockSeq, []projection.Change{{Path: livePath}})))
	if !d.Profile.Present || d.Profile.Value.Version != 2 || d.NodeVersion != 3 {
		t.Fatalf("a desired state that changed no profile carries it with the version of the node: %+v, version %d", d.Profile, d.NodeVersion)
	}

	blockSeq = 4
	node.Version = 4
	tree.Put(entityPath, node.EncodeUnchecked())
	d = tc.frame(t, sess, wire(projection.Update(tree, scope, blockSeq, []projection.Change{{Path: entityPath}})))
	if d.NodeVersion != 4 || len(d.Instances) != 0 {
		t.Fatalf("a write of the node that keeps the release of the proxy: version %d with %d instances, want version 4 and no instance", d.NodeVersion, len(d.Instances))
	}

	blockSeq = 5
	tree.Delete(profilePath)
	d = tc.frame(t, sess, wire(projection.Update(tree, scope, blockSeq, []projection.Change{{Path: profilePath, Removed: true}})))
	if d.Profile.Present {
		t.Fatalf("a node that references no profile any more is handed %+v", d.Profile)
	}

	tc.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{Instance: &apigen.InstanceStatus{InstanceID: nodesoftware.NetproxyInstanceID}}})
	tc.statusMu.Lock()
	_, pending := tc.statusPending[nodesoftware.NetproxyInstanceID]
	tc.statusMu.Unlock()
	if pending {
		t.Fatal("a status of the proxy waits to be stated to the primary")
	}
}

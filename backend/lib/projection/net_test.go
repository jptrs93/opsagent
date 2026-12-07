package projection

import (
	"net/netip"
	"reflect"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
)

const (
	netKeyA = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
	netKeyB = "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI="
	netKeyC = "Q0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0M="
)

type netFixture struct {
	prefix network.Prefix
	tree   *Tree
	scope  []Path
}

func newNetFixture() *netFixture {
	f := &netFixture{prefix: network.GeneratePrefix(), tree: NewTree()}
	f.tree.Put(Path{BranchCluster}, f.prefix.Bytes())
	f.setSelf(apigen.ProjectionPeer{NodeID: 1, UnderlayAddress: "192.0.2.1", WgPublicKey: netKeyA, WgListenPort: 51833})
	f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "192.0.2.2", WgPublicKey: netKeyB, WgListenPort: 51833})
	f.place(1, 11, 21, 0, 2)
	f.serve(1, 11, 0, 2)
	f.scope = NormalizeScope([]Path{
		{BranchCluster},
		{BranchNodeExclusive, 1},
		{BranchPeers, PeersBySpace, 1},
		{BranchRoutes, 1},
		{BranchDns, 1},
		{BranchRules, RulesBySource, 1},
		{BranchRules, RulesByDest, 1},
	})
	return f
}

func (f *netFixture) setSelf(peer apigen.ProjectionPeer) {
	f.tree.Put(Path{BranchNodeExclusive, 1, NodeSelf}, peer.Encode())
}

func (f *netFixture) setPeer(space uint64, peer apigen.ProjectionPeer) {
	f.tree.Put(Path{BranchPeers, PeersBySpace, space, peer.NodeID}, peer.Encode())
}

func (f *netFixture) place(space, deployment, instance uint64, ordinal uint32, node uint64) {
	leaf := apigen.ProjectionRoute{HostingNodeID: node, Ordinal: ordinal}
	f.tree.Put(Path{BranchRoutes, space, deployment, RoutePlacement, instance}, leaf.Encode())
}

func (f *netFixture) serve(space, deployment uint64, ordinal uint32, node uint64) {
	leaf := apigen.ProjectionRoute{HostingNodeID: node, Ordinal: ordinal, Serving: true}
	f.tree.Put(Path{BranchRoutes, space, deployment, RouteServing, uint64(ordinal), node}, leaf.Encode())
}

// netView is a network as the reconciler of node 1 programs it.
type netView struct {
	BlockSeq int64
	Prefix   network.Prefix
	Remote   network.Remote
	Services []apigen.ProjectionDnsService
}

func viewOf(n *apigen.NodeNet, err error) (*netView, error) {
	if err != nil {
		return nil, err
	}
	remote, err := network.RemoteOf(n, 1)
	if err != nil {
		return nil, err
	}
	return &netView{BlockSeq: n.BlockSeq, Prefix: remote.Topology.Prefix, Remote: remote, Services: n.Services}, nil
}

func (f *netFixture) read() (*netView, error) { return viewOf(ReadNet(f.tree, 1, f.scope, 7)) }

func mustPrefix(t *testing.T) func(netip.Prefix, error) netip.Prefix {
	return func(p netip.Prefix, err error) netip.Prefix {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		return p
	}
}

func TestReadNetUsesOnlyRemoteRouteHosts(t *testing.T) {
	f := newNetFixture()
	f.setPeer(1, apigen.ProjectionPeer{NodeID: 3, UnderlayAddress: "192.0.2.3", WgPublicKey: netKeyC, WgListenPort: 51833})
	f.place(1, 10, 20, 0, 1)
	f.serve(1, 10, 0, 1)
	net, err := f.read()
	if err != nil {
		t.Fatal(err)
	}
	topology := net.Remote.Topology
	if net.BlockSeq != 7 || net.Prefix != f.prefix || topology.Prefix != f.prefix || topology.LocalNodeID != 1 {
		t.Fatalf("net = %+v", net)
	}
	if len(topology.Peers) != 1 || topology.Peers[0].NodeID != 2 {
		t.Fatalf("peers = %+v, want only node 2", topology.Peers)
	}
	if topology.Peers[0].Endpoint != netip.MustParseAddr("192.0.2.2") {
		t.Fatalf("peer endpoint = %+v", topology.Peers[0])
	}
	if topology.Peers[0].WGKey != netKeyB || topology.Peers[0].WGPort != 51833 {
		t.Fatalf("peer transport = %+v, want key B on 51833", topology.Peers[0])
	}
	if topology.LocalWGPort != 51833 {
		t.Fatalf("local wg port = %d, want 51833", topology.LocalWGPort)
	}
	must := mustPrefix(t)
	want := []network.RemoteRoute{
		{Prefix: must(f.prefix.InstanceCIDR(1, 11, 0)), NodeID: 2},
		{Prefix: must(f.prefix.PlacementCIDR(1, 11, 0, 21)), NodeID: 2},
	}
	slices.SortFunc(want, func(a, b network.RemoteRoute) int { return compareText(a.Prefix.String(), b.Prefix.String()) })
	if !slices.Equal(topology.Routes, want) {
		t.Fatalf("routes = %+v, want the two remote routes of node 2 %+v", topology.Routes, want)
	}
}

func compareText(a, b string) int {
	switch {
	case a < b:
		return -1
	case a > b:
		return 1
	}
	return 0
}

func TestReadNetLeavesOutARouteTheNodeHosts(t *testing.T) {
	f := newNetFixture()
	f.tree = NewTree()
	f.tree.Put(Path{BranchCluster}, f.prefix.Bytes())
	f.setSelf(apigen.ProjectionPeer{NodeID: 1, WgPublicKey: netKeyA, WgListenPort: 51833})
	f.place(1, 10, 20, 0, 1)
	f.serve(1, 10, 0, 1)
	net, err := f.read()
	if err != nil {
		t.Fatalf("a node with no underlay that hosts every route in its scope: %v", err)
	}
	if len(net.Remote.Topology.Routes) != 0 || len(net.Remote.Topology.Peers) != 0 {
		t.Fatalf("topology = %+v, want no remote route and no peer", net.Remote.Topology)
	}
}

func TestReadNetRejectsWhatANodeCannotProgram(t *testing.T) {
	tests := map[string]func(f *netFixture){
		"no cluster prefix": func(f *netFixture) { f.tree.Delete(Path{BranchCluster}) },
		"no self entry":     func(f *netFixture) { f.tree.Delete(Path{BranchNodeExclusive, 1, NodeSelf}) },
		"self entry of another node": func(f *netFixture) {
			f.setSelf(apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "192.0.2.1", WgPublicKey: netKeyA, WgListenPort: 51833})
		},
		"local node with no underlay": func(f *netFixture) {
			f.setSelf(apigen.ProjectionPeer{NodeID: 1, WgPublicKey: netKeyA, WgListenPort: 51833})
		},
		"remote host with no underlay": func(f *netFixture) {
			f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, WgPublicKey: netKeyB, WgListenPort: 51833})
		},
		"remote host in no peer group": func(f *netFixture) {
			f.tree.Delete(Path{BranchPeers, PeersBySpace, 1, 2})
		},
		"remote host in a peer group outside the scope": func(f *netFixture) {
			f.tree.Delete(Path{BranchPeers, PeersBySpace, 1, 2})
			f.setPeer(9, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "192.0.2.2", WgPublicKey: netKeyB, WgListenPort: 51833})
		},
		"mixed family": func(f *netFixture) {
			f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "2001:db8::2", WgPublicKey: netKeyB, WgListenPort: 51833})
		},
		"invalid underlay": func(f *netFixture) {
			f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "not-an-ip", WgPublicKey: netKeyB, WgListenPort: 51833})
		},
		"zoned underlay": func(f *netFixture) {
			f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "fe80::1%eth0", WgPublicKey: netKeyB, WgListenPort: 51833})
		},
		"prefix routed twice": func(f *netFixture) { f.serve(1, 11, 0, 3) },
		"malformed wg key": func(f *netFixture) {
			f.setSelf(apigen.ProjectionPeer{NodeID: 1, UnderlayAddress: "192.0.2.1", WgPublicKey: "not-base64", WgListenPort: 51833})
		},
		"missing wg key": func(f *netFixture) {
			f.setSelf(apigen.ProjectionPeer{NodeID: 1, UnderlayAddress: "192.0.2.1", WgListenPort: 51833})
		},
		"missing wg key on a remote host": func(f *netFixture) {
			f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "192.0.2.2", WgListenPort: 51833})
		},
		"missing wg port": func(f *netFixture) {
			f.setSelf(apigen.ProjectionPeer{NodeID: 1, UnderlayAddress: "192.0.2.1", WgPublicKey: netKeyA})
		},
		"missing wg port on a remote host": func(f *netFixture) {
			f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "192.0.2.2", WgPublicKey: netKeyB})
		},
		"wg port out of range": func(f *netFixture) {
			f.setSelf(apigen.ProjectionPeer{NodeID: 1, UnderlayAddress: "192.0.2.1", WgPublicKey: netKeyA, WgListenPort: 70000})
		},
		"route leaf at a path of the wrong depth": func(f *netFixture) {
			leaf := apigen.ProjectionRoute{HostingNodeID: 2}
			f.tree.Put(Path{BranchRoutes, 1, 12, RoutePlacement, 30, 1}, leaf.Encode())
		},
		"route host outside the node id range": func(f *netFixture) { f.place(1, 12, 30, 0, 1<<40) },
		"dns service with no name": func(f *netFixture) {
			leaf := apigen.ProjectionDnsService{SpaceID: 1, DeploymentID: 11}
			f.tree.Put(Path{BranchDns, 1, 11}, leaf.Encode())
		},
		"dns service with no deployment": func(f *netFixture) {
			leaf := apigen.ProjectionDnsService{Name: "app", SpaceID: 1}
			f.tree.Put(Path{BranchDns, 1, 11}, leaf.Encode())
		},
		"policy rule with an inverted port range": func(f *netFixture) {
			rule := apigen.NetPolicyRule{
				Source:      apigen.NetPolicyPeer{SpaceID: 1},
				Destination: apigen.NetPolicyPeer{SpaceID: 1, DeploymentID: 11},
				Ports:       []apigen.NetPortMatch{{Protocol: apigen.NetProtocol_NET_PROTOCOL_TCP, Range: apigen.PortRange{Start: 9000, End: 8000}}},
			}
			f.tree.Put(Path{BranchRules, RulesBySource, 1, 0, 5}, rule.Encode())
		},
	}
	for name, mutate := range tests {
		t.Run(name, func(t *testing.T) {
			f := newNetFixture()
			if _, err := f.read(); err != nil {
				t.Fatalf("the fixture does not read: %v", err)
			}
			mutate(f)
			if net, err := f.read(); err == nil {
				t.Fatalf("a tree the node cannot program was read: %+v", net)
			}
		})
	}
}

func TestReadNetOfANodeOutsideTheTree(t *testing.T) {
	f := newNetFixture()
	if _, err := ReadNet(f.tree, 7, f.scope, 1); err == nil {
		t.Fatal("a tree with no entry for the local node was read")
	}
	if _, err := ReadNet(f.tree, 0, f.scope, 1); err == nil {
		t.Fatal("node id 0 was read")
	}
}

func TestReadNetNormalizesIngressPublish(t *testing.T) {
	f := newNetFixture()
	self := apigen.ProjectionPeer{NodeID: 1, UnderlayAddress: "192.0.2.1", WgPublicKey: netKeyA, WgListenPort: 51833}
	self.IngressPublish = []apigen.IngressPublish{
		{Address: "203.0.113.10", Port: 443},
		{Address: "", Port: 80},
		{Address: "203.0.113.10", Port: 443},
		{Address: "::ffff:203.0.113.11", Port: 443},
	}
	f.setSelf(self)
	f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "192.0.2.2", WgPublicKey: netKeyB, WgListenPort: 51833, IngressPublish: []apigen.IngressPublish{{Port: 8443}}})
	net, err := f.read()
	if err != nil {
		t.Fatal(err)
	}
	want := []network.IngressPublish{
		{Port: 80},
		{Address: netip.MustParseAddr("203.0.113.10"), Port: 443},
		{Address: netip.MustParseAddr("203.0.113.11"), Port: 443},
	}
	if !slices.Equal(net.Remote.Publish, want) {
		t.Fatalf("publish = %+v, want %+v", net.Remote.Publish, want)
	}
	for name, entry := range map[string]apigen.IngressPublish{
		"bad address": {Address: "not-an-ip", Port: 443},
		"zoned":       {Address: "fe80::1%eth0", Port: 443},
		"zero port":   {Address: "203.0.113.10"},
		"big port":    {Address: "203.0.113.10", Port: 70000},
	} {
		t.Run(name, func(t *testing.T) {
			self.IngressPublish = []apigen.IngressPublish{entry}
			f.setSelf(self)
			if _, err := f.read(); err == nil {
				t.Fatal("malformed ingress publish entry was accepted")
			}
		})
	}
}

func TestReadNetReadsRulesAndServicesOfTheScope(t *testing.T) {
	f := newNetFixture()
	service := func(space, deployment uint64, name string) {
		leaf := apigen.ProjectionDnsService{Name: name, SpaceID: space, DeploymentID: deployment, Ordinals: []apigen.ProjectionDnsOrdinal{{Ordinal: 0}}}
		f.tree.Put(Path{BranchDns, space, deployment}, leaf.Encode())
	}
	service(1, 11, "web")
	service(1, 10, "app")
	service(2, 30, "elsewhere")
	rule := apigen.NetPolicyRule{
		Source:      apigen.NetPolicyPeer{SpaceID: 1},
		Destination: apigen.NetPolicyPeer{SpaceID: 1, DeploymentID: 11},
		Ports:       []apigen.NetPortMatch{{Protocol: apigen.NetProtocol_NET_PROTOCOL_TCP, Range: apigen.PortRange{Start: 8080, End: 8080}}},
	}
	f.tree.Put(Path{BranchRules, RulesBySource, 1, 0, 5}, rule.Encode())
	f.tree.Put(Path{BranchRules, RulesByDest, 1, 11, 5}, rule.Encode())
	elsewhere := apigen.NetPolicyRule{Source: apigen.NetPolicyPeer{SpaceID: 2}, Destination: apigen.NetPolicyPeer{SpaceID: 2}}
	f.tree.Put(Path{BranchRules, RulesBySource, 2, 0, 6}, elsewhere.Encode())
	net, err := f.read()
	if err != nil {
		t.Fatal(err)
	}
	if len(net.Services) != 2 || net.Services[0].Name != "app" || net.Services[1].Name != "web" {
		t.Fatalf("services = %+v, want app and web of space 1 in name order", net.Services)
	}
	want := network.PolicyRule{
		Source:      network.PolicyPeer{SpaceID: 1},
		Destination: network.PolicyPeer{SpaceID: 1, DeploymentID: 11},
		Ports:       []network.PortMatch{{Protocol: 6, Port: 8080}},
	}
	if len(net.Remote.Rules) != 1 || net.Remote.Rules[0].Source != want.Source || net.Remote.Rules[0].Destination != want.Destination || !slices.Equal(net.Remote.Rules[0].Ports, want.Ports) {
		t.Fatalf("rules = %+v, want the one rule of policy 5 once: %+v", net.Remote.Rules, want)
	}
}

func TestFollowerNetReadsTheHeldTree(t *testing.T) {
	sent := func(frame *apigen.ProjectionFrame, err error) *apigen.ProjectionFrame { return wire(t, frame, err) }
	follower := NewFollower(1)
	if _, err := follower.Net(); err == nil {
		t.Fatal("a follower that holds no tree gave a network")
	}
	f := newNetFixture()
	f.scope = NormalizeScope([]Path{{BranchCluster}, {BranchNodeExclusive, 1}, {BranchPeers, PeersBySpace, 1}, {BranchRoutes, 1}})
	f.tree.Put(Path{BranchNodeExclusive, 1, NodeScope}, EncodeScope(f.scope))
	live := apigen.NodeDeployments{}
	f.tree.Put(Path{BranchNodeExclusive, 1, NodeLive}, live.Encode())
	derived, err := follower.Apply(sent(Snapshot(f.tree, f.scope, 4)))
	if err != nil {
		t.Fatal(err)
	}
	if !derived.NetChanged {
		t.Fatal("a snapshot did not report the network as changed")
	}
	net, err := follower.Net()
	if err != nil {
		t.Fatal(err)
	}
	want, err := ReadNet(f.tree, 1, f.scope, 4)
	if err != nil {
		t.Fatal(err)
	}
	if net.BlockSeq != 4 || !reflect.DeepEqual(net, want) {
		t.Fatalf("the follower read %+v, the full tree gives %+v", net, want)
	}

	f.tree.Put(Path{BranchNodeExclusive, 1, NodeLive}, (&apigen.NodeDeployments{Live: []apigen.LiveDeployment{{DeploymentID: 9, VolumeID: 9}}}).Encode())
	derived, err = follower.Apply(sent(Update(f.tree, f.scope, 5, []Change{{Path: Path{BranchNodeExclusive, 1, NodeLive}}})))
	if err != nil {
		t.Fatal(err)
	}
	if derived.NetChanged {
		t.Fatal("a change of the live deployments reported the network as changed")
	}
	f.setPeer(1, apigen.ProjectionPeer{NodeID: 2, UnderlayAddress: "192.0.2.9", WgPublicKey: netKeyB, WgListenPort: 51833})
	derived, err = follower.Apply(sent(Update(f.tree, f.scope, 6, []Change{{Path: Path{BranchPeers, PeersBySpace, 1, 2}}})))
	if err != nil {
		t.Fatal(err)
	}
	view, err := viewOf(follower.Net())
	if err != nil || !derived.NetChanged || view.BlockSeq != 6 || view.Remote.Topology.Peers[0].Endpoint != netip.MustParseAddr("192.0.2.9") {
		t.Fatalf("after a peer change: changed=%v net=%+v err=%v", derived.NetChanged, view, err)
	}
}

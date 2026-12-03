package projection

import (
	"cmp"
	"fmt"
	"maps"
	"math"
	"net/netip"
	"slices"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/wgkey"
)

// Net is what a node's network reads from the projection it holds: the kernel
// intent and the DNS catalogue. BlockSeq is the block of the frame it was read
// at.
type Net struct {
	BlockSeq int64
	Prefix   network.Prefix
	Remote   network.Remote
	Services []apigen.ProjectionDnsService
}

func ClusterPrefix(t *Tree) (network.Prefix, error) {
	leaf, ok := t.Leaf(Path{BranchCluster})
	if !ok {
		return network.Prefix{}, fmt.Errorf("projection tree has no cluster prefix")
	}
	return network.ParsePrefix(leaf)
}

type netPeer struct {
	underlay netip.Addr
	wgKey    string
	wgPort   uint16
}

func readPeer(leaf []byte, id uint64) (netPeer, *apigen.ProjectionPeer, error) {
	wire, err := apigen.DecodeProjectionPeer(leaf)
	if err != nil {
		return netPeer{}, nil, fmt.Errorf("decoding peer %d: %w", id, err)
	}
	if wire.NodeID != id {
		return netPeer{}, nil, fmt.Errorf("the peer leaf of node %d names node %d", id, wire.NodeID)
	}
	key, err := wgkey.ValidatePublic(wire.WgPublicKey)
	if err != nil {
		return netPeer{}, nil, fmt.Errorf("node %d has invalid WireGuard public key: %w", id, err)
	}
	if wire.WgListenPort < 1 || wire.WgListenPort > 65535 {
		return netPeer{}, nil, fmt.Errorf("node %d has invalid WireGuard listen port %d", id, wire.WgListenPort)
	}
	peer := netPeer{wgKey: key, wgPort: uint16(wire.WgListenPort)}
	if underlay := strings.TrimSpace(wire.UnderlayAddress); underlay != "" {
		addr, err := netip.ParseAddr(underlay)
		if err != nil || addr.Zone() != "" {
			return netPeer{}, nil, fmt.Errorf("node %d has invalid underlay address %q", id, underlay)
		}
		peer.underlay = addr.Unmap()
	}
	return peer, wire, nil
}

func peerLeaf(t *Tree, scope []Path, id uint64) ([]byte, bool) {
	for _, p := range scope {
		if p[0] == BranchPeers && len(p) == 3 {
			if leaf, ok := t.Leaf(Path{p[0], p[1], p[2], id}); ok {
				return leaf, true
			}
		}
	}
	return nil, false
}

func nodeIDFromWire(id uint64) (int32, error) {
	if id == 0 || id > math.MaxInt32 {
		return 0, fmt.Errorf("node id %d is outside 1..%d", id, math.MaxInt32)
	}
	return int32(id), nil
}

func readPublish(entries []apigen.IngressPublish) ([]network.IngressPublish, error) {
	out := make([]network.IngressPublish, 0, len(entries))
	for _, entry := range entries {
		if entry.Port < 1 || entry.Port > 65535 {
			return nil, fmt.Errorf("invalid port %d", entry.Port)
		}
		publish := network.IngressPublish{Port: uint16(entry.Port)}
		if address := strings.TrimSpace(entry.Address); address != "" {
			addr, err := netip.ParseAddr(address)
			if err != nil || addr.Zone() != "" {
				return nil, fmt.Errorf("invalid address %q", entry.Address)
			}
			publish.Address = addr.Unmap()
		}
		if !slices.Contains(out, publish) {
			out = append(out, publish)
		}
	}
	slices.SortFunc(out, func(a, b network.IngressPublish) int {
		if c := cmp.Compare(a.Port, b.Port); c != 0 {
			return c
		}
		return strings.Compare(addrText(a.Address), addrText(b.Address))
	})
	return out, nil
}

func addrText(a netip.Addr) string {
	if !a.IsValid() {
		return ""
	}
	return a.String()
}

// ReadNet reads the network of node nodeID from the tree it holds. Routes the
// node hosts itself are left out: the container lifecycle installs those. An
// error means the tree states something the node cannot program, and nothing
// is returned.
func ReadNet(t *Tree, nodeID uint64, scope []Path, blockSeq int64) (*Net, error) {
	local, err := nodeIDFromWire(nodeID)
	if err != nil {
		return nil, err
	}
	prefix, err := ClusterPrefix(t)
	if err != nil {
		return nil, err
	}
	selfLeaf, ok := t.Leaf(Path{BranchNodeExclusive, nodeID, NodeSelf})
	if !ok {
		return nil, fmt.Errorf("projection tree has no entry for node %d", nodeID)
	}
	self, selfWire, err := readPeer(selfLeaf, nodeID)
	if err != nil {
		return nil, err
	}
	publish, err := readPublish(selfWire.IngressPublish)
	if err != nil {
		return nil, fmt.Errorf("node %d ingress publish: %w", nodeID, err)
	}

	var failure error
	fail := func(at Path, what string, err error) {
		if failure == nil {
			failure = fmt.Errorf("%s %v: %w", what, at, err)
		}
	}
	routed := make(map[netip.Prefix]struct{})
	hosts := make(map[int32]struct{})
	routes := []network.RemoteRoute{}
	services := []apigen.ProjectionDnsService{}
	ruleByPolicy := make(map[uint64]apigen.NetPolicyRule)
	for _, p := range scope {
		switch p[0] {
		case BranchRoutes:
			t.Walk(p, func(at Path, leaf []byte) {
				route, err := apigen.DecodeProjectionRoute(leaf)
				placed := err == nil && len(at) == 5 && at[3] == RoutePlacement
				served := err == nil && len(at) == 6 && at[3] == RouteServing
				if !placed && !served {
					fail(at, "decoding route", cmp.Or(err, fmt.Errorf("path has %d elements", len(at))))
					return
				}
				space, deployment := int32(at[1]), int32(at[2])
				var logical netip.Prefix
				if placed {
					logical, err = prefix.PlacementCIDR(space, deployment, int32(route.Ordinal), int32(at[4]))
				} else {
					logical, err = prefix.InstanceCIDR(space, deployment, int32(at[4]))
				}
				if err != nil {
					fail(at, "deriving route prefix", err)
					return
				}
				host, err := nodeIDFromWire(route.HostingNodeID)
				if err != nil {
					fail(at, "route host", err)
					return
				}
				if _, twice := routed[logical]; twice {
					fail(at, "route", fmt.Errorf("prefix %s is routed twice", logical))
					return
				}
				routed[logical] = struct{}{}
				if host == local {
					return
				}
				hosts[host] = struct{}{}
				routes = append(routes, network.RemoteRoute{Prefix: logical, NodeID: host})
			})
		case BranchDns:
			t.Walk(p, func(at Path, leaf []byte) {
				service, err := apigen.DecodeProjectionDnsService(leaf)
				if err == nil && (service.Name == "" || service.DeploymentID == 0) {
					err = fmt.Errorf("service has no name or no deployment")
				}
				if err != nil {
					fail(at, "decoding dns service", err)
					return
				}
				services = append(services, *service)
			})
		case BranchRules:
			t.Walk(p, func(at Path, leaf []byte) {
				rule, err := apigen.DecodeNetPolicyRule(leaf)
				if err != nil {
					fail(at, "decoding policy rule", err)
					return
				}
				ruleByPolicy[at[len(at)-1]] = *rule
			})
		}
	}
	if failure != nil {
		return nil, failure
	}

	topology := network.Topology{Prefix: prefix, LocalNodeID: local, LocalWGPort: self.wgPort, Routes: routes}
	slices.SortFunc(topology.Routes, func(a, b network.RemoteRoute) int {
		if c := strings.Compare(a.Prefix.String(), b.Prefix.String()); c != 0 {
			return c
		}
		return cmp.Compare(a.NodeID, b.NodeID)
	})
	if len(hosts) > 0 && !self.underlay.IsValid() {
		return nil, fmt.Errorf("local node %d has no underlay address", nodeID)
	}
	for _, host := range slices.Sorted(maps.Keys(hosts)) {
		leaf, ok := peerLeaf(t, scope, uint64(host))
		if !ok {
			return nil, fmt.Errorf("remote node %d is in no peer group the node takes", host)
		}
		remote, _, err := readPeer(leaf, uint64(host))
		if err != nil {
			return nil, err
		}
		if !remote.underlay.IsValid() {
			return nil, fmt.Errorf("remote node %d has no underlay address", host)
		}
		if self.underlay.BitLen() != remote.underlay.BitLen() {
			return nil, fmt.Errorf("remote node %d underlay family differs from local node", host)
		}
		topology.Peers = append(topology.Peers, network.Peer{NodeID: host, Endpoint: remote.underlay, WGKey: remote.wgKey, WGPort: remote.wgPort})
	}

	wireRules := make([]apigen.NetPolicyRule, 0, len(ruleByPolicy))
	for _, id := range slices.Sorted(maps.Keys(ruleByPolicy)) {
		wireRules = append(wireRules, ruleByPolicy[id])
	}
	slices.SortStableFunc(wireRules, compareRules)
	rules := make([]network.PolicyRule, 0, len(wireRules))
	for i := range wireRules {
		rule, err := network.PolicyRuleFromWire(&wireRules[i])
		if err != nil {
			return nil, fmt.Errorf("policy rule: %w", err)
		}
		rules = append(rules, rule)
	}
	slices.SortFunc(services, func(a, b apigen.ProjectionDnsService) int {
		if c := cmp.Compare(a.SpaceID, b.SpaceID); c != 0 {
			return c
		}
		if c := strings.Compare(a.Name, b.Name); c != 0 {
			return c
		}
		return cmp.Compare(a.DeploymentID, b.DeploymentID)
	})
	return &Net{
		BlockSeq: blockSeq,
		Prefix:   prefix,
		Remote:   network.Remote{Topology: topology, Rules: rules, Publish: publish},
		Services: services,
	}, nil
}

func compareRules(a, b apigen.NetPolicyRule) int {
	if c := comparePeers(a.Source, b.Source); c != 0 {
		return c
	}
	if c := comparePeers(a.Destination, b.Destination); c != 0 {
		return c
	}
	if c := cmp.Compare(len(a.Ports), len(b.Ports)); c != 0 {
		return c
	}
	for i := range a.Ports {
		if c := cmp.Compare(a.Ports[i].Protocol, b.Ports[i].Protocol); c != 0 {
			return c
		}
		if c := cmp.Compare(a.Ports[i].Range.Start, b.Ports[i].Range.Start); c != 0 {
			return c
		}
		if c := cmp.Compare(a.Ports[i].Range.End, b.Ports[i].Range.End); c != 0 {
			return c
		}
	}
	return 0
}

func comparePeers(a, b apigen.NetPolicyPeer) int {
	if c := cmp.Compare(a.SpaceID, b.SpaceID); c != 0 {
		return c
	}
	return cmp.Compare(a.DeploymentID, b.DeploymentID)
}

// Net reads the network of the tree the follower holds.
func (f *Follower) Net() (*Net, error) {
	if f.held == nil {
		return nil, fmt.Errorf("the follower holds no tree")
	}
	return ReadNet(f.held.Tree, f.nodeID, f.held.Scope, f.held.BlockSeq)
}

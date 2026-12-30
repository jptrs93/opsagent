package projection

import (
	"cmp"
	"fmt"
	"maps"
	"math"
	"net/netip"
	"slices"
	"strings"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

func ClusterPrefix(t *Tree) (network.Prefix, error) {
	leaf, ok := t.Leaf(Path{BranchCluster})
	if !ok {
		return network.Prefix{}, fmt.Errorf("projection tree has no cluster prefix")
	}
	return network.ParsePrefix(leaf)
}

type netPeer struct {
	underlay netip.Addr
	wgKey    wgtypes.Key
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
	if wire.WgListenPort < 1 || wire.WgListenPort > 65535 {
		return netPeer{}, nil, fmt.Errorf("node %d has invalid WireGuard listen port %d", id, wire.WgListenPort)
	}
	peer := netPeer{wgKey: wgtypes.Key(wire.WgPublicKey), wgPort: uint16(wire.WgListenPort)}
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
//
// The underlay address of a remote node is what that node reports. A remote
// node whose address is of another family than the address of this node is
// left out with its routes and returned in unreachable, so that one node
// cannot stop the network of its peers.
func ReadNet(t *Tree, nodeID uint64, scope []Path, blockSeq int64) (_ *apigen.NodeNet, unreachable []int32, _ error) {
	local, err := nodeIDFromWire(nodeID)
	if err != nil {
		return nil, nil, err
	}
	prefix, err := ClusterPrefix(t)
	if err != nil {
		return nil, nil, err
	}
	selfLeaf, ok := t.Leaf(Path{BranchNodeExclusive, nodeID, NodeSelf})
	if !ok {
		return nil, nil, fmt.Errorf("projection tree has no entry for node %d", nodeID)
	}
	self, selfWire, err := readPeer(selfLeaf, nodeID)
	if err != nil {
		return nil, nil, err
	}
	publish, err := readPublish(selfWire.IngressPublish)
	if err != nil {
		return nil, nil, fmt.Errorf("node %d ingress publish: %w", nodeID, err)
	}

	var failure error
	fail := func(at Path, what string, err error) {
		if failure == nil {
			failure = fmt.Errorf("%s %v: %w", what, at, err)
		}
	}
	routed := make(map[netip.Prefix]struct{})
	placements := make(map[network.PolicyPeer]int32)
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
				if at[1] > uint64(network.MaxSpaceID) || at[2] > uint64(network.MaxDeploymentID) ||
					route.Ordinal > uint32(network.MaxOrdinal) || at[4] > 1<<31-1 {
					fail(at, "route address", fmt.Errorf("identity outside address range"))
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
				if placed {
					placements[network.PolicyPeer{
						SpaceID: space, DeploymentID: deployment, InstanceID: int32(at[4]), Ordinal: int32(route.Ordinal),
					}] = host
				}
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
		return nil, nil, failure
	}

	topology := network.Topology{Prefix: prefix, LocalNodeID: local, LocalWGPort: self.wgPort, Routes: routes}
	slices.SortFunc(topology.Routes, func(a, b network.RemoteRoute) int {
		if c := strings.Compare(a.Prefix.String(), b.Prefix.String()); c != 0 {
			return c
		}
		return cmp.Compare(a.NodeID, b.NodeID)
	})
	if len(hosts) > 0 && !self.underlay.IsValid() {
		return nil, nil, fmt.Errorf("local node %d has no underlay address", nodeID)
	}
	for _, host := range slices.Sorted(maps.Keys(hosts)) {
		leaf, ok := peerLeaf(t, scope, uint64(host))
		if !ok {
			return nil, nil, fmt.Errorf("remote node %d is in no peer group the node takes", host)
		}
		remote, _, err := readPeer(leaf, uint64(host))
		if err != nil {
			return nil, nil, err
		}
		if !remote.underlay.IsValid() {
			return nil, nil, fmt.Errorf("remote node %d has no underlay address", host)
		}
		if self.underlay.BitLen() != remote.underlay.BitLen() {
			unreachable = append(unreachable, host)
			continue
		}
		topology.Peers = append(topology.Peers, network.Peer{NodeID: host, Endpoint: remote.underlay, WGKey: remote.wgKey, WGPort: remote.wgPort})
	}
	topology.Routes = slices.DeleteFunc(topology.Routes, func(r network.RemoteRoute) bool {
		return slices.Contains(unreachable, r.NodeID)
	})

	wireRules := make([]apigen.NetPolicyRule, 0, len(ruleByPolicy))
	for _, id := range slices.Sorted(maps.Keys(ruleByPolicy)) {
		rule := ruleByPolicy[id]
		permission, err := network.PolicyRuleFromWire(&rule)
		if err != nil {
			return nil, nil, fmt.Errorf("policy rule: %w", err)
		}
		host, ok := placements[permission.Source]
		if !ok {
			return nil, nil, fmt.Errorf("missing source placement for policy rule %d", id)
		}
		if !slices.Contains(unreachable, host) {
			wireRules = append(wireRules, rule)
		}
	}
	slices.SortStableFunc(wireRules, compareRules)
	slices.SortFunc(services, func(a, b apigen.ProjectionDnsService) int {
		if c := cmp.Compare(a.SpaceID, b.SpaceID); c != 0 {
			return c
		}
		if c := strings.Compare(a.Name, b.Name); c != 0 {
			return c
		}
		return cmp.Compare(a.DeploymentID, b.DeploymentID)
	})
	net := &apigen.NodeNet{
		BlockSeq:    blockSeq,
		Prefix:      prefix.Bytes(),
		LocalWgPort: uint32(topology.LocalWGPort),
		Peers:       make([]apigen.NodeNetPeer, 0, len(topology.Peers)),
		Routes:      make([]apigen.NodeNetRoute, 0, len(topology.Routes)),
		Rules:       wireRules,
		Publish:     make([]apigen.NodeNetPublish, 0, len(publish)),
		Services:    services,
	}
	for _, p := range topology.Peers {
		net.Peers = append(net.Peers, apigen.NodeNetPeer{NodeID: uint64(p.NodeID), UnderlayAddress: apigen.AddrOf(p.Endpoint), WgPublicKey: apigen.WgPublicKey(p.WGKey), WgListenPort: uint32(p.WGPort)})
	}
	for _, r := range topology.Routes {
		net.Routes = append(net.Routes, apigen.NodeNetRoute{Prefix: apigen.PrefixOf(r.Prefix), NodeID: uint64(r.NodeID)})
	}
	for _, p := range publish {
		entry := apigen.NodeNetPublish{Port: uint32(p.Port)}
		if p.Address.IsValid() {
			entry.Address = apigen.Some(apigen.AddrOf(p.Address))
		}
		net.Publish = append(net.Publish, entry)
	}
	return net, unreachable, nil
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
	if c := cmp.Compare(a.DeploymentID, b.DeploymentID); c != 0 {
		return c
	}
	if c := cmp.Compare(a.Ordinal, b.Ordinal); c != 0 {
		return c
	}
	return cmp.Compare(a.InstanceID, b.InstanceID)
}

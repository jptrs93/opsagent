package nodepublisher

import (
	"bytes"
	"cmp"
	"encoding/binary"
	"fmt"
	"maps"
	"math"
	"net/netip"
	"slices"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/lib/wgkey"
)

type oracleRoute struct {
	LogicalPrefix string
	HostingNodeID uint64
}

type oracleMap struct {
	TargetNodeID   uint64
	UlaPrefix      []byte
	Nodes          []apigen.ProjectionPeer
	Routes         []oracleRoute
	NodeChangedSeq int64
	PolicyRules    []apigen.NetPolicyRule
	DnsServices    []apigen.ProjectionDnsService
}

func (m *oracleMap) encode() []byte {
	var buf bytes.Buffer
	put := func(b []byte) {
		buf.Write(binary.AppendUvarint(nil, uint64(len(b))))
		buf.Write(b)
	}
	buf.Write(binary.AppendUvarint(nil, m.TargetNodeID))
	buf.Write(binary.AppendVarint(nil, m.NodeChangedSeq))
	put(m.UlaPrefix)
	buf.Write(binary.AppendUvarint(nil, uint64(len(m.Nodes))))
	for i := range m.Nodes {
		put(m.Nodes[i].Encode())
	}
	buf.Write(binary.AppendUvarint(nil, uint64(len(m.Routes))))
	for _, route := range m.Routes {
		put([]byte(route.LogicalPrefix))
		buf.Write(binary.AppendUvarint(nil, route.HostingNodeID))
	}
	buf.Write(binary.AppendUvarint(nil, uint64(len(m.PolicyRules))))
	for i := range m.PolicyRules {
		put(m.PolicyRules[i].Encode())
	}
	buf.Write(binary.AppendUvarint(nil, uint64(len(m.DnsServices))))
	for i := range m.DnsServices {
		put(m.DnsServices[i].Encode())
	}
	return buf.Bytes()
}

type derivedMap struct {
	*projection.Derived
	Map *oracleMap
}

func derivedWithMap(follower *projection.Follower, nodeID uint64, derived *projection.Derived) (*derivedMap, error) {
	out := &derivedMap{Derived: derived}
	if !derived.NetChanged {
		return out, nil
	}
	held := follower.Held()
	m, err := mapOfTree(held.Tree, nodeID, held.Scope, derived.BlockSeq)
	out.Map = m
	return out, err
}

func oraclePeerOf(t *projection.Tree, nodeID uint64, scope []projection.Path, id uint64) (apigen.ProjectionPeer, error) {
	var leaf []byte
	found := false
	if id == nodeID {
		leaf, found = t.Leaf(projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeSelf})
	}
	for _, p := range scope {
		if found {
			break
		}
		if p[0] == projection.BranchPeers && len(p) == 3 {
			leaf, found = t.Leaf(projection.Path{p[0], p[1], p[2], id})
		}
	}
	if !found {
		return apigen.ProjectionPeer{}, nil
	}
	node, err := apigen.DecodeProjectionPeer(leaf)
	if err != nil {
		return apigen.ProjectionPeer{}, fmt.Errorf("decoding peer %d: %w", id, err)
	}
	return *node, nil
}

func mapOfTree(t *projection.Tree, nodeID uint64, scope []projection.Path, blockSeq int64) (*oracleMap, error) {
	prefix, err := projection.ClusterPrefix(t)
	if err != nil {
		return nil, err
	}
	peers := map[uint64]struct{}{nodeID: {}}
	routes := []oracleRoute{}
	services := []apigen.ProjectionDnsService{}
	ruleByPolicy := make(map[uint64]apigen.NetPolicyRule)
	var failure error
	fail := func(at projection.Path, what string, err error) {
		if failure == nil {
			failure = fmt.Errorf("%s %v: %w", what, at, err)
		}
	}
	for _, p := range scope {
		switch p[0] {
		case projection.BranchRoutes:
			t.Walk(p, func(at projection.Path, leaf []byte) {
				route, err := apigen.DecodeProjectionRoute(leaf)
				placed := err == nil && len(at) == 5 && at[3] == projection.RoutePlacement
				served := err == nil && len(at) == 6 && at[3] == projection.RouteServing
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
				peers[route.HostingNodeID] = struct{}{}
				routes = append(routes, oracleRoute{LogicalPrefix: logical.String(), HostingNodeID: route.HostingNodeID})
			})
		case projection.BranchDns:
			t.Walk(p, func(at projection.Path, leaf []byte) {
				service, err := apigen.DecodeProjectionDnsService(leaf)
				if err != nil {
					fail(at, "decoding dns service", err)
					return
				}
				services = append(services, *service)
			})
		case projection.BranchRules:
			t.Walk(p, func(at projection.Path, leaf []byte) {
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

	nodes := make([]apigen.ProjectionPeer, 0, len(peers))
	for id := range peers {
		node, err := oraclePeerOf(t, nodeID, scope, id)
		if err != nil {
			return nil, err
		}
		nodes = append(nodes, node)
	}
	slices.SortFunc(nodes, func(a, b apigen.ProjectionPeer) int { return cmp.Compare(a.NodeID, b.NodeID) })
	slices.SortFunc(routes, func(a, b oracleRoute) int {
		if c := strings.Compare(a.LogicalPrefix, b.LogicalPrefix); c != 0 {
			return c
		}
		return cmp.Compare(a.HostingNodeID, b.HostingNodeID)
	})
	slices.SortFunc(services, func(a, b apigen.ProjectionDnsService) int {
		if c := cmp.Compare(a.SpaceID, b.SpaceID); c != 0 {
			return c
		}
		if c := strings.Compare(a.Name, b.Name); c != 0 {
			return c
		}
		return cmp.Compare(a.DeploymentID, b.DeploymentID)
	})
	rules := make([]apigen.NetPolicyRule, 0, len(ruleByPolicy))
	for _, id := range slices.Sorted(maps.Keys(ruleByPolicy)) {
		rules = append(rules, ruleByPolicy[id])
	}
	slices.SortStableFunc(rules, comparePolicyRules)

	return &oracleMap{
		TargetNodeID:   nodeID,
		UlaPrefix:      prefix.Bytes(),
		Nodes:          nodes,
		Routes:         routes,
		NodeChangedSeq: blockSeq,
		PolicyRules:    rules,
		DnsServices:    services,
	}, nil
}

func oracleNormalizePublish(entries []apigen.IngressPublish) ([]apigen.IngressPublish, error) {
	out := make([]apigen.IngressPublish, 0, len(entries))
	seen := make(map[string]struct{}, len(entries))
	for _, entry := range entries {
		if entry.Port < 1 || entry.Port > 65535 {
			return nil, fmt.Errorf("invalid port %d", entry.Port)
		}
		address := strings.TrimSpace(entry.Address)
		if address != "" {
			addr, err := netip.ParseAddr(address)
			if err != nil || addr.Zone() != "" {
				return nil, fmt.Errorf("invalid address %q", entry.Address)
			}
			address = addr.Unmap().String()
		}
		key := fmt.Sprintf("%s|%d", address, entry.Port)
		if _, dup := seen[key]; dup {
			continue
		}
		seen[key] = struct{}{}
		out = append(out, apigen.IngressPublish{Address: address, Port: entry.Port})
	}
	slices.SortFunc(out, func(a, b apigen.IngressPublish) int {
		if c := cmp.Compare(a.Port, b.Port); c != 0 {
			return c
		}
		return strings.Compare(a.Address, b.Address)
	})
	return out, nil
}

func oracleValidate(candidate *oracleMap, nodeID uint64) (*oracleMap, network.Prefix, error) {
	if candidate.NodeChangedSeq < 0 {
		return nil, network.Prefix{}, fmt.Errorf("cluster network map node_changed_seq is negative")
	}
	if candidate.TargetNodeID != nodeID {
		return nil, network.Prefix{}, fmt.Errorf("cluster network map target %d does not match local node %d", candidate.TargetNodeID, nodeID)
	}
	prefix, err := network.ParsePrefix(candidate.UlaPrefix)
	if err != nil {
		return nil, network.Prefix{}, err
	}
	normalized := &oracleMap{
		NodeChangedSeq: candidate.NodeChangedSeq,
		TargetNodeID:   candidate.TargetNodeID,
		UlaPrefix:      slices.Clone(candidate.UlaPrefix),
	}
	knownNodes := make(map[uint64]struct{}, len(candidate.Nodes))
	targetPresent := false
	underlayBits := 0
	for i := range candidate.Nodes {
		node := &candidate.Nodes[i]
		if node.NodeID == 0 {
			return nil, network.Prefix{}, fmt.Errorf("cluster network map contains invalid node")
		}
		if _, exists := knownNodes[node.NodeID]; exists {
			return nil, network.Prefix{}, fmt.Errorf("cluster network map contains duplicate node %d", node.NodeID)
		}
		knownNodes[node.NodeID] = struct{}{}
		targetPresent = targetPresent || node.NodeID == nodeID
		underlay := strings.TrimSpace(node.UnderlayAddress)
		if underlay != "" {
			addr, err := netip.ParseAddr(underlay)
			if err != nil || addr.Zone() != "" {
				return nil, network.Prefix{}, fmt.Errorf("node %d has invalid underlay address %q", node.NodeID, underlay)
			}
			addr = addr.Unmap()
			if underlayBits != 0 && addr.BitLen() != underlayBits {
				return nil, network.Prefix{}, fmt.Errorf("node %d underlay address family differs from cluster", node.NodeID)
			}
			underlayBits = addr.BitLen()
			underlay = addr.String()
		}
		wgPublicKey, err := wgkey.ValidatePublic(node.WgPublicKey)
		if err != nil {
			return nil, network.Prefix{}, fmt.Errorf("node %d has invalid WireGuard public key: %w", node.NodeID, err)
		}
		if node.WgListenPort < 1 || node.WgListenPort > 65535 {
			return nil, network.Prefix{}, fmt.Errorf("node %d has invalid WireGuard listen port %d", node.NodeID, node.WgListenPort)
		}
		publish, err := oracleNormalizePublish(node.IngressPublish)
		if err != nil {
			return nil, network.Prefix{}, fmt.Errorf("node %d ingress publish: %w", node.NodeID, err)
		}
		normalized.Nodes = append(normalized.Nodes, apigen.ProjectionPeer{NodeID: node.NodeID, UnderlayAddress: underlay, WgPublicKey: wgPublicKey, WgListenPort: node.WgListenPort, IngressPublish: publish})
	}
	if !targetPresent {
		return nil, network.Prefix{}, fmt.Errorf("cluster network map does not contain target node %d", nodeID)
	}
	slices.SortFunc(normalized.Nodes, func(a, b apigen.ProjectionPeer) int { return cmp.Compare(a.NodeID, b.NodeID) })

	logicalPrefixes := make(map[netip.Prefix]struct{}, len(candidate.Routes))
	for i := range candidate.Routes {
		route := &candidate.Routes[i]
		if _, ok := knownNodes[route.HostingNodeID]; !ok {
			return nil, network.Prefix{}, fmt.Errorf("route %q references unknown node %d", route.LogicalPrefix, route.HostingNodeID)
		}
		destination, err := netip.ParsePrefix(strings.TrimSpace(route.LogicalPrefix))
		if err != nil || destination.Addr().Zone() != "" {
			return nil, network.Prefix{}, fmt.Errorf("invalid logical route prefix %q", route.LogicalPrefix)
		}
		if err := prefix.ValidateRoutedPrefix(destination); err != nil {
			return nil, network.Prefix{}, err
		}
		if _, exists := logicalPrefixes[destination]; exists {
			return nil, network.Prefix{}, fmt.Errorf("cluster network map contains duplicate route %s", destination)
		}
		logicalPrefixes[destination] = struct{}{}
		normalized.Routes = append(normalized.Routes, oracleRoute{LogicalPrefix: destination.String(), HostingNodeID: route.HostingNodeID})
	}
	slices.SortFunc(normalized.Routes, func(a, b oracleRoute) int {
		if c := strings.Compare(a.LogicalPrefix, b.LogicalPrefix); c != 0 {
			return c
		}
		return cmp.Compare(a.HostingNodeID, b.HostingNodeID)
	})

	for i := range candidate.PolicyRules {
		rule := &candidate.PolicyRules[i]
		if _, err := network.PolicyRuleFromWire(rule); err != nil {
			return nil, network.Prefix{}, fmt.Errorf("cluster network map policy rule: %w", err)
		}
		normalized.PolicyRules = append(normalized.PolicyRules, apigen.NetPolicyRule{
			Source:      apigen.NetPolicyPeer{SpaceID: rule.Source.SpaceID, DeploymentID: rule.Source.DeploymentID},
			Destination: apigen.NetPolicyPeer{SpaceID: rule.Destination.SpaceID, DeploymentID: rule.Destination.DeploymentID},
			Ports:       slices.Clone(rule.Ports),
		})
	}

	for i := range candidate.DnsServices {
		service := &candidate.DnsServices[i]
		if service.Name == "" || service.DeploymentID == 0 {
			return nil, network.Prefix{}, fmt.Errorf("cluster network map contains invalid dns service")
		}
		ordinals := make([]apigen.ProjectionDnsOrdinal, 0, len(service.Ordinals))
		for _, ordinal := range service.Ordinals {
			ordinals = append(ordinals, apigen.ProjectionDnsOrdinal{Ordinal: ordinal.Ordinal})
		}
		normalized.DnsServices = append(normalized.DnsServices, apigen.ProjectionDnsService{
			Name:         service.Name,
			SpaceID:      service.SpaceID,
			DeploymentID: service.DeploymentID,
			Ordinals:     ordinals,
		})
	}
	return normalized, prefix, nil
}

func oracleNodeID(id uint64) (int32, error) {
	if id == 0 || id > math.MaxInt32 {
		return 0, fmt.Errorf("node id %d is outside 1..%d", id, math.MaxInt32)
	}
	return int32(id), nil
}

func oracleTopology(clusterMap *oracleMap, nodeID int32, prefix network.Prefix) (network.Topology, error) {
	if clusterMap == nil || nodeID <= 0 || prefix.IsZero() {
		return network.Topology{}, fmt.Errorf("network map topology is missing map, prefix, or local node")
	}
	type nodeTransport struct {
		underlay netip.Addr
		wgKey    string
		wgPort   uint16
	}
	underlays := make(map[int32]nodeTransport, len(clusterMap.Nodes))
	localWGPort := uint16(0)
	for i := range clusterMap.Nodes {
		node := &clusterMap.Nodes[i]
		wireNodeID, err := oracleNodeID(node.NodeID)
		if err != nil {
			return network.Topology{}, fmt.Errorf("network map topology has invalid node")
		}
		if node.WgPublicKey == "" {
			return network.Topology{}, fmt.Errorf("network map topology has no WireGuard key for node %d", node.NodeID)
		}
		if node.WgListenPort < 1 || node.WgListenPort > 65535 {
			return network.Topology{}, fmt.Errorf("network map topology has invalid WireGuard listen port for node %d", node.NodeID)
		}
		if wireNodeID == nodeID {
			localWGPort = uint16(node.WgListenPort)
		}
		if node.UnderlayAddress == "" {
			continue
		}
		addr, err := netip.ParseAddr(node.UnderlayAddress)
		if err != nil || addr.Zone() != "" {
			return network.Topology{}, fmt.Errorf("network map topology has invalid underlay for node %d", node.NodeID)
		}
		underlays[wireNodeID] = nodeTransport{underlay: addr.Unmap(), wgKey: node.WgPublicKey, wgPort: uint16(node.WgListenPort)}
	}
	if localWGPort == 0 {
		return network.Topology{}, fmt.Errorf("network map topology is missing local node %d", nodeID)
	}

	topology := network.Topology{Prefix: prefix, LocalNodeID: nodeID, LocalWGPort: localWGPort}
	remoteHosts := make(map[int32]struct{})
	for _, route := range clusterMap.Routes {
		hostingNodeID, err := oracleNodeID(route.HostingNodeID)
		if err != nil {
			return network.Topology{}, fmt.Errorf("network map route %q: %w", route.LogicalPrefix, err)
		}
		if hostingNodeID == nodeID {
			continue
		}
		destination, err := netip.ParsePrefix(route.LogicalPrefix)
		if err != nil {
			return network.Topology{}, fmt.Errorf("parsing logical route prefix %q: %w", route.LogicalPrefix, err)
		}
		topology.Routes = append(topology.Routes, network.RemoteRoute{Prefix: destination, NodeID: hostingNodeID})
		remoteHosts[hostingNodeID] = struct{}{}
	}
	if len(remoteHosts) == 0 {
		return topology, nil
	}
	local, ok := underlays[nodeID]
	if !ok {
		return network.Topology{}, fmt.Errorf("local node %d has no underlay address", nodeID)
	}
	for remoteNodeID := range remoteHosts {
		remote, ok := underlays[remoteNodeID]
		if !ok {
			return network.Topology{}, fmt.Errorf("remote node %d has no underlay address", remoteNodeID)
		}
		if local.underlay.BitLen() != remote.underlay.BitLen() {
			return network.Topology{}, fmt.Errorf("remote node %d underlay family differs from local node", remoteNodeID)
		}
		topology.Peers = append(topology.Peers, network.Peer{
			NodeID:   remoteNodeID,
			Endpoint: remote.underlay,
			WGKey:    remote.wgKey,
			WGPort:   remote.wgPort,
		})
	}
	return topology, nil
}

func oraclePublish(clusterMap *oracleMap, nodeID int32) ([]network.IngressPublish, error) {
	var out []network.IngressPublish
	for i := range clusterMap.Nodes {
		node := &clusterMap.Nodes[i]
		if nodeID <= 0 || node.NodeID != uint64(nodeID) {
			continue
		}
		for _, entry := range node.IngressPublish {
			if entry.Port < 1 || entry.Port > 65535 {
				return nil, fmt.Errorf("network map ingress publish has invalid port %d", entry.Port)
			}
			publish := network.IngressPublish{Port: uint16(entry.Port)}
			if entry.Address != "" {
				addr, err := netip.ParseAddr(entry.Address)
				if err != nil || addr.Zone() != "" {
					return nil, fmt.Errorf("network map ingress publish has invalid address %q", entry.Address)
				}
				publish.Address = addr.Unmap()
			}
			out = append(out, publish)
		}
	}
	return out, nil
}

// oracleNet is a network as the old pipeline read it from a network map.
type oracleNet struct {
	BlockSeq int64
	Prefix   network.Prefix
	Remote   network.Remote
	Services []apigen.ProjectionDnsService
}

func netOfMap(m *oracleMap, nodeID uint64) (*oracleNet, error) {
	normalized, prefix, err := oracleValidate(m, nodeID)
	if err != nil {
		return nil, err
	}
	topology, err := oracleTopology(normalized, int32(nodeID), prefix)
	if err != nil {
		return nil, err
	}
	publish, err := oraclePublish(normalized, int32(nodeID))
	if err != nil {
		return nil, err
	}
	rules := make([]network.PolicyRule, 0, len(normalized.PolicyRules))
	for i := range normalized.PolicyRules {
		rule, err := network.PolicyRuleFromWire(&normalized.PolicyRules[i])
		if err != nil {
			continue
		}
		rules = append(rules, rule)
	}
	return &oracleNet{
		BlockSeq: m.NodeChangedSeq,
		Prefix:   prefix,
		Remote:   network.Remote{Topology: topology, Rules: rules, Publish: publish},
		Services: normalized.DnsServices,
	}, nil
}

func comparableNet(n *oracleNet) string {
	topology := n.Remote.Topology
	peers := slices.Clone(topology.Peers)
	slices.SortFunc(peers, func(a, b network.Peer) int { return cmp.Compare(a.NodeID, b.NodeID) })
	routes := slices.Clone(topology.Routes)
	slices.SortFunc(routes, func(a, b network.RemoteRoute) int {
		if c := strings.Compare(a.Prefix.String(), b.Prefix.String()); c != 0 {
			return c
		}
		return cmp.Compare(a.NodeID, b.NodeID)
	})
	var buf bytes.Buffer
	fmt.Fprintf(&buf, "prefix=%s local=%d wgport=%d\npeers=%v\nroutes=%v\nrules=%v\npublish=%v\n", n.Prefix, topology.LocalNodeID, topology.LocalWGPort, peers, routes, n.Remote.Rules, n.Remote.Publish)
	if topology.Prefix != n.Prefix {
		fmt.Fprintf(&buf, "topology prefix=%s\n", topology.Prefix)
	}
	for i := range n.Services {
		fmt.Fprintf(&buf, "service=%x\n", n.Services[i].Encode())
	}
	return buf.String()
}

func netsAgree(tree *projection.Tree, scope []projection.Path, nodeID uint64, want *oracleMap) string {
	read, gotErr := projection.ReadNet(tree, nodeID, scope, 0)
	var got *oracleNet
	if gotErr == nil {
		remote, err := network.RemoteOf(read, int32(nodeID))
		if err != nil {
			return fmt.Sprintf("the network ReadNet gives does not convert: %v", err)
		}
		got = &oracleNet{BlockSeq: read.BlockSeq, Prefix: remote.Topology.Prefix, Remote: remote, Services: read.Services}
	}
	old, oldErr := netOfMap(want, nodeID)
	if (gotErr == nil) != (oldErr == nil) {
		return fmt.Sprintf("ReadNet err=%v, the old pipeline err=%v", gotErr, oldErr)
	}
	if gotErr != nil {
		return ""
	}
	if a, b := comparableNet(got), comparableNet(old); a != b {
		return fmt.Sprintf("ReadNet gives\n%s\nthe old pipeline gives\n%s", a, b)
	}
	return ""
}

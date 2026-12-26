package network

import (
	"fmt"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"golang.org/x/sys/unix"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

// Remote is the kernel intent a node reads from its projection: the remote
// dataplane, the policy rules and the node's ingress publish set.
type Remote struct {
	Topology Topology
	Rules    []PolicyRule
	Publish  []IngressPublish
}

// Apply hands the intent to the given sinks: remote topology first, then
// policy rules, so a rule referencing a newly routed peer is never enforced
// against routes that do not exist yet, then the node's ingress publish set.
// Only remote paths are applied. Local workload routes are installed by the
// container lifecycle and take precedence if the projection lags.
func (r Remote) Apply(reconcile func(Topology) error, setPolicyRules func([]PolicyRule) error, setNetproxyPublish func([]IngressPublish) error) error {
	if err := reconcile(r.Topology); err != nil {
		return err
	}
	if err := setPolicyRules(r.Rules); err != nil {
		return err
	}
	return setNetproxyPublish(r.Publish)
}

func (m *Manager) ApplyRemote(r Remote) error {
	// The first rebuild after a start renders the chains of the attachments
	// it adopts from the kernel, and it runs before SetPolicyRules.
	m.mu.Lock()
	if !m.nftAdopted {
		m.policyRules = r.Rules
	}
	m.mu.Unlock()
	return r.Apply(m.ReconcileTopology, m.SetPolicyRules, m.SetNetproxyPublish)
}

// RemoteOf is the kernel intent of the network the core of node local
// derived. The core checked every value, so an error is a network the core
// should not have handed over.
func RemoteOf(n *apigen.NodeNet, local int32) (Remote, error) {
	prefix, err := ParsePrefix(n.Prefix)
	if err != nil {
		return Remote{}, err
	}
	r := Remote{
		Topology: Topology{Prefix: prefix, LocalNodeID: local, LocalWGPort: uint16(n.LocalWgPort), Routes: make([]RemoteRoute, 0, len(n.Routes))},
		Rules:    make([]PolicyRule, 0, len(n.Rules)),
		Publish:  make([]IngressPublish, 0, len(n.Publish)),
	}
	for _, p := range n.Peers {
		r.Topology.Peers = append(r.Topology.Peers, Peer{NodeID: int32(p.NodeID), Endpoint: p.UnderlayAddress.Addr(), WGKey: wgtypes.Key(p.WgPublicKey), WGPort: uint16(p.WgListenPort)})
	}
	for _, route := range n.Routes {
		r.Topology.Routes = append(r.Topology.Routes, RemoteRoute{Prefix: route.Prefix.Prefix(), NodeID: int32(route.NodeID)})
	}
	for i := range n.Rules {
		rule, err := PolicyRuleFromWire(&n.Rules[i])
		if err != nil {
			return Remote{}, fmt.Errorf("policy rule: %w", err)
		}
		r.Rules = append(r.Rules, rule)
	}
	for _, p := range n.Publish {
		publish := IngressPublish{Port: uint16(p.Port)}
		if p.Address.Present {
			publish.Address = p.Address.Value.Addr()
		}
		r.Publish = append(r.Publish, publish)
	}
	return r, nil
}

func PolicyRuleFromWire(rule *apigen.NetPolicyRule) (PolicyRule, error) {
	if rule == nil {
		return PolicyRule{}, fmt.Errorf("policy rule is nil")
	}
	source, err := policyPeerFromWire(&rule.Source)
	if err != nil {
		return PolicyRule{}, fmt.Errorf("policy rule source: %w", err)
	}
	destination, err := policyPeerFromWire(&rule.Destination)
	if err != nil {
		return PolicyRule{}, fmt.Errorf("policy rule destination: %w", err)
	}
	converted := PolicyRule{Source: source, Destination: destination}
	for i := range rule.Ports {
		match, err := portMatchFromWire(&rule.Ports[i])
		if err != nil {
			return PolicyRule{}, err
		}
		converted.Ports = append(converted.Ports, match)
	}
	return converted, nil
}

func policyPeerFromWire(peer *apigen.NetPolicyPeer) (PolicyPeer, error) {
	if peer == nil {
		return PolicyPeer{}, fmt.Errorf("peer is nil")
	}
	if peer.SpaceID > uint64(MaxSpaceID) {
		return PolicyPeer{}, fmt.Errorf("space id %d is outside 0..%d", peer.SpaceID, MaxSpaceID)
	}
	if peer.DeploymentID > uint64(MaxDeploymentID) {
		return PolicyPeer{}, fmt.Errorf("deployment id %d is outside 0..%d", peer.DeploymentID, MaxDeploymentID)
	}
	return PolicyPeer{SpaceID: int32(peer.SpaceID), DeploymentID: int32(peer.DeploymentID)}, nil
}

func portMatchFromWire(port *apigen.NetPortMatch) (PortMatch, error) {
	if port == nil {
		return PortMatch{}, fmt.Errorf("port match is nil")
	}
	var protocol uint8
	switch port.Protocol {
	case apigen.NetProtocol_NET_PROTOCOL_TCP:
		protocol = unix.IPPROTO_TCP
	case apigen.NetProtocol_NET_PROTOCOL_UDP:
		protocol = unix.IPPROTO_UDP
	default:
		return PortMatch{}, fmt.Errorf("port match has invalid protocol %d", port.Protocol)
	}
	start, end := port.Range.Start, port.Range.End
	if start < 1 || start > 65535 {
		return PortMatch{}, fmt.Errorf("port %d is outside 1..65535", start)
	}
	if end != 0 && (end < start || end > 65535) {
		return PortMatch{}, fmt.Errorf("port range end %d is invalid for start %d", end, start)
	}
	match := PortMatch{Protocol: protocol, Port: uint16(start)}
	if end > start {
		match.PortEnd = uint16(end)
	}
	return match, nil
}

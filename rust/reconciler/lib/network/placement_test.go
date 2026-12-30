package network

import (
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"golang.org/x/sys/unix"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

func TestWithdrawalBeforePeerChange(t *testing.T) {
	target := PolicyPeer{SpaceID: 1, DeploymentID: 7}
	path := func(instance int32) PolicyRule {
		return PolicyRule{Source: PolicyPeer{SpaceID: 2, DeploymentID: 9, InstanceID: instance}, Destination: target}
	}
	narrowed := path(12)
	narrowed.Ports = []PortMatch{{Protocol: unix.IPPROTO_TCP, Port: 5432}}
	previous := []PolicyRule{path(11), path(12), path(13)}
	desired := []PolicyRule{narrowed, path(13), path(14)}
	kept := retainedRules(previous, desired)
	if len(kept) != 1 || kept[0].Source.InstanceID != 13 {
		t.Fatalf("only the unchanged path should survive while topology is changing, got %+v", kept)
	}
	if _, err := PolicyRuleFromWire(&apigen.NetPolicyRule{
		Source:      apigen.NetPolicyPeer{SpaceID: 2, DeploymentID: 9},
		Destination: apigen.NetPolicyPeer{SpaceID: 1, DeploymentID: 7},
	}); err == nil {
		t.Fatal("accepted a rule covering every version of a deployment")
	}
}

func TestWireGuardMovesServingRouteAndKeepsDrainingPlacement(t *testing.T) {
	p := testPrefix(t)
	serving, err := p.InstanceCIDR(2, 7, 0)
	if err != nil {
		t.Fatal(err)
	}
	old, err := p.PlacementCIDR(2, 7, 0, 11)
	if err != nil {
		t.Fatal(err)
	}
	next, err := p.PlacementCIDR(2, 7, 0, 12)
	if err != nil {
		t.Fatal(err)
	}
	unrelated, err := p.PlacementCIDR(1, 3, 0, 4)
	if err != nil {
		t.Fatal(err)
	}
	a, b, c := wgtypes.Key{1}, wgtypes.Key{2}, wgtypes.Key{3}
	live := []wgtypes.Peer{
		{PublicKey: a, AllowedIPs: ipNets([]netip.Prefix{serving, old})},
		{PublicKey: b, AllowedIPs: ipNets([]netip.Prefix{next})},
		{PublicKey: c, AllowedIPs: ipNets([]netip.Prefix{unrelated})},
	}
	desired := []wgPeer{
		{PublicKey: a, AllowedIPs: []netip.Prefix{old}},
		{PublicKey: b, AllowedIPs: []netip.Prefix{serving, next}},
		{PublicKey: c, AllowedIPs: []netip.Prefix{unrelated}},
	}
	changes := wgPeerChanges(live, desired, nil)
	if len(changes) != 2 || changes[0].PublicKey != a || changes[1].PublicKey != b {
		t.Fatalf("changing a placement disturbed an unrelated peer: %+v", changes)
	}
	for i, change := range changes {
		if !change.UpdateOnly || change.Remove || change.Endpoint != nil || len(change.AllowedIPs) != 1 {
			t.Fatalf("peer must stay in place, got %+v", change)
		}
		want := []netip.Prefix{old, serving}[i]
		if change.ReplaceAllowedIPs != (i == 0) || ipNetPrefix(change.AllowedIPs[0]) != want {
			t.Fatalf("unexpected route change: %+v", change)
		}
	}
}

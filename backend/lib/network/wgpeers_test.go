package network

import (
	"net"
	"net/netip"
	"reflect"
	"testing"

	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

func TestWGPeerChanges(t *testing.T) {
	keyA := wgtypes.Key{1}
	keyB := wgtypes.Key{2}
	keyC := wgtypes.Key{3}
	reported := netip.MustParseAddrPort("[2001:db8::a]:51833")
	roamed := netip.MustParseAddrPort("[2001:db8::ffff]:40000")
	moved := netip.MustParseAddrPort("[2001:db8::b]:51833")
	p1 := netip.MustParsePrefix("fd00:0:0:2:0:1300::/100")
	p2 := netip.MustParsePrefix("fd00:0:0:2:0:400::/100")
	p3 := netip.MustParsePrefix("fd00:0:0:3:0:2800::/100")

	livePeer := func(key wgtypes.Key, endpoint netip.AddrPort, prefixes ...netip.Prefix) wgtypes.Peer {
		return wgtypes.Peer{PublicKey: key, Endpoint: net.UDPAddrFromAddrPort(endpoint), AllowedIPs: ipNets(prefixes)}
	}
	want := func(key wgtypes.Key, endpoint netip.AddrPort, prefixes ...netip.Prefix) wgPeer {
		return wgPeer{PublicKey: key, Endpoint: endpoint, AllowedIPs: prefixes}
	}

	cases := []struct {
		name    string
		live    []wgtypes.Peer
		desired []wgPeer
		wanted  map[wgtypes.Key]netip.AddrPort
		changes []wgtypes.PeerConfig
	}{
		{
			name:    "a peer that is as desired is not named",
			live:    []wgtypes.Peer{livePeer(keyA, reported, p1, p2)},
			desired: []wgPeer{want(keyA, reported, p1, p2)},
			wanted:  map[wgtypes.Key]netip.AddrPort{keyA: reported},
		},
		{
			name:    "a peer that roamed keeps its endpoint",
			live:    []wgtypes.Peer{livePeer(keyA, roamed, p1)},
			desired: []wgPeer{want(keyA, reported, p1)},
			wanted:  map[wgtypes.Key]netip.AddrPort{keyA: reported},
		},
		{
			name:    "a peer that roamed keeps its endpoint when its report changes",
			live:    []wgtypes.Peer{livePeer(keyA, roamed, p1)},
			desired: []wgPeer{want(keyA, moved, p1)},
			wanted:  map[wgtypes.Key]netip.AddrPort{keyA: reported},
		},
		{
			name:    "after a start of the agent a live peer keeps its endpoint",
			live:    []wgtypes.Peer{livePeer(keyA, roamed, p1)},
			desired: []wgPeer{want(keyA, reported, p1)},
		},
		{
			name:    "a peer at its reported address follows the report",
			live:    []wgtypes.Peer{livePeer(keyA, reported, p1)},
			desired: []wgPeer{want(keyA, moved, p1)},
			wanted:  map[wgtypes.Key]netip.AddrPort{keyA: reported},
			changes: []wgtypes.PeerConfig{{PublicKey: keyA, UpdateOnly: true, Endpoint: net.UDPAddrFromAddrPort(moved)}},
		},
		{
			name:    "a new prefix is added to the ones the peer holds",
			live:    []wgtypes.Peer{livePeer(keyA, roamed, p1)},
			desired: []wgPeer{want(keyA, reported, p1, p2)},
			wanted:  map[wgtypes.Key]netip.AddrPort{keyA: reported},
			changes: []wgtypes.PeerConfig{{PublicKey: keyA, UpdateOnly: true, AllowedIPs: ipNets([]netip.Prefix{p2})}},
		},
		{
			name:    "a prefix the peer no longer routes restates its list",
			live:    []wgtypes.Peer{livePeer(keyA, roamed, p1, p2)},
			desired: []wgPeer{want(keyA, reported, p1, p3)},
			wanted:  map[wgtypes.Key]netip.AddrPort{keyA: reported},
			changes: []wgtypes.PeerConfig{{PublicKey: keyA, UpdateOnly: true, ReplaceAllowedIPs: true, AllowedIPs: ipNets([]netip.Prefix{p1, p3})}},
		},
		{
			name:    "a node that left is removed and a node that joined is added, beside one that stays",
			live:    []wgtypes.Peer{livePeer(keyA, roamed, p1), livePeer(keyB, reported, p2)},
			desired: []wgPeer{want(keyA, reported, p1), want(keyC, moved, p3)},
			wanted:  map[wgtypes.Key]netip.AddrPort{keyA: reported, keyB: reported},
			changes: []wgtypes.PeerConfig{
				{PublicKey: keyB, Remove: true},
				{PublicKey: keyC, Endpoint: net.UDPAddrFromAddrPort(moved), ReplaceAllowedIPs: true, AllowedIPs: ipNets([]netip.Prefix{p3})},
			},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := wgPeerChanges(tc.live, tc.desired, tc.wanted)
			if !reflect.DeepEqual(got, tc.changes) {
				t.Fatalf("changes\n got %+v\nwant %+v", got, tc.changes)
			}
		})
	}
}

func TestWGPeerChangesReadsAnIPv4Endpoint(t *testing.T) {
	key := wgtypes.Key{1}
	reported := netip.MustParseAddrPort("192.0.2.7:51833")
	moved := netip.MustParseAddrPort("192.0.2.8:51833")
	prefix := netip.MustParsePrefix("fd00:0:0:2:0:1300::/100")
	// The kernel reports an IPv4 endpoint in its 16 byte form.
	live := []wgtypes.Peer{{
		PublicKey:  key,
		Endpoint:   &net.UDPAddr{IP: net.ParseIP("192.0.2.7").To16(), Port: 51833},
		AllowedIPs: ipNets([]netip.Prefix{prefix}),
	}}
	got := wgPeerChanges(live, []wgPeer{{PublicKey: key, Endpoint: moved, AllowedIPs: []netip.Prefix{prefix}}}, map[wgtypes.Key]netip.AddrPort{key: reported})
	want := []wgtypes.PeerConfig{{PublicKey: key, UpdateOnly: true, Endpoint: net.UDPAddrFromAddrPort(moved)}}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("changes\n got %+v\nwant %+v", got, want)
	}
}

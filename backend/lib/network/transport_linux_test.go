//go:build linux

package network

import (
	"net"
	"net/netip"
	"testing"
	"time"

	"github.com/vishvananda/netlink"
	"golang.zx2c4.com/wireguard/wgctrl"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

// A reconcile used to restate the whole peer set, which removes every peer
// and adds it again: the session keys went, and the endpoint went back to the
// reported one. A node behind a home router could then not be reached until
// it sent a packet itself. The keepalive interval here is set beside the
// reconciler and nothing in it states one, so it lasts exactly as long as the
// peer is not replaced.
func TestReconcileWGDeviceKeepsLivePeers(t *testing.T) {
	requireNetnsTests(t)
	t.Cleanup(func() {
		if link, err := netlink.LinkByName(WGLinkName); err == nil {
			_ = netlink.LinkDel(link)
		}
	})
	privateKey, err := wgtypes.GeneratePrivateKey()
	if err != nil {
		t.Fatal(err)
	}
	peerKey := func() wgtypes.Key {
		key, err := wgtypes.GeneratePrivateKey()
		if err != nil {
			t.Fatal(err)
		}
		return key.PublicKey()
	}
	homeKey, otherKey, joinedKey := peerKey(), peerKey(), peerKey()
	peers := map[int32]Peer{
		2: {NodeID: 2, Endpoint: netip.MustParseAddr("2001:db8::2"), WGKey: homeKey.String(), WGPort: 51833},
		3: {NodeID: 3, Endpoint: netip.MustParseAddr("2001:db8::3"), WGKey: otherKey.String(), WGPort: 51833},
	}
	route := func(prefix string, node int32) RemoteRoute {
		return RemoteRoute{Prefix: netip.MustParsePrefix(prefix), NodeID: node}
	}
	routes := []RemoteRoute{route("fd00:0:0:2:0:1300::/100", 2), route("fd00:0:0:2:0:400::/100", 3)}

	_, _, wanted, err := reconcileWGDevice(privateKey, 51833, peers, routes, nil)
	if err != nil {
		t.Fatal(err)
	}

	client, err := wgctrl.New()
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	roamed := &net.UDPAddr{IP: net.ParseIP("2001:db8::ffff"), Port: 40000}
	keepalive := 7 * time.Second
	if err := client.ConfigureDevice(WGLinkName, wgtypes.Config{Peers: []wgtypes.PeerConfig{{
		PublicKey: homeKey, UpdateOnly: true, Endpoint: roamed, PersistentKeepaliveInterval: &keepalive,
	}}}); err != nil {
		t.Fatal(err)
	}
	livePeers := func() map[wgtypes.Key]wgtypes.Peer {
		device, err := client.Device(WGLinkName)
		if err != nil {
			t.Fatal(err)
		}
		byKey := make(map[wgtypes.Key]wgtypes.Peer, len(device.Peers))
		for _, peer := range device.Peers {
			byKey[peer.PublicKey] = peer
		}
		return byKey
	}
	allowed := func(peer wgtypes.Peer) map[netip.Prefix]struct{} {
		set := make(map[netip.Prefix]struct{}, len(peer.AllowedIPs))
		for _, ipNet := range peer.AllowedIPs {
			set[ipNetPrefix(ipNet)] = struct{}{}
		}
		return set
	}
	assertHome := func(step string, prefixes ...string) {
		t.Helper()
		home, ok := livePeers()[homeKey]
		if !ok {
			t.Fatalf("%s: the peer is gone", step)
		}
		if home.PersistentKeepaliveInterval != keepalive {
			t.Fatalf("%s: the peer was replaced: keepalive %s", step, home.PersistentKeepaliveInterval)
		}
		if got := udpAddrPort(home.Endpoint); got != roamed.AddrPort() {
			t.Fatalf("%s: endpoint %s, want the roamed %s", step, got, roamed)
		}
		got := allowed(home)
		if len(got) != len(prefixes) {
			t.Fatalf("%s: allowed-ips %v, want %v", step, home.AllowedIPs, prefixes)
		}
		for _, prefix := range prefixes {
			if _, ok := got[netip.MustParsePrefix(prefix)]; !ok {
				t.Fatalf("%s: allowed-ips %v, want %v", step, home.AllowedIPs, prefixes)
			}
		}
	}

	// The same topology again, as every network map of the cluster brings.
	if _, _, wanted, err = reconcileWGDevice(privateKey, 51833, peers, routes, wanted); err != nil {
		t.Fatal(err)
	}
	assertHome("same topology", "fd00:0:0:2:0:1300::/100")

	// An instance starts on the node, then the first one stops.
	routes = append(routes, route("fd00:0:0:3:0:2800::/100", 2))
	if _, _, wanted, err = reconcileWGDevice(privateKey, 51833, peers, routes, wanted); err != nil {
		t.Fatal(err)
	}
	assertHome("added route", "fd00:0:0:2:0:1300::/100", "fd00:0:0:3:0:2800::/100")
	routes = []RemoteRoute{route("fd00:0:0:2:0:400::/100", 3), route("fd00:0:0:3:0:2800::/100", 2)}
	if _, _, wanted, err = reconcileWGDevice(privateKey, 51833, peers, routes, wanted); err != nil {
		t.Fatal(err)
	}
	assertHome("removed route", "fd00:0:0:3:0:2800::/100")

	// The agent restarts: it holds no wanted endpoints, the device is as it was.
	if _, _, wanted, err = reconcileWGDevice(privateKey, 51833, peers, routes, nil); err != nil {
		t.Fatal(err)
	}
	assertHome("agent restart", "fd00:0:0:3:0:2800::/100")

	// A node leaves and another joins.
	delete(peers, 3)
	peers[4] = Peer{NodeID: 4, Endpoint: netip.MustParseAddr("2001:db8::4"), WGKey: joinedKey.String(), WGPort: 51833}
	routes = []RemoteRoute{route("fd00:0:0:3:0:2800::/100", 2), route("fd00:0:0:2:0:900::/100", 4)}
	if _, _, wanted, err = reconcileWGDevice(privateKey, 51833, peers, routes, wanted); err != nil {
		t.Fatal(err)
	}
	assertHome("node left and node joined", "fd00:0:0:3:0:2800::/100")
	live := livePeers()
	if _, ok := live[otherKey]; ok {
		t.Fatal("the peer of the node that left is still there")
	}
	joined, ok := live[joinedKey]
	if !ok {
		t.Fatal("the peer of the node that joined is missing")
	}
	if got := udpAddrPort(joined.Endpoint); got != netip.MustParseAddrPort("[2001:db8::4]:51833") {
		t.Fatalf("joined endpoint %s", got)
	}

	// A node that sits at its reported address follows a new report.
	peers[4] = Peer{NodeID: 4, Endpoint: netip.MustParseAddr("2001:db8::44"), WGKey: joinedKey.String(), WGPort: 51833}
	if _, _, _, err = reconcileWGDevice(privateKey, 51833, peers, routes, wanted); err != nil {
		t.Fatal(err)
	}
	if got := udpAddrPort(livePeers()[joinedKey].Endpoint); got != netip.MustParseAddrPort("[2001:db8::44]:51833") {
		t.Fatalf("endpoint after a new report %s", got)
	}
	assertHome("new report of another node", "fd00:0:0:3:0:2800::/100")
}

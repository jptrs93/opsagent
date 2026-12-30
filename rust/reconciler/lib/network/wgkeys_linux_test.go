//go:build linux

package network

import (
	"encoding/hex"
	"net/netip"
	"testing"

	"github.com/vishvananda/netlink"
	"golang.zx2c4.com/wireguard/wgctrl"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

func TestWireGuardDeviceTakesAnyPeerKey(t *testing.T) {
	requireNetnsTests(t)
	t.Cleanup(func() {
		if link, err := netlink.LinkByName(WGLinkName); err == nil {
			_ = netlink.LinkDel(link)
		}
	})
	private := testKey(t)
	good, shared := testKey(t).PublicKey(), testKey(t).PublicKey()
	var lowOrder wgtypes.Key
	point, err := hex.DecodeString("e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800")
	if err != nil {
		t.Fatal(err)
	}
	copy(lowOrder[:], point)
	keys := map[int32]wgtypes.Key{2: good, 3: shared, 4: shared, 5: private.PublicKey(), 6: {}, 7: lowOrder}
	peers := make(map[int32]Peer, len(keys))
	var routes []RemoteRoute
	prefixOf := func(id int32) netip.Prefix {
		return netip.PrefixFrom(netip.AddrFrom16([16]byte{0xfd, 1, 2, 3, 4, 5, 0, byte(id)}), 120)
	}
	for id, key := range keys {
		peers[id] = Peer{NodeID: id, Endpoint: netip.AddrFrom4([4]byte{10, 0, 0, byte(id)}), WGKey: key, WGPort: 51833}
		routes = append(routes, RemoteRoute{NodeID: id, Prefix: prefixOf(id)})
	}

	var wanted map[wgtypes.Key]netip.AddrPort
	for round := range 3 {
		_, _, endpoints, err := reconcileWGDevice(private, 51998, peers, routes, wanted)
		if err != nil {
			t.Fatalf("round %d: %v", round, err)
		}
		wanted = endpoints
		client, err := wgctrl.New()
		if err != nil {
			t.Fatal(err)
		}
		device, err := client.Device(WGLinkName)
		client.Close()
		if err != nil {
			t.Fatal(err)
		}
		live := make(map[wgtypes.Key][]netip.Prefix, len(device.Peers))
		for _, peer := range device.Peers {
			for _, allowed := range peer.AllowedIPs {
				live[peer.PublicKey] = append(live[peer.PublicKey], ipNetPrefix(allowed))
			}
		}
		if len(device.Peers) != 4 {
			t.Fatalf("round %d: the device holds %d peers", round, len(device.Peers))
		}
		for id, key := range map[int32]wgtypes.Key{2: good, 6: {}, 7: lowOrder} {
			if got := live[key]; len(got) != 1 || got[0] != prefixOf(id) {
				t.Fatalf("round %d: the peer of node %d routes %v", round, id, got)
			}
		}
		// Each reconcile gives the one peer of the two nodes to the other node.
		if got := live[shared]; len(got) != 1 || got[0] != prefixOf(3) && got[0] != prefixOf(4) {
			t.Fatalf("round %d: the peer of nodes 3 and 4 routes %v", round, got)
		}
		if _, own := live[private.PublicKey()]; own {
			t.Fatalf("round %d: the device holds a peer of its own key", round)
		}
	}
}

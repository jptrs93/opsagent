package network

import (
	"net"
	"net/netip"

	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

// wgPeer is one desired peer of the WireGuard device: a remote node, the
// underlay endpoint it reports, and the routed prefixes assigned to it.
type wgPeer struct {
	PublicKey  wgtypes.Key
	Endpoint   netip.AddrPort
	AllowedIPs []netip.Prefix
}

// wgPeerChanges returns the changes that turn the live peers of the device
// into the desired ones. A peer that is already as desired is not named, and
// a peer that stays is updated in place, so its session keys and the endpoint
// the kernel learned from its packets survive. A node behind a router that
// admits no inbound packet is reachable only at the endpoint it last sent
// from, and only for as long as its session lasts: replacing the peer set
// cuts every flow to such a node until the node sends again.
//
// wanted holds the endpoint the previous reconcile wanted for each peer. The
// endpoint of a live peer is set only when the wanted one changed and the
// peer still sits at the previous one, which is a node whose address
// changed. A peer that roamed keeps the endpoint it roamed to.
func wgPeerChanges(live []wgtypes.Peer, desired []wgPeer, wanted map[wgtypes.Key]netip.AddrPort) []wgtypes.PeerConfig {
	liveByKey := make(map[wgtypes.Key]wgtypes.Peer, len(live))
	for _, peer := range live {
		liveByKey[peer.PublicKey] = peer
	}
	desiredKeys := make(map[wgtypes.Key]struct{}, len(desired))
	for _, peer := range desired {
		desiredKeys[peer.PublicKey] = struct{}{}
	}

	var changes []wgtypes.PeerConfig
	for _, peer := range live {
		if _, ok := desiredKeys[peer.PublicKey]; !ok {
			changes = append(changes, wgtypes.PeerConfig{PublicKey: peer.PublicKey, Remove: true})
		}
	}
	for _, peer := range desired {
		current, ok := liveByKey[peer.PublicKey]
		if !ok {
			changes = append(changes, wgtypes.PeerConfig{
				PublicKey:         peer.PublicKey,
				Endpoint:          net.UDPAddrFromAddrPort(peer.Endpoint),
				ReplaceAllowedIPs: true,
				AllowedIPs:        ipNets(peer.AllowedIPs),
			})
			continue
		}
		change := wgtypes.PeerConfig{PublicKey: peer.PublicKey, UpdateOnly: true}
		changed := false
		if previous, ok := wanted[peer.PublicKey]; ok && previous != peer.Endpoint && udpAddrPort(current.Endpoint) == previous {
			change.Endpoint = net.UDPAddrFromAddrPort(peer.Endpoint)
			changed = true
		}
		liveIPs := make(map[netip.Prefix]struct{}, len(current.AllowedIPs))
		for _, allowed := range current.AllowedIPs {
			liveIPs[ipNetPrefix(allowed)] = struct{}{}
		}
		var missing []netip.Prefix
		for _, prefix := range peer.AllowedIPs {
			if _, ok := liveIPs[prefix]; !ok {
				missing = append(missing, prefix)
			}
			delete(liveIPs, prefix)
		}
		switch {
		case len(liveIPs) > 0:
			// The peer holds a prefix it no longer routes, and the only
			// way to take one prefix away is to state the whole list.
			change.ReplaceAllowedIPs = true
			change.AllowedIPs = ipNets(peer.AllowedIPs)
			changed = true
		case len(missing) > 0:
			change.AllowedIPs = ipNets(missing)
			changed = true
		}
		if changed {
			changes = append(changes, change)
		}
	}
	return changes
}

func ipNets(prefixes []netip.Prefix) []net.IPNet {
	nets := make([]net.IPNet, 0, len(prefixes))
	for _, prefix := range prefixes {
		nets = append(nets, net.IPNet{
			IP:   prefix.Addr().AsSlice(),
			Mask: net.CIDRMask(prefix.Bits(), prefix.Addr().BitLen()),
		})
	}
	return nets
}

func ipNetPrefix(allowed net.IPNet) netip.Prefix {
	ones, _ := allowed.Mask.Size()
	addr, _ := netip.AddrFromSlice(allowed.IP)
	return netip.PrefixFrom(addr.Unmap(), ones)
}

func udpAddrPort(addr *net.UDPAddr) netip.AddrPort {
	addrPort := addr.AddrPort()
	return netip.AddrPortFrom(addrPort.Addr().Unmap(), addrPort.Port())
}

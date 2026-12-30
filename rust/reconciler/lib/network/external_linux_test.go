//go:build linux

package network

import (
	"bufio"
	"context"
	"fmt"
	"io"
	"net"
	"net/netip"
	"os"
	"runtime"
	"strings"
	"testing"
	"time"

	"github.com/google/nftables"
	"github.com/google/nftables/expr"
	"github.com/vishvananda/netlink"
	"github.com/vishvananda/netns"
	"golang.org/x/sys/unix"
	"golang.zx2c4.com/wireguard/wgctrl"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

func requireNetnsTests(t *testing.T) {
	t.Helper()
	if os.Getenv("OPENDEPLOY_NETNS_TESTS") == "" || os.Geteuid() != 0 {
		t.Skip("set OPENDEPLOY_NETNS_TESTS and run as root in a disposable privileged container to exercise real network namespaces")
	}
}

const (
	testDialTimeout   = 3 * time.Second
	testRefuseTimeout = time.Second
	testUDPWait       = 500 * time.Millisecond
)

func inNetns(t *testing.T, ns netns.NsHandle, f func()) {
	t.Helper()
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	origin, err := netns.Get()
	if err != nil {
		t.Fatal(err)
	}
	defer origin.Close()
	if err := netns.Set(ns); err != nil {
		t.Fatal(err)
	}
	defer func() {
		if err := netns.Set(origin); err != nil {
			panic(fmt.Sprintf("restoring original netns: %v", err))
		}
	}()
	f()
}

func testNamedNetns(t *testing.T, name string) netns.NsHandle {
	t.Helper()
	ns, err := createNamedNetns(name, 0, false)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		ns.Close()
		deleteNamedNetns(context.Background(), name)
	})
	return ns
}

func testLink(t *testing.T, nodeName string, far netns.NsHandle, nodeAddrs, farAddrs []netip.Prefix) {
	t.Helper()
	peerName := nodeName + "p"
	if err := netlink.LinkAdd(&netlink.Veth{LinkAttrs: netlink.LinkAttrs{Name: nodeName}, PeerName: peerName}); err != nil {
		t.Fatal(err)
	}
	nodeLink, err := netlink.LinkByName(nodeName)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = netlink.LinkDel(nodeLink) })
	peer, err := netlink.LinkByName(peerName)
	if err != nil {
		t.Fatal(err)
	}
	if err := netlink.LinkSetNsFd(peer, int(far)); err != nil {
		t.Fatal(err)
	}
	for _, addr := range nodeAddrs {
		if err := netlink.AddrAdd(nodeLink, &netlink.Addr{IPNet: netipPrefixToIPNet(addr), Flags: unix.IFA_F_NODAD}); err != nil {
			t.Fatal(err)
		}
	}
	if err := netlink.LinkSetUp(nodeLink); err != nil {
		t.Fatal(err)
	}
	h, err := netlink.NewHandleAt(far)
	if err != nil {
		t.Fatal(err)
	}
	defer h.Close()
	if lo, err := h.LinkByName("lo"); err == nil {
		_ = h.LinkSetUp(lo)
	}
	farLink, err := h.LinkByName(peerName)
	if err != nil {
		t.Fatal(err)
	}
	for _, addr := range farAddrs {
		if err := h.AddrAdd(farLink, &netlink.Addr{IPNet: netipPrefixToIPNet(addr), Flags: unix.IFA_F_NODAD}); err != nil {
			t.Fatal(err)
		}
	}
	if err := h.LinkSetUp(farLink); err != nil {
		t.Fatal(err)
	}
	var routed4, routed6 bool
	for _, addr := range nodeAddrs {
		is6 := addr.Addr().Is6()
		if (is6 && routed6) || (!is6 && routed4) {
			continue
		}
		if err := h.RouteAdd(&netlink.Route{LinkIndex: farLink.Attrs().Index, Gw: net.IP(addr.Addr().AsSlice())}); err != nil {
			t.Fatal(err)
		}
		routed4, routed6 = routed4 || !is6, routed6 || is6
	}
}

func testServeTCP(t *testing.T, ns netns.NsHandle, port uint16, name string) {
	t.Helper()
	var listener net.Listener
	inNetns(t, ns, func() {
		var err error
		if listener, err = net.Listen("tcp", fmt.Sprintf(":%d", port)); err != nil {
			t.Fatal(err)
		}
	})
	t.Cleanup(func() { listener.Close() })
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			go func() {
				defer conn.Close()
				seen := conn.RemoteAddr().(*net.TCPAddr).AddrPort().Addr().Unmap()
				fmt.Fprintf(conn, "%s %s\n", name, seen)
				io.Copy(conn, conn)
			}()
		}
	}()
}

func testServeUDP(t *testing.T, ns netns.NsHandle, port uint16) <-chan string {
	t.Helper()
	var conn net.PacketConn
	inNetns(t, ns, func() {
		var err error
		if conn, err = net.ListenPacket("udp", fmt.Sprintf(":%d", port)); err != nil {
			t.Fatal(err)
		}
	})
	t.Cleanup(func() { conn.Close() })
	received := make(chan string, 64)
	go func() {
		buf := make([]byte, 256)
		for {
			n, _, err := conn.ReadFrom(buf)
			if err != nil {
				return
			}
			received <- string(buf[:n])
		}
	}()
	return received
}

type testSession struct {
	conn   net.Conn
	reader *bufio.Reader
	server string
	seen   netip.Addr
}

func testOpen(t *testing.T, ns netns.NsHandle, local netip.Addr, remote netip.AddrPort, timeout time.Duration) (*testSession, error) {
	t.Helper()
	dialer := net.Dialer{Timeout: timeout}
	if local.IsValid() {
		dialer.LocalAddr = net.TCPAddrFromAddrPort(netip.AddrPortFrom(local, 0))
	}
	var conn net.Conn
	var err error
	inNetns(t, ns, func() { conn, err = dialer.Dial("tcp", remote.String()) })
	if err != nil {
		return nil, err
	}
	s := &testSession{conn: conn, reader: bufio.NewReader(conn)}
	conn.SetDeadline(time.Now().Add(timeout))
	greeting, err := s.reader.ReadString('\n')
	if err != nil {
		conn.Close()
		return nil, fmt.Errorf("reading the greeting: %w", err)
	}
	name, seen, _ := strings.Cut(strings.TrimSpace(greeting), " ")
	s.server = name
	s.seen, _ = netip.ParseAddr(seen)
	return s, nil
}

func (s *testSession) echo(message string) error {
	s.conn.SetDeadline(time.Now().Add(testDialTimeout))
	if _, err := fmt.Fprintln(s.conn, message); err != nil {
		return err
	}
	line, err := s.reader.ReadString('\n')
	if err != nil {
		return err
	}
	if strings.TrimSpace(line) != message {
		return fmt.Errorf("echoed %q, want %q", line, message)
	}
	return nil
}

type externalTest struct {
	root   *testing.T
	t      *testing.T
	udp    <-chan string
	tokens int
}

func (e *externalTest) reaches(what string, ns netns.NsHandle, local netip.Addr, remote netip.AddrPort, server string) *testSession {
	e.t.Helper()
	s, err := testOpen(e.t, ns, local, remote, testDialTimeout)
	if err != nil {
		e.t.Errorf("%s: %s is not reached: %v", what, remote, err)
		return nil
	}
	e.root.Cleanup(func() { s.conn.Close() })
	if s.server != server {
		e.t.Errorf("%s: %s is answered by %q, want %q", what, remote, s.server, server)
	}
	return s
}

func (e *externalTest) refused(what string, ns netns.NsHandle, local netip.Addr, remote netip.AddrPort) {
	e.t.Helper()
	s, err := testOpen(e.t, ns, local, remote, testRefuseTimeout)
	if err == nil {
		s.conn.Close()
		e.t.Errorf("%s: %s is reached and answered by %q as %s, want no connection", what, remote, s.server, s.seen)
	}
}

func (e *externalTest) datagram(ns netns.NsHandle, local netip.Addr, remote netip.AddrPort) bool {
	e.t.Helper()
	e.tokens++
	token := fmt.Sprintf("datagram-%d", e.tokens)
	var conn *net.UDPConn
	inNetns(e.t, ns, func() {
		var err error
		if conn, err = net.ListenUDP("udp", net.UDPAddrFromAddrPort(netip.AddrPortFrom(local, 0))); err != nil {
			e.t.Fatal(err)
		}
	})
	defer conn.Close()
	for range 3 {
		if _, err := conn.WriteToUDPAddrPort([]byte(token), remote); err != nil {
			e.t.Fatalf("sending from %s to %s: %v", local, remote, err)
		}
		timeout := time.After(testUDPWait)
		for waiting := true; waiting; {
			select {
			case got := <-e.udp:
				if got == token {
					return true
				}
			case <-timeout:
				waiting = false
			}
		}
	}
	return false
}

func testAddr(addr netip.Addr, err error) netip.Addr {
	if err != nil {
		panic(err)
	}
	return addr
}

func testKey(t *testing.T) wgtypes.Key {
	t.Helper()
	key, err := wgtypes.GeneratePrivateKey()
	if err != nil {
		t.Fatal(err)
	}
	return key
}

func testRemoteWireGuard(t *testing.T, ns netns.NsHandle, key wgtypes.Key, peer wgtypes.Key, endpoint netip.AddrPort, cluster netip.Prefix, addrs []netip.Addr) {
	t.Helper()
	h, err := netlink.NewHandleAt(ns)
	if err != nil {
		t.Fatal(err)
	}
	defer h.Close()
	if err := h.LinkAdd(&netlink.Wireguard{LinkAttrs: netlink.LinkAttrs{Name: "wg0", MTU: wgMTU}}); err != nil {
		t.Fatalf("making a WireGuard device: %v", err)
	}
	wg, err := h.LinkByName("wg0")
	if err != nil {
		t.Fatal(err)
	}
	inNetns(t, ns, func() {
		client, err := wgctrl.New()
		if err != nil {
			t.Fatal(err)
		}
		defer client.Close()
		port := 51900
		if err := client.ConfigureDevice("wg0", wgtypes.Config{
			PrivateKey: &key,
			ListenPort: &port,
			Peers: []wgtypes.PeerConfig{{
				PublicKey:  peer,
				Endpoint:   net.UDPAddrFromAddrPort(endpoint),
				AllowedIPs: ipNets([]netip.Prefix{cluster}),
			}},
		}); err != nil {
			t.Fatal(err)
		}
	})
	for _, addr := range addrs {
		if err := h.AddrAdd(wg, &netlink.Addr{IPNet: netipPrefixToIPNet(netip.PrefixFrom(addr, 128)), Flags: unix.IFA_F_NODAD}); err != nil {
			t.Fatal(err)
		}
	}
	if err := h.LinkSetUp(wg); err != nil {
		t.Fatal(err)
	}
	if err := h.RouteAdd(&netlink.Route{LinkIndex: wg.Attrs().Index, Dst: netipPrefixToIPNet(cluster)}); err != nil {
		t.Fatal(err)
	}
}

func testContainer(t *testing.T, m *Manager, prefix Prefix, name string, spaceID, deploymentID, addressDeployment int32) (*ContainerNet, netns.NsHandle) {
	t.Helper()
	spec := ContainerNetSpec{
		ContainerID:  fmt.Sprintf("opendeploy-%d-%s", deploymentID, name),
		DeploymentID: deploymentID,
		InboundAddr:  testAddr(prefix.InboundAddr(spaceID, addressDeployment, 0)),
		OutboundAddr: testAddr(prefix.OutboundAddr(spaceID, addressDeployment, 0, 1, 1)),
	}
	cn, err := m.SetupContainerNet(spec)
	if err != nil {
		t.Fatalf("setting up the network of %s: %v", name, err)
	}
	t.Cleanup(func() { New(prefix, m.NodeID()).TeardownContainerNetState(spec.ContainerID, deploymentID) })
	if err := m.Activate(cn); err != nil {
		t.Fatal(err)
	}
	ns, err := netns.GetFromName(spec.ContainerID)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { ns.Close() })
	testServeTCP(t, ns, 8080, name)
	return cn, ns
}

func TestExternalTrafficToContainers(t *testing.T) {
	requireNetnsTests(t)
	const nodeID = 3
	prefix := testPrefix(t)
	m := New(prefix, nodeID)
	node, err := netns.Get()
	if err != nil {
		t.Fatal(err)
	}
	defer node.Close()
	if err := m.EnsureBase(); err != nil {
		t.Fatalf("applying the base rule set: %v", err)
	}
	for _, name := range []string{"all", "default"} {
		if err := os.WriteFile("/proc/sys/net/ipv4/conf/"+name+"/rp_filter", []byte("0"), 0); err != nil {
			t.Fatal(err)
		}
	}

	var (
		nodeLAN4      = netip.MustParseAddr("192.168.77.1")
		nodeLAN6      = netip.MustParseAddr("2001:db8:77::1")
		neighbour4    = netip.MustParseAddr("192.168.77.2")
		neighbour6    = netip.MustParseAddr("2001:db8:77::2")
		allowed4      = netip.MustParseAddr("192.168.77.3")
		allowed6      = netip.MustParseAddr("2001:db8:77::3")
		nodeUnderlay  = netip.MustParseAddr("192.168.78.1")
		otherUnderlay = netip.MustParseAddr("192.168.78.2")
		spoofed6      = testAddr(prefix.OutboundAddr(5, 100, 0, 1, 1))
		remoteSame6   = testAddr(prefix.OutboundAddr(5, 20, 0, 1, 1))
		remoteOther6  = testAddr(prefix.OutboundAddr(7, 21, 0, 1, 1))
	)
	_, spoofed4, err := V4Pair(100, 0)
	if err != nil {
		t.Fatal(err)
	}

	lan := testNamedNetns(t, "odtest-lan")
	testLink(t, "lan0", lan,
		[]netip.Prefix{netip.PrefixFrom(nodeLAN4, 24), netip.PrefixFrom(nodeLAN6, 64)},
		[]netip.Prefix{
			netip.PrefixFrom(neighbour4, 24), netip.PrefixFrom(allowed4, 24), netip.PrefixFrom(spoofed4, 32),
			netip.PrefixFrom(neighbour6, 64), netip.PrefixFrom(allowed6, 64), netip.PrefixFrom(spoofed6, 128),
		})
	testServeTCP(t, lan, 7000, "lan")

	web, webNS := testContainer(t, m, prefix, "web", 5, 7, 7)
	peer, peerNS := testContainer(t, m, prefix, "peer", 5, 8, 8)
	crossSpace, otherNS := testContainer(t, m, prefix, "other", 6, 9, 9)
	proxy, proxyNS := testContainer(t, m, prefix, "proxy", SystemSpaceID, NetproxyDeploymentID, nodeID)
	testServeTCP(t, proxyNS, DNSPort, "dns")
	testServeTCP(t, proxyNS, 443, "ingress")
	e := &externalTest{root: t, t: t, udp: testServeUDP(t, webNS, 9000)}

	forwards := []HostPortRule{
		{Protocol: unix.IPPROTO_TCP, HostPort: 18080, TargetPort: 8080, TargetV6: web.InboundAddr, TargetV4: web.V4, SkipLoopback: true},
		{Protocol: unix.IPPROTO_UDP, HostPort: 19000, TargetPort: 9000, TargetV6: web.InboundAddr, TargetV4: web.V4, SkipLoopback: true},
		{
			Protocol: unix.IPPROTO_TCP, HostPort: 18081, TargetPort: 8080, TargetV6: web.InboundAddr, TargetV4: web.V4, SkipLoopback: true,
			Filtered: true, AllowV4: []netip.Prefix{netip.PrefixFrom(allowed4, 32)}, AllowV6: []netip.Prefix{netip.PrefixFrom(allowed6, 128)},
		},
	}
	publish := func(m *Manager) {
		t.Helper()
		if err := m.ApplyHostPorts(7, web.ContainerID, forwards); err != nil {
			t.Fatal(err)
		}
		if err := m.PublishNetproxy(proxy); err != nil {
			t.Fatal(err)
		}
	}

	at := netip.AddrPortFrom
	nodeKey, otherKey := testKey(t), testKey(t)
	other := testNamedNetns(t, "odtest-node")
	testLink(t, "wan0", other, []netip.Prefix{netip.PrefixFrom(nodeUnderlay, 24)}, []netip.Prefix{netip.PrefixFrom(otherUnderlay, 24)})
	testRemoteWireGuard(t, other, otherKey, nodeKey.PublicKey(), at(nodeUnderlay, 51833), prefix.CIDR(), []netip.Addr{remoteSame6, remoteOther6})
	routeOf := func(spaceID, deploymentID int32) RemoteRoute {
		cidr, err := prefix.PlacementCIDR(spaceID, deploymentID, 0, 1)
		if err != nil {
			t.Fatal(err)
		}
		return RemoteRoute{Prefix: cidr, NodeID: 4}
	}
	webTarget := PolicyPeer{SpaceID: 5, DeploymentID: 7}
	cross := PolicyRule{
		Source:      PolicyPeer{SpaceID: 6, DeploymentID: 9, InstanceID: 1},
		Destination: webTarget,
		Ports:       []PortMatch{{Protocol: unix.IPPROTO_TCP, Port: 8080}},
	}
	remote := Remote{
		Rules: []PolicyRule{
			{Source: PolicyPeer{SpaceID: 5, DeploymentID: 8, InstanceID: 1}, Destination: webTarget},
			{Source: PolicyPeer{SpaceID: 5, DeploymentID: 20, InstanceID: 1}, Destination: webTarget},
		},
		Topology: Topology{
			Prefix:      prefix,
			LocalNodeID: nodeID,
			LocalWGPort: 51833,
			Peers:       []Peer{{NodeID: 4, Endpoint: otherUnderlay, WGKey: otherKey.PublicKey(), WGPort: 51900}},
			Routes:      []RemoteRoute{routeOf(5, 20), routeOf(7, 21)},
		},
		Publish: []IngressPublish{{Port: 443}},
	}
	m.SetWGPrivateKey(nodeKey)
	t.Cleanup(func() {
		if link, err := netlink.LinkByName(WGLinkName); err == nil {
			_ = netlink.LinkDel(link)
		}
	})
	if err := m.ApplyRemote(remote); err != nil {
		t.Fatal(err)
	}
	publish(m)

	var forwarded, outward, local *testSession

	t.Run("port forward", func(t *testing.T) {
		e.t = t
		forwarded = e.reaches("neighbour over IPv4", lan, neighbour4, at(nodeLAN4, 18080), "web")
		if forwarded != nil && forwarded.seen != neighbour4 {
			t.Errorf("the container sees %s, want the neighbour %s", forwarded.seen, neighbour4)
		}
		if s := e.reaches("neighbour over IPv6", lan, neighbour6, at(nodeLAN6, 18080), "web"); s != nil && s.seen != neighbour6 {
			t.Errorf("the container sees %s, want the neighbour %s", s.seen, neighbour6)
		}
		e.reaches("ingress over IPv4", lan, neighbour4, at(nodeLAN4, 443), "ingress")
		e.reaches("ingress over IPv6", lan, neighbour6, at(nodeLAN6, 443), "ingress")
		if !e.datagram(lan, neighbour4, at(nodeLAN4, 19000)) {
			t.Error("a datagram to the IPv4 port forward did not arrive")
		}
		if !e.datagram(lan, neighbour6, at(nodeLAN6, 19000)) {
			t.Error("a datagram to the IPv6 port forward did not arrive")
		}
	})

	t.Run("port forward with an ip filter", func(t *testing.T) {
		e.t = t
		e.reaches("allowed source over IPv4", lan, allowed4, at(nodeLAN4, 18081), "web")
		e.reaches("allowed source over IPv6", lan, allowed6, at(nodeLAN6, 18081), "web")
		e.refused("excluded source over IPv4", lan, neighbour4, at(nodeLAN4, 18081))
		e.refused("excluded source over IPv6", lan, neighbour6, at(nodeLAN6, 18081))
	})

	t.Run("neighbour to a container address", func(t *testing.T) {
		e.t = t
		e.refused("IPv4 address", lan, neighbour4, at(web.V4, 8080))
		e.refused("inbound address", lan, neighbour6, at(web.InboundAddr, 8080))
		e.refused("outbound address", lan, neighbour6, at(web.OutboundAddr, 8080))
		e.refused("source the ip filter allows", lan, allowed6, at(web.InboundAddr, 8080))
		e.refused("DNS of the proxy", lan, neighbour6, at(proxy.InboundAddr, DNSPort))
	})

	t.Run("neighbour with a source inside the container ranges", func(t *testing.T) {
		e.t = t
		if e.datagram(lan, spoofed6, at(web.InboundAddr, 9000)) {
			t.Errorf("a datagram from %s to the inbound address arrived", spoofed6)
		}
		if e.datagram(lan, spoofed4, at(web.V4, 9000)) {
			t.Errorf("a datagram from %s to the IPv4 address arrived", spoofed4)
		}
		if e.datagram(lan, spoofed6, at(nodeLAN6, 19000)) {
			t.Errorf("a datagram from %s to the IPv6 port forward arrived", spoofed6)
		}
		if e.datagram(lan, spoofed4, at(nodeLAN4, 19000)) {
			t.Errorf("a datagram from %s to the IPv4 port forward arrived", spoofed4)
		}
	})

	t.Run("container to container", func(t *testing.T) {
		e.t = t
		local = e.reaches("same space", peerNS, netip.Addr{}, at(web.InboundAddr, 8080), "web")
		e.refused("another space", otherNS, netip.Addr{}, at(web.InboundAddr, 8080))
		e.refused("over IPv4", peerNS, netip.Addr{}, at(web.V4, 8080))
		e.reaches("DNS from another space", otherNS, netip.Addr{}, at(proxy.InboundAddr, DNSPort), "dns")
		e.refused("proxy from another space", otherNS, netip.Addr{}, at(proxy.InboundAddr, 443))
		e.reaches("proxy to a backend", proxyNS, netip.Addr{}, at(web.InboundAddr, 8080), "web")
		e.reaches("port forward of its own node", peerNS, netip.Addr{}, at(nodeLAN6, 18080), "web")
		if err := m.SetPolicyRules(append(remote.Rules, cross)); err != nil {
			t.Fatal(err)
		}
		e.reaches("another space with a policy", otherNS, netip.Addr{}, at(web.InboundAddr, 8080), "web")
		if err := m.SetPolicyRules(remote.Rules); err != nil {
			t.Fatal(err)
		}
		e.refused("another space after the policy is gone", otherNS, netip.Addr{}, at(web.InboundAddr, 8080))
		if err := m.SetPolicyRules(remote.Rules[1:]); err != nil {
			t.Fatal(err)
		}
		e.refused("same space after removing the declaration", peerNS, netip.Addr{}, at(web.InboundAddr, 8080))
		if err := m.SetPolicyRules(remote.Rules); err != nil {
			t.Fatal(err)
		}
	})

	t.Run("node to a container", func(t *testing.T) {
		e.t = t
		e.reaches("inbound address", node, netip.Addr{}, at(web.InboundAddr, 8080), "web")
		e.reaches("IPv4 address", node, netip.Addr{}, at(web.V4, 8080), "web")
	})

	t.Run("container outward", func(t *testing.T) {
		e.t = t
		outward = e.reaches("over IPv4", webNS, netip.Addr{}, at(neighbour4, 7000), "lan")
		if outward != nil && outward.seen != nodeLAN4 {
			t.Errorf("the neighbour sees %s, want the node %s", outward.seen, nodeLAN4)
		}
		if s := e.reaches("over IPv6", webNS, netip.Addr{}, at(neighbour6, 7000), "lan"); s != nil && s.seen != nodeLAN6 {
			t.Errorf("the neighbour sees %s, want the node %s", s.seen, nodeLAN6)
		}
	})

	t.Run("another node over WireGuard", func(t *testing.T) {
		e.t = t
		if s := e.reaches("same space", other, remoteSame6, at(web.InboundAddr, 8080), "web"); s != nil && s.seen != remoteSame6 {
			t.Errorf("the container sees %s, want the remote workload %s", s.seen, remoteSame6)
		}
		e.refused("another space", other, remoteOther6, at(web.InboundAddr, 8080))
		e.reaches("DNS from another space", other, remoteOther6, at(proxy.InboundAddr, DNSPort), "dns")
	})

	t.Run("neighbour with a packet the node does not track", func(t *testing.T) {
		e.t = t
		c, err := NewNftConn()
		if err != nil {
			t.Fatal(err)
		}
		table := c.AddTable(&nftables.Table{Family: nftables.TableFamilyINet, Name: "odtest"})
		chain := c.AddChain(&nftables.Chain{
			Name: "untracked", Table: table, Type: nftables.ChainTypeFilter,
			Hooknum: nftables.ChainHookPrerouting, Priority: nftables.ChainPriorityRaw,
		})
		c.AddRule(&nftables.Rule{Table: table, Chain: chain, Exprs: []expr.Any{
			&expr.Meta{Key: expr.MetaKeyIIFNAME, Register: 1},
			&expr.Cmp{Op: expr.CmpOpEq, Register: 1, Data: ifname("lan0")},
			&expr.Notrack{},
		}})
		if err := c.Flush(); err != nil {
			t.Fatal(err)
		}
		defer func() {
			c.DelTable(table)
			if err := c.Flush(); err != nil {
				t.Fatal(err)
			}
		}()
		if e.datagram(lan, neighbour6, at(web.InboundAddr, 9000)) {
			t.Error("an untracked datagram to the inbound address arrived")
		}
		if e.datagram(lan, neighbour4, at(web.V4, 9000)) {
			t.Error("an untracked datagram to the IPv4 address arrived")
		}
	})

	t.Run("restart of the agent", func(t *testing.T) {
		e.t = t
		remote.Rules = append(remote.Rules, cross)
		if err := m.ApplyRemote(remote); err != nil {
			t.Fatal(err)
		}
		e.reaches("another space with a policy", otherNS, netip.Addr{}, at(web.InboundAddr, 8080), "web")

		restarted := New(prefix, nodeID)
		restarted.SetWGPrivateKey(nodeKey)
		rebuilt := make(chan error, 1)
		go func() { rebuilt <- restarted.ApplyRemote(remote) }()
		for done := false; !done; {
			select {
			case err := <-rebuilt:
				if err != nil {
					t.Fatal(err)
				}
				done = true
			default:
			}
			if s := e.reaches("same space during the first rebuild", peerNS, netip.Addr{}, at(web.InboundAddr, 8080), "web"); s != nil {
				s.conn.Close()
			}
		}

		check := func(stage string) {
			t.Helper()
			e.reaches(stage+": same space", peerNS, netip.Addr{}, at(web.InboundAddr, 8080), "web")
			e.reaches(stage+": another space with a policy", otherNS, netip.Addr{}, at(web.InboundAddr, 8080), "web")
			e.reaches(stage+": DNS from another space", otherNS, netip.Addr{}, at(proxy.InboundAddr, DNSPort), "dns")
			e.reaches(stage+": outward over IPv4", peerNS, netip.Addr{}, at(neighbour4, 7000), "lan")
			e.reaches(stage+": outward over IPv6", peerNS, netip.Addr{}, at(neighbour6, 7000), "lan")
			e.reaches(stage+": another node", other, remoteSame6, at(web.InboundAddr, 8080), "web")
			e.refused(stage+": proxy from another space", otherNS, netip.Addr{}, at(proxy.InboundAddr, 443))
			e.refused(stage+": neighbour to the IPv4 address", lan, neighbour4, at(web.V4, 8080))
			e.refused(stage+": neighbour to the inbound address", lan, neighbour6, at(web.InboundAddr, 8080))
			if e.datagram(lan, spoofed6, at(web.InboundAddr, 9000)) {
				t.Errorf("%s: a datagram from %s to the inbound address arrived", stage, spoofed6)
			}
		}
		check("no container recovered")
		for name, held := range map[string]*testSession{"port forward": forwarded, "container outward": outward, "between two containers": local} {
			if held == nil {
				t.Errorf("%s: no connection is held", name)
			} else if err := held.echo("after the restart"); err != nil {
				t.Errorf("%s: the connection did not survive: %v", name, err)
			}
		}
		recoverNet := func(cn *ContainerNet) {
			t.Helper()
			if _, err := restarted.RecoverContainerNet(cn.ContainerID, cn.DeploymentID, cn.InboundAddr, cn.OutboundAddr); err != nil {
				t.Fatal(err)
			}
		}
		recoverNet(web)
		check("one container recovered")
		recoverNet(peer)
		recoverNet(crossSpace)
		recoverNet(proxy)
		publish(restarted)
		check("every container recovered")
		e.refused("another node, another space", other, remoteOther6, at(web.InboundAddr, 8080))
		e.reaches("port forward over IPv4", lan, neighbour4, at(nodeLAN4, 18080), "web")
		e.reaches("port forward over IPv6", lan, neighbour6, at(nodeLAN6, 18080), "web")
		e.reaches("ingress", lan, neighbour4, at(nodeLAN4, 443), "ingress")
	})
}

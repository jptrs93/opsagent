package netaudit

import (
	"net/netip"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/network"
)

const protoTCP = 6

var (
	targetV4 = netip.MustParseAddr("10.100.0.2")
	targetV6 = netip.MustParseAddr("fd5a:1::2")
)

func hostPortRule(hostPort uint16) network.HostPortRule {
	return network.HostPortRule{
		Protocol:   protoTCP,
		HostPort:   hostPort,
		TargetPort: hostPort,
		TargetV4:   targetV4,
		TargetV6:   targetV6,
	}
}

func kernelWithRules(rules ...network.HostPortRule) KernelState {
	kernel := KernelState{
		TableV4:    true,
		TableV6:    true,
		Masquerade: true,
		DNAT:       map[string]int{},
		Filter:     network.AuditState{}.FilterState().RuleKeys(),
		Elements:   map[string]int{},
		Routes:     map[netip.Addr]int{},
	}
	for key := range expectedDNATKeys(rules) {
		kernel.DNAT[key]++
	}
	return kernel
}

func TestCompareNotInstalled(t *testing.T) {
	diff := Compare(network.AuditState{}, KernelState{})
	if !diff.NotInstalled {
		t.Fatalf("expected NotInstalled, got %+v", diff)
	}
}

func TestCompareInSync(t *testing.T) {
	rule := hostPortRule(443)
	desired := network.AuditState{
		HostPortRules:  []network.HostPortRule{rule},
		WorkloadRoutes: []network.AuditRoute{{Addr: targetV6, LinkIndex: 7}},
	}
	kernel := kernelWithRules(rule)
	kernel.Routes[targetV6] = 7
	if diff := Compare(desired, kernel); !diff.InSync() {
		t.Fatalf("expected in sync, got %+v", diff)
	}
}

func TestExpectedDNATKeysFiltered(t *testing.T) {
	rule := hostPortRule(443)
	rule.Filtered = true
	rule.AllowV4 = []netip.Prefix{
		netip.MustParsePrefix("203.0.113.7/32"),
		netip.MustParsePrefix("198.51.100.0/24"),
	}
	keys := expectedDNATKeys([]network.HostPortRule{rule})
	want := map[string]struct{}{
		"ip prerouting tcp saddr 203.0.113.7/32 dport 443 -> 10.100.0.2:443":  {},
		"ip prerouting tcp saddr 198.51.100.0/24 dport 443 -> 10.100.0.2:443": {},
		"ip output tcp dport 443 -> 10.100.0.2:443":                           {},
		"ip6 output tcp dport 443 -> [fd5a:1::2]:443":                         {},
	}
	if len(keys) != len(want) {
		t.Fatalf("keys = %v, want %v", keys, want)
	}
	for key := range want {
		if _, ok := keys[key]; !ok {
			t.Fatalf("missing key %q in %v", key, keys)
		}
	}
}

func TestExpectedDNATKeysSkipLoopback(t *testing.T) {
	rule := hostPortRule(8080)
	rule.SkipLoopback = true
	keys := expectedDNATKeys([]network.HostPortRule{rule})
	want := []string{
		"ip prerouting tcp daddr != loopback dport 8080 -> 10.100.0.2:8080",
		"ip output tcp daddr != loopback dport 8080 -> 10.100.0.2:8080",
		"ip6 prerouting tcp daddr != loopback dport 8080 -> [fd5a:1::2]:8080",
		"ip6 output tcp daddr != loopback dport 8080 -> [fd5a:1::2]:8080",
	}
	if len(keys) != len(want) {
		t.Fatalf("keys = %v, want %v", keys, want)
	}
	for _, key := range want {
		if _, ok := keys[key]; !ok {
			t.Fatalf("missing key %q in %v", key, keys)
		}
	}
	desired := network.AuditState{HostPortRules: []network.HostPortRule{rule}}
	if diff := Compare(desired, kernelWithRules(rule)); !diff.InSync() {
		t.Fatalf("expected in sync, got %+v", diff)
	}
	diff := Compare(desired, kernelWithRules(hostPortRule(8080)))
	if len(diff.MissingNft) != 4 || len(diff.UnexpectedNft) != 4 {
		t.Fatalf("rules written before the loopback exclusion must diverge, got %+v", diff)
	}
	rule.Dest = []netip.Prefix{netip.MustParsePrefix("203.0.113.10/32")}
	for key := range expectedDNATKeys([]network.HostPortRule{rule}) {
		if strings.Contains(key, "loopback") {
			t.Fatalf("a destination-restricted rule needs no loopback exclusion: %q", key)
		}
	}
}

func TestCompareInSyncFiltered(t *testing.T) {
	rule := hostPortRule(443)
	rule.Filtered = true
	rule.AllowV4 = []netip.Prefix{netip.MustParsePrefix("203.0.113.0/24")}
	rule.AllowV6 = []netip.Prefix{netip.MustParsePrefix("2001:db8::/32")}
	desired := network.AuditState{HostPortRules: []network.HostPortRule{rule}}
	if diff := Compare(desired, kernelWithRules(rule)); !diff.InSync() {
		t.Fatalf("expected in sync, got %+v", diff)
	}
	unfilteredKernel := kernelWithRules(hostPortRule(443))
	diff := Compare(desired, unfilteredKernel)
	if len(diff.MissingNft) != 2 || len(diff.UnexpectedNft) != 2 {
		t.Fatalf("expected filtered prerouting rules to diverge from unfiltered kernel, got %+v", diff)
	}
}

func TestCompareMissingAndUnexpectedNft(t *testing.T) {
	desired := network.AuditState{HostPortRules: []network.HostPortRule{hostPortRule(443)}}
	kernel := kernelWithRules(hostPortRule(8443))
	diff := Compare(desired, kernel)
	if len(diff.MissingNft) != 4 || len(diff.UnexpectedNft) != 4 {
		t.Fatalf("expected 4 missing and 4 unexpected rules, got %+v", diff)
	}
}

func TestCompareDuplicateRuleIsUnexpected(t *testing.T) {
	rule := hostPortRule(443)
	desired := network.AuditState{HostPortRules: []network.HostPortRule{rule}}
	kernel := kernelWithRules(rule)
	for key := range kernel.DNAT {
		kernel.DNAT[key]++
	}
	diff := Compare(desired, kernel)
	if len(diff.MissingNft) != 0 || len(diff.UnexpectedNft) != 4 {
		t.Fatalf("expected 4 duplicate rules flagged unexpected, got %+v", diff)
	}
}

func TestCompareRoutes(t *testing.T) {
	missing := netip.MustParseAddr("fd5a:1::10")
	wrongLink := netip.MustParseAddr("fd5a:1::11")
	unexpected := netip.MustParseAddr("fd5a:1::12")
	desired := network.AuditState{WorkloadRoutes: []network.AuditRoute{
		{Addr: missing, LinkIndex: 3},
		{Addr: wrongLink, LinkIndex: 4},
	}}
	kernel := kernelWithRules()
	kernel.Routes[wrongLink] = 9
	kernel.Routes[unexpected] = 5
	diff := Compare(desired, kernel)
	if len(diff.MissingRoutes) != 1 || len(diff.WrongLinkRoutes) != 1 || len(diff.UnexpectedRoutes) != 1 {
		t.Fatalf("expected one route in each divergence class, got %+v", diff)
	}
}

func filterDesired(t *testing.T) network.AuditState {
	t.Helper()
	prefix, err := network.ParsePrefix([]byte{0xfd, 0x11, 0x22, 0x33, 0x44, 0x55})
	if err != nil {
		t.Fatal(err)
	}
	inbound, err := prefix.InboundAddr(5, 7, 0)
	if err != nil {
		t.Fatal(err)
	}
	outbound, err := prefix.OutboundAddr(5, 7, 0, 12, 1)
	if err != nil {
		t.Fatal(err)
	}
	_, contV4, err := network.V4Pair(7, 0)
	if err != nil {
		t.Fatal(err)
	}
	return network.AuditState{
		Prefix:    prefix,
		HasPrefix: true,
		FilterNets: []*network.ContainerNet{{
			ContainerID:  "c1",
			DeploymentID: 7,
			HostVeth:     "od7s0",
			InboundAddr:  inbound,
			OutboundAddr: outbound,
			V4:           contV4,
		}},
	}
}

func TestCompareFilterInSync(t *testing.T) {
	desired := filterDesired(t)
	kernel := kernelWithRules()
	kernel.Masquerade6 = desired.Prefix.CIDR()
	kernel.Filter = desired.FilterState().RuleKeys()
	kernel.Elements = desired.FilterState().ElementKeys()
	if diff := Compare(desired, kernel); !diff.InSync() {
		t.Fatalf("expected in sync, got %+v", diff)
	}
}

func TestCompareFilterMissingAndUnexpected(t *testing.T) {
	desired := filterDesired(t)
	kernel := kernelWithRules()
	kernel.Filter = desired.FilterState().RuleKeys()
	kernel.Elements = desired.FilterState().ElementKeys()
	dropKey := "ip6 forward iifname @managed iifname . saddr != @src_ok counter drop"
	if _, ok := kernel.Filter[dropKey]; !ok {
		t.Fatalf("expected key %q in %v", dropKey, kernel.Filter)
	}
	delete(kernel.Filter, dropKey)
	kernel.Filter["ip6 wl_dst_7 saddr fd00::/48 accept"] = 1
	diff := Compare(desired, kernel)
	if len(diff.MissingFilter) != 1 || diff.MissingFilter[0] != dropKey {
		t.Fatalf("missing filter = %v, want [%s]", diff.MissingFilter, dropKey)
	}
	if len(diff.UnexpectedFilter) != 1 || diff.UnexpectedFilter[0] != "ip6 wl_dst_7 saddr fd00::/48 accept" {
		t.Fatalf("unexpected filter = %v", diff.UnexpectedFilter)
	}
}

func TestCompareElementsMissingAndUnexpected(t *testing.T) {
	desired := filterDesired(t)
	kernel := kernelWithRules()
	kernel.Filter = desired.FilterState().RuleKeys()
	kernel.Elements = desired.FilterState().ElementKeys()
	managedKey := "ip6 set managed od7s0"
	if _, ok := kernel.Elements[managedKey]; !ok {
		t.Fatalf("expected element %q in %v", managedKey, kernel.Elements)
	}
	delete(kernel.Elements, managedKey)
	kernel.Elements["ip6 set managed od99s0"] = 1
	diff := Compare(desired, kernel)
	if len(diff.MissingElements) != 1 || diff.MissingElements[0] != managedKey {
		t.Fatalf("missing elements = %v, want [%s]", diff.MissingElements, managedKey)
	}
	if len(diff.UnexpectedElements) != 1 || diff.UnexpectedElements[0] != "ip6 set managed od99s0" {
		t.Fatalf("unexpected elements = %v", diff.UnexpectedElements)
	}
}

func TestCompareFilterDesiredWithoutTablesNotInstalledFalse(t *testing.T) {
	desired := filterDesired(t)
	diff := Compare(desired, KernelState{})
	if diff.NotInstalled {
		t.Fatalf("filter attachments desired but tables absent must not report NotInstalled: %+v", diff)
	}
	if len(diff.MissingFilter) == 0 {
		t.Fatalf("expected missing filter rules, got %+v", diff)
	}
}

func TestCompareMissingMasquerade(t *testing.T) {
	kernel := kernelWithRules()
	kernel.Masquerade = false
	if diff := Compare(network.AuditState{}, kernel); !diff.MissingMasquerade {
		t.Fatalf("expected missing masquerade, got %+v", diff)
	}
}

func TestCompareMasquerade6FollowsPrefix(t *testing.T) {
	desired := filterDesired(t)
	kernel := kernelWithRules()
	kernel.Filter = desired.FilterState().RuleKeys()
	kernel.Elements = desired.FilterState().ElementKeys()
	if diff := Compare(desired, kernel); !diff.MissingMasquerade6 {
		t.Fatalf("expected missing ip6 masquerade with prefix known, got %+v", diff)
	}
	kernel.Masquerade6 = netip.MustParsePrefix("fd99::/48")
	if diff := Compare(desired, kernel); !diff.MissingMasquerade6 {
		t.Fatalf("expected ip6 masquerade on the wrong prefix to count as missing, got %+v", diff)
	}
	kernel.Masquerade6 = desired.Prefix.CIDR()
	if diff := Compare(desired, kernel); !diff.InSync() {
		t.Fatalf("expected in sync with ip6 masquerade on the cluster prefix, got %+v", diff)
	}
	noPrefix := network.AuditState{}
	kernel = kernelWithRules()
	if diff := Compare(noPrefix, kernel); diff.MissingMasquerade6 {
		t.Fatalf("ip6 masquerade must not be expected before the prefix is known: %+v", diff)
	}
}

func TestCompareFallbackRouteOnlyExpectedWithWorkloads(t *testing.T) {
	kernel := kernelWithRules()
	noWorkloads := network.AuditState{HasPrefix: true}
	if diff := Compare(noWorkloads, kernel); diff.MissingFallbackRoute {
		t.Fatalf("fallback route must not be expected before any workload exists: %+v", diff)
	}
	withWorkload := network.AuditState{
		HasPrefix:      true,
		WorkloadRoutes: []network.AuditRoute{{Addr: targetV6, LinkIndex: 2}},
	}
	kernel.Routes[targetV6] = 2
	kernel.Masquerade6 = withWorkload.Prefix.CIDR()
	kernel.Filter = withWorkload.FilterState().RuleKeys()
	if diff := Compare(withWorkload, kernel); !diff.MissingFallbackRoute {
		t.Fatalf("expected missing fallback route, got %+v", diff)
	}
	kernel.FallbackRoute = true
	if diff := Compare(withWorkload, kernel); !diff.InSync() {
		t.Fatalf("expected in sync with fallback route present, got %+v", diff)
	}
}

func wgStates(desiredAllowed, kernelAllowed string) (network.AuditState, KernelState) {
	desired := network.AuditState{WG: &network.WGAuditState{
		PublicKey:  "local-key",
		ListenPort: 51833,
		Peers:      []network.WGAuditPeer{{NodeID: 2, PublicKey: "peer-key", AllowedIPs: []netip.Prefix{netip.MustParsePrefix(desiredAllowed)}}},
	}}
	kernel := kernelWithRules()
	kernel.WG = &KernelWGState{
		PublicKey:  "local-key",
		ListenPort: 51833,
		Peers:      map[string]KernelWGPeer{"peer-key": {AllowedIPs: kernelAllowed}},
	}
	return desired, kernel
}

func TestCompareWGInSyncOnKeyPortAndAllowedIPs(t *testing.T) {
	desired, kernel := wgStates("fd5a:1:0:200::/100", "fd5a:1:0:200::/100")
	if d := Compare(desired, kernel); !d.InSync() {
		t.Fatalf("matching WireGuard state reported as diverged: %+v", d)
	}
}

func TestCompareWGReportsAllowedIPsDrift(t *testing.T) {
	desired, kernel := wgStates("fd5a:1:0:200::/100", "fd5a:1:0:300::/100")
	d := Compare(desired, kernel)
	if d.InSync() || len(d.WGPeerDrift) != 1 || !strings.Contains(d.WGPeerDrift[0], "node 2 allowed-ips") {
		t.Fatalf("WGPeerDrift = %v, want one allowed-ips entry for node 2", d.WGPeerDrift)
	}
}

func TestCompareWGReportsPeerMembershipAndDeviceDrift(t *testing.T) {
	desired, kernel := wgStates("fd5a:1:0:200::/100", "fd5a:1:0:200::/100")
	kernel.WG.Peers = map[string]KernelWGPeer{"other-key": {AllowedIPs: "fd5a:1:0:200::/100"}}
	kernel.WG.ListenPort = 51834
	d := Compare(desired, kernel)
	if len(d.MissingWGPeers) != 1 || len(d.UnexpectedWGPeers) != 1 || len(d.WGDeviceDrift) != 1 {
		t.Fatalf("missing=%v unexpected=%v device=%v, want one of each", d.MissingWGPeers, d.UnexpectedWGPeers, d.WGDeviceDrift)
	}
}

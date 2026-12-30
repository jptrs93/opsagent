package network

import (
	"net/netip"
	"slices"
	"testing"
)

func testPrefix(t *testing.T) Prefix {
	t.Helper()
	p, err := ParsePrefix([]byte{0xfd, 0x11, 0x22, 0x33, 0x44, 0x55})
	if err != nil {
		t.Fatal(err)
	}
	return p
}

func testAttachment(t *testing.T, p Prefix, veth string, spaceID, deploymentID, instanceID int32) *ContainerNet {
	t.Helper()
	inbound, err := p.InboundAddr(spaceID, deploymentID, 0)
	if err != nil {
		t.Fatal(err)
	}
	outbound, err := p.OutboundAddr(spaceID, deploymentID, 0, instanceID, 1)
	if err != nil {
		t.Fatal(err)
	}
	_, contV4, err := V4Pair(deploymentID, 0)
	if err != nil {
		t.Fatal(err)
	}
	return &ContainerNet{
		ContainerID:  veth,
		DeploymentID: deploymentID,
		HostVeth:     veth,
		InboundAddr:  inbound,
		OutboundAddr: outbound,
		V4:           contV4,
	}
}

func ruleKeys(family, chain string, rules []FilterRule) []string {
	keys := make([]string, 0, len(rules))
	for _, rule := range rules {
		keys = append(keys, rule.Key(family, chain))
	}
	return keys
}

func TestStaticFilterRuleKeys(t *testing.T) {
	want6 := []string{
		"ip6 forward ct established,related accept",
		"ip6 forward iifname != odwg0 iifname != @managed jump external",
		"ip6 forward oifname @blocked_out counter drop",
		"ip6 forward iifname @managed iifname . saddr != @src_ok counter drop",
		"ip6 forward iifname @build jump build_egress",
		"ip6 forward daddr vmap @dst_dispatch",
	}
	if got := ruleKeys("ip6", "forward", StaticFilterRules6()); !slices.Equal(got, want6) {
		t.Fatalf("v6 static rules = %q, want %q", got, want6)
	}
	want4 := []string{
		"ip forward ct established,related accept",
		"ip forward iifname != @managed jump external",
		"ip forward iifname @managed daddr 10.201.0.0/16 counter drop",
		"ip forward iifname @managed iifname . saddr != @src_ok counter drop",
		"ip forward iifname @build jump build_egress",
	}
	if got := ruleKeys("ip", "forward", StaticFilterRules4()); !slices.Equal(got, want4) {
		t.Fatalf("v4 static rules = %q, want %q", got, want4)
	}
}

func TestExternalJumpComesBeforeTheDeploymentChains(t *testing.T) {
	for _, family := range []struct {
		name  string
		rules []FilterRule
	}{
		{"ip6", StaticFilterRules6()},
		{"ip", StaticFilterRules4()},
	} {
		jump := slices.IndexFunc(family.rules, func(r FilterRule) bool { return r.JumpTarget == NftChainExternal })
		if jump != 1 || !family.rules[0].CtEstablished || family.rules[0].Verdict != FilterVerdictAccept {
			t.Fatalf("%s: the jump to the external chain is rule %d, want it directly after the accept of an established connection", family.name, jump)
		}
		rule := family.rules[jump]
		if rule.IifSet != NftSetManaged || !rule.IifSetInvert {
			t.Fatalf("%s: the jump does not leave out the managed veths: %q", family.name, rule.Key(family.name, NftChainForward))
		}
	}
	jump6 := StaticFilterRules6()[1]
	if jump6.IifName != WGLinkName || !jump6.IifNameInvert {
		t.Fatalf("the ip6 jump does not leave out the WireGuard device: %q", jump6.Key("ip6", NftChainForward))
	}
	if jump4 := StaticFilterRules4()[1]; jump4.IifName != "" {
		t.Fatalf("the ip jump leaves out %s, and no IPv4 packet of the cluster arrives on a device", jump4.IifName)
	}
	dispatch := slices.IndexFunc(StaticFilterRules6(), func(r FilterRule) bool { return r.DaddrVmap == NftMapDstDispatch })
	if dispatch != len(StaticFilterRules6())-1 {
		t.Fatalf("the dispatch to the deployment chains is rule %d, want it last", dispatch)
	}
}

func TestExternalChainsDropBeforeAnyDeploymentExists(t *testing.T) {
	p := testPrefix(t)
	state := RenderFilterState(p, true, netip.Addr{}, nil, nil, nil)
	want6 := []string{
		"ip6 external saddr fd11:2233:4455::/48 counter drop",
		"ip6 external ct status dnat return",
		"ip6 external daddr fd11:2233:4455::/48 counter drop",
	}
	if got := ruleKeys("ip6", state.External6.Name, state.External6.Rules); !slices.Equal(got, want6) {
		t.Fatalf("v6 external rules = %q, want %q", got, want6)
	}
	want4 := []string{
		"ip external saddr 10.201.0.0/16 counter drop",
		"ip external ct status dnat return",
		"ip external daddr 10.201.0.0/16 counter drop",
	}
	if got := ruleKeys("ip", state.External4.Name, state.External4.Rules); !slices.Equal(got, want4) {
		t.Fatalf("v4 external rules = %q, want %q", got, want4)
	}
	keys := state.RuleKeys()
	for _, key := range slices.Concat(want6, want4) {
		if keys[key] != 1 {
			t.Fatalf("the audit expects %q %d times, want once", key, keys[key])
		}
	}

	unknown := RenderFilterState(Prefix{}, false, netip.Addr{}, nil, nil, nil)
	if len(unknown.External6.Rules) != 0 {
		t.Fatalf("v6 external rules without a cluster prefix = %q, want none", ruleKeys("ip6", NftChainExternal, unknown.External6.Rules))
	}
	if got := ruleKeys("ip", unknown.External4.Name, unknown.External4.Rules); !slices.Equal(got, want4) {
		t.Fatalf("v4 external rules without a cluster prefix = %q, want %q", got, want4)
	}
}

// A drop that matched on the connection status would not match a packet
// without a tracked connection, and such a packet would pass.
func TestExternalDropsReadNoConnectionStatus(t *testing.T) {
	p := testPrefix(t)
	state := RenderFilterState(p, true, netip.Addr{}, nil, nil, nil)
	for _, chain := range []struct {
		family     string
		rules      []FilterRule
		containers netip.Prefix
	}{
		{"ip6", state.External6.Rules, p.CIDR()},
		{"ip", state.External4.Rules, V4CIDR},
	} {
		spoofed := slices.IndexFunc(chain.rules, func(r FilterRule) bool { return r.Saddr == chain.containers })
		translated := slices.IndexFunc(chain.rules, func(r FilterRule) bool { return r.CtDNAT })
		direct := slices.IndexFunc(chain.rules, func(r FilterRule) bool { return r.Daddr == chain.containers })
		if spoofed != 0 || translated != 1 || direct != 2 || len(chain.rules) != 3 {
			t.Fatalf("%s: source drop, translated return and destination drop are rules %d, %d and %d of %d", chain.family, spoofed, translated, direct, len(chain.rules))
		}
		if rule := chain.rules[translated]; rule.Verdict != FilterVerdictReturn || rule.Saddr.IsValid() || rule.Daddr.IsValid() {
			t.Fatalf("%s: the translated packet meets %q, want a return to the forward chain", chain.family, rule.Key(chain.family, NftChainExternal))
		}
		for _, i := range []int{spoofed, direct} {
			if rule := chain.rules[i]; rule.Verdict != FilterVerdictDrop || rule.CtDNAT || rule.CtEstablished {
				t.Fatalf("%s: %q is not an unconditional drop", chain.family, rule.Key(chain.family, NftChainExternal))
			}
		}
	}
}

func TestExternalChainsDoNotFollowAttachmentsOrPolicy(t *testing.T) {
	p := testPrefix(t)
	empty := RenderFilterState(p, true, netip.Addr{}, nil, nil, nil)
	nets := []*ContainerNet{
		testAttachment(t, p, "od7s0", 5, 7, 11),
		testAttachment(t, p, "od9s0", 6, 9, 12),
	}
	rules := []PolicyRule{{Source: PolicyPeer{SpaceID: 6, DeploymentID: 9, InstanceID: 12}, Destination: PolicyPeer{SpaceID: 5, DeploymentID: 7}}}
	full := RenderFilterState(p, true, netip.Addr{}, nets, rules, []netip.Addr{netip.MustParseAddr("192.0.2.9")})
	if !slices.Equal(empty.External6.Rules, full.External6.Rules) || !slices.Equal(empty.External4.Rules, full.External4.Rules) {
		t.Fatal("the external chains changed with the attachments, the policy or the peers")
	}
	if len(full.DstChains) != 2 || len(full.Managed6) != 2 || len(full.Managed4) != 2 {
		t.Fatalf("rendered %d deployment chains and %d/%d managed veths, want 2 of each", len(full.DstChains), len(full.Managed6), len(full.Managed4))
	}
}

func TestDeclaredPathsMatchExactlyOnePlacement(t *testing.T) {
	p := testPrefix(t)
	target := testAttachment(t, p, "od7s0", 1, 7, 11)
	permitted, err := p.OutboundAddr(1, 9, 0, 12, 1)
	if err != nil {
		t.Fatal(err)
	}
	replacement, err := p.OutboundAddr(1, 9, 0, 13, 1)
	if err != nil {
		t.Fatal(err)
	}
	rule := PolicyRule{Source: PolicyPeer{SpaceID: 1, DeploymentID: 9, InstanceID: 12}, Destination: PolicyPeer{SpaceID: 1, DeploymentID: 7}}
	for _, tc := range []struct {
		rules   []PolicyRule
		granted bool
	}{{[]PolicyRule{rule}, true}, {nil, false}} {
		state := RenderFilterState(p, true, netip.Addr{}, []*ContainerNet{target}, tc.rules, nil)
		allowed := func(a netip.Addr) bool {
			for _, r := range state.DstChains[0].Rules {
				if r.Saddr.Contains(a) {
					return r.Verdict == FilterVerdictAccept
				}
			}
			t.Fatalf("no filter verdict for %s", a)
			return false
		}
		if allowed(permitted) != tc.granted || allowed(replacement) {
			t.Fatal("placement permission leaked across versions or survived withdrawal")
		}
	}
}

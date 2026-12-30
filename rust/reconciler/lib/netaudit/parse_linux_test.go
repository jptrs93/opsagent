//go:build linux

package netaudit

import (
	"net/netip"
	"testing"

	"github.com/google/nftables/expr"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"golang.org/x/sys/unix"
)

func TestParseFilterRuleExprsRoundTrip(t *testing.T) {
	prefix, err := network.ParsePrefix([]byte{0xfd, 0x11, 0x22, 0x33, 0x44, 0x55})
	if err != nil {
		t.Fatal(err)
	}
	state := network.RenderFilterState(prefix, true, netip.Addr{}, nil, nil, nil)
	rules6 := []network.FilterRule{
		{Saddr: netip.MustParsePrefix("fd11:2233:4455:5::/64"), Verdict: network.FilterVerdictAccept},
		{Saddr: netip.MustParsePrefix("fd11:2233:4455::/48"), Counter: true, Verdict: network.FilterVerdictDrop},
		{Protocol: unix.IPPROTO_UDP, Port: 53, Verdict: network.FilterVerdictAccept},
		{Saddr: netip.MustParsePrefix("fd11:2233:4455:6:0:800::/88"), Protocol: unix.IPPROTO_TCP, Port: 8000, PortEnd: 9000, Verdict: network.FilterVerdictAccept},
		{IifName: "od7s0", Verdict: network.FilterVerdictJump, JumpTarget: "wl_dst_7"},
	}
	rules6 = append(rules6, network.StaticFilterRules6()...)
	rules6 = append(rules6, network.StaticInputRules6()...)
	rules6 = append(rules6, state.External6.Rules...)
	rules4 := append(network.StaticFilterRules4(), network.StaticInputRules4()...)
	rules4 = append(rules4, state.External4.Rules...)
	for _, family := range []struct {
		name  string
		is6   bool
		rules []network.FilterRule
	}{
		{"ip6", true, rules6},
		{"ip", false, rules4},
	} {
		for _, rule := range family.rules {
			parsed, ok := parseFilterRuleExprs(network.FilterExprs(rule, family.is6))
			if !ok {
				t.Fatalf("rule %q is not recognized", rule.Key(family.name, "c"))
			}
			if parsed != rule {
				t.Fatalf("read %q back as %q", rule.Key(family.name, "c"), parsed.Key(family.name, "c"))
			}
		}
	}
}

func TestParseFilterRuleExprsRejectsOtherConnectionMatches(t *testing.T) {
	status := network.FilterExprs(network.FilterRule{CtDNAT: true, Verdict: network.FilterVerdictReturn}, true)
	status[1].(*expr.Bitwise).Mask = []byte{0x10, 0, 0, 0}
	if _, ok := parseFilterRuleExprs(status); ok {
		t.Fatal("a match on another connection status bit is recognized")
	}
	if _, ok := parseFilterRuleExprs([]expr.Any{&expr.Ct{Register: 1, Key: expr.CtKeyMARK}, &expr.Verdict{Kind: expr.VerdictAccept}}); ok {
		t.Fatal("a match on the connection mark is recognized")
	}
}

func TestIsFilterChain(t *testing.T) {
	for _, name := range []string{"forward", "input", "build_egress", "external", "wl_dst_7"} {
		if !isFilterChain(name) {
			t.Fatalf("%s is not read as a filter chain", name)
		}
	}
	for _, name := range []string{"prerouting", "postrouting", "output"} {
		if isFilterChain(name) {
			t.Fatalf("%s is read as a filter chain", name)
		}
	}
}

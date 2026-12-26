package network

import (
	"cmp"
	"fmt"
	"net/netip"
	"slices"
	"strconv"
	"strings"

	"golang.org/x/sys/unix"
)

const (
	SystemSpaceID int32  = 0
	GlobalSpaceID int32  = 1
	DNSPort       uint16 = 53
)

const (
	NftSetManaged       = "managed"
	NftSetSrcOK         = "src_ok"
	NftSetBlockedOut    = "blocked_out"
	NftSetBuild         = "build"
	NftMapDstDispatch   = "dst_dispatch"
	NftChainForward     = "forward"
	NftChainInput       = "input"
	NftChainBuildEgress = "build_egress"
	NftChainExternal    = "external"
)

const CtStatusDNAT uint32 = 1 << 5

// NetproxyDeploymentID is the deployment the proxy of every node attaches
// as. Its addresses are those of deployment <node id> in the system space,
// which holds no deployment (NetproxyAddr).
const NetproxyDeploymentID int32 = 1

// NetproxyAddr is the address of the proxy of a node, and its DNS address.
func NetproxyAddr(prefix Prefix, nodeID int32) (netip.Addr, error) {
	return prefix.InboundAddr(SystemSpaceID, nodeID, 0)
}

// BuildDeploymentID is the reserved system-space identity under which Nix
// build containers attach to the virtual network. It never belongs to a real
// deployment, so its attachments get the egress-only build policy instead of
// a workload destination chain.
const BuildDeploymentID = MaxDeploymentID

// Link-local, loopback, and metadata ranges a build attachment must never
// reach even though they fall outside the cluster prefix.
var (
	buildDenied6 = []netip.Prefix{netip.MustParsePrefix("fe80::/10")}
	buildDenied4 = []netip.Prefix{netip.MustParsePrefix("169.254.0.0/16"), netip.MustParsePrefix("127.0.0.0/8")}
)

type PolicyPeer struct {
	SpaceID      int32
	DeploymentID int32
}

type PortMatch struct {
	Protocol uint8
	Port     uint16
	PortEnd  uint16
}

type PolicyRule struct {
	Source      PolicyPeer
	Destination PolicyPeer
	Ports       []PortMatch
}

type FilterVerdict string

const (
	FilterVerdictAccept FilterVerdict = "accept"
	FilterVerdictDrop   FilterVerdict = "drop"
	FilterVerdictReturn FilterVerdict = "return"
	FilterVerdictJump   FilterVerdict = "jump"
)

type FilterRule struct {
	CtEstablished bool
	CtDNAT        bool
	IifName       string
	IifNameInvert bool
	OifName       string
	IifSet        string
	IifSetInvert  bool
	OifSet        string
	SrcPairSet    string
	SrcPairInvert bool
	DaddrVmap     string
	Saddr         netip.Prefix
	Daddr         netip.Prefix
	Protocol      uint8
	Port          uint16
	PortEnd       uint16
	Counter       bool
	Verdict       FilterVerdict
	JumpTarget    string
}

type FilterChain struct {
	Name  string
	Rules []FilterRule
}

type VethAddr struct {
	Veth string
	Addr netip.Addr
}

type DispatchElem struct {
	Addr  netip.Addr
	Chain string
}

type FilterState struct {
	Managed6     []string
	SrcOK6       []VethAddr
	BlockedOut   []string
	Build6       []string
	Dispatch     []DispatchElem
	DstChains    []FilterChain
	BuildEgress6 FilterChain
	External6    FilterChain
	Managed4     []string
	SrcOK4       []VethAddr
	Build4       []string
	BuildEgress4 FilterChain
	External4    FilterChain
}

func dstChainName(deploymentID int32) string {
	return "wl_dst_" + strconv.Itoa(int(deploymentID))
}

func StaticFilterRules6() []FilterRule {
	return []FilterRule{
		{CtEstablished: true, Verdict: FilterVerdictAccept},
		{IifName: WGLinkName, IifNameInvert: true, IifSet: NftSetManaged, IifSetInvert: true, Verdict: FilterVerdictJump, JumpTarget: NftChainExternal},
		{OifSet: NftSetBlockedOut, Counter: true, Verdict: FilterVerdictDrop},
		{IifSet: NftSetManaged, SrcPairSet: NftSetSrcOK, SrcPairInvert: true, Counter: true, Verdict: FilterVerdictDrop},
		{IifSet: NftSetBuild, Verdict: FilterVerdictJump, JumpTarget: NftChainBuildEgress},
		{DaddrVmap: NftMapDstDispatch},
	}
}

func StaticFilterRules4() []FilterRule {
	return []FilterRule{
		{CtEstablished: true, Verdict: FilterVerdictAccept},
		{IifSet: NftSetManaged, IifSetInvert: true, Verdict: FilterVerdictJump, JumpTarget: NftChainExternal},
		{IifSet: NftSetManaged, Daddr: V4CIDR, Counter: true, Verdict: FilterVerdictDrop},
		{IifSet: NftSetManaged, SrcPairSet: NftSetSrcOK, SrcPairInvert: true, Counter: true, Verdict: FilterVerdictDrop},
		{IifSet: NftSetBuild, Verdict: FilterVerdictJump, JumpTarget: NftChainBuildEgress},
	}
}

// StaticInputRules6 and StaticInputRules4 keep build attachments away from
// every listener on the host itself. Neighbour discovery for the veth gateway
// is the one thing a build needs from the host.
func StaticInputRules6() []FilterRule {
	return []FilterRule{
		{IifSet: NftSetBuild, Protocol: unix.IPPROTO_ICMPV6, Verdict: FilterVerdictAccept},
		{IifSet: NftSetBuild, Counter: true, Verdict: FilterVerdictDrop},
	}
}

func StaticInputRules4() []FilterRule {
	return []FilterRule{
		{IifSet: NftSetBuild, Counter: true, Verdict: FilterVerdictDrop},
	}
}

// buildEgressRules renders the egress-only policy a build attachment is
// subject to before the destination dispatch: DNS to netproxy is accepted,
// then the cluster prefix, link-local and loopback ranges, and every peer
// node's underlay address are dropped. Anything else falls through to the
// forward chain's accept policy.
func buildEgressRules(prefix Prefix, hasPrefix bool, dns netip.Addr, peerUnderlays []netip.Addr, is6 bool) []FilterRule {
	var rules []FilterRule
	if is6 {
		if hasPrefix && dns.IsValid() {
			dnsPrefix := netip.PrefixFrom(dns, 128)
			rules = append(rules,
				FilterRule{Daddr: dnsPrefix, Protocol: unix.IPPROTO_UDP, Port: DNSPort, Verdict: FilterVerdictAccept},
				FilterRule{Daddr: dnsPrefix, Protocol: unix.IPPROTO_TCP, Port: DNSPort, Verdict: FilterVerdictAccept},
			)
		}
		if hasPrefix {
			rules = append(rules, FilterRule{Daddr: prefix.CIDR(), Counter: true, Verdict: FilterVerdictDrop})
		}
		for _, denied := range buildDenied6 {
			rules = append(rules, FilterRule{Daddr: denied, Counter: true, Verdict: FilterVerdictDrop})
		}
	} else {
		for _, denied := range buildDenied4 {
			rules = append(rules, FilterRule{Daddr: denied, Counter: true, Verdict: FilterVerdictDrop})
		}
	}
	peers := slices.Clone(peerUnderlays)
	slices.SortFunc(peers, func(a, b netip.Addr) int { return a.Compare(b) })
	peers = slices.Compact(peers)
	for _, peer := range peers {
		if !peer.IsValid() || peer.Is6() != is6 {
			continue
		}
		rules = append(rules, FilterRule{Daddr: netip.PrefixFrom(peer, peer.BitLen()), Counter: true, Verdict: FilterVerdictDrop})
	}
	return rules
}

// A packet with no tracked connection matches no rule that reads the
// connection status: the translated packet returns and the drop after it is
// unconditional, where a drop on "not translated" would let such a packet pass.
func externalRules(containers netip.Prefix) []FilterRule {
	return []FilterRule{
		{Saddr: containers, Counter: true, Verdict: FilterVerdictDrop},
		{CtDNAT: true, Verdict: FilterVerdictReturn},
		{Daddr: containers, Counter: true, Verdict: FilterVerdictDrop},
	}
}

func isBuildAttachment(cn *ContainerNet) bool {
	return cn.DeploymentID == BuildDeploymentID
}

// RenderFilterState renders the filter of the node. dns is the address of
// the proxy of the node, invalid while it is not known.
func RenderFilterState(prefix Prefix, hasPrefix bool, dns netip.Addr, nets []*ContainerNet, rules []PolicyRule, peerUnderlays []netip.Addr) FilterState {
	attachments := make([]*ContainerNet, 0, len(nets))
	for _, cn := range nets {
		if cn != nil && cn.HostVeth != "" {
			attachments = append(attachments, cn)
		}
	}
	slices.SortFunc(attachments, func(a, b *ContainerNet) int { return strings.Compare(a.HostVeth, b.HostVeth) })

	state := FilterState{
		BuildEgress6: FilterChain{Name: NftChainBuildEgress, Rules: buildEgressRules(prefix, hasPrefix, dns, peerUnderlays, true)},
		BuildEgress4: FilterChain{Name: NftChainBuildEgress, Rules: buildEgressRules(prefix, hasPrefix, dns, peerUnderlays, false)},
		External6:    FilterChain{Name: NftChainExternal},
		External4:    FilterChain{Name: NftChainExternal, Rules: externalRules(V4CIDR)},
	}
	for _, cn := range attachments {
		state.Managed4 = append(state.Managed4, cn.HostVeth)
		if cn.V4.Is4() {
			state.SrcOK4 = append(state.SrcOK4, VethAddr{Veth: cn.HostVeth, Addr: cn.V4})
		}
		if isBuildAttachment(cn) {
			state.Build4 = append(state.Build4, cn.HostVeth)
		}
	}

	if !hasPrefix {
		return state
	}
	state.External6.Rules = externalRules(prefix.CIDR())

	dispatch := map[netip.Addr]string{}
	spaceByDeployment := map[int32]int32{}
	for _, cn := range attachments {
		state.Managed6 = append(state.Managed6, cn.HostVeth)
		decoded, err := prefix.ParseAddr(cn.InboundAddr)
		if err != nil {
			state.BlockedOut = append(state.BlockedOut, cn.HostVeth)
			continue
		}
		state.SrcOK6 = append(state.SrcOK6,
			VethAddr{Veth: cn.HostVeth, Addr: cn.InboundAddr},
			VethAddr{Veth: cn.HostVeth, Addr: cn.OutboundAddr},
		)
		if isBuildAttachment(cn) {
			state.BlockedOut = append(state.BlockedOut, cn.HostVeth)
			state.Build6 = append(state.Build6, cn.HostVeth)
			continue
		}
		chain := dstChainName(cn.DeploymentID)
		dispatch[cn.InboundAddr] = chain
		dispatch[cn.OutboundAddr] = chain
		spaceByDeployment[cn.DeploymentID] = decoded.SpaceID
	}

	addrs := make([]netip.Addr, 0, len(dispatch))
	for addr := range dispatch {
		addrs = append(addrs, addr)
	}
	slices.SortFunc(addrs, func(a, b netip.Addr) int { return a.Compare(b) })
	for _, addr := range addrs {
		state.Dispatch = append(state.Dispatch, DispatchElem{Addr: addr, Chain: dispatch[addr]})
	}

	deployments := make([]int32, 0, len(spaceByDeployment))
	for id := range spaceByDeployment {
		deployments = append(deployments, id)
	}
	slices.Sort(deployments)
	for _, deploymentID := range deployments {
		spaceID := spaceByDeployment[deploymentID]
		chain := FilterChain{Name: dstChainName(deploymentID)}
		if deploymentID == NetproxyDeploymentID {
			chain.Rules = append(chain.Rules,
				FilterRule{Protocol: unix.IPPROTO_UDP, Port: DNSPort, Verdict: FilterVerdictAccept},
				FilterRule{Protocol: unix.IPPROTO_TCP, Port: DNSPort, Verdict: FilterVerdictAccept},
			)
		}
		if spaceID == GlobalSpaceID {
			chain.Rules = append(chain.Rules, FilterRule{Saddr: prefix.CIDR(), Verdict: FilterVerdictAccept})
			state.DstChains = append(state.DstChains, chain)
			continue
		}
		if sameSpace, err := prefix.SpaceCIDR(spaceID); err == nil {
			chain.Rules = append(chain.Rules, FilterRule{Saddr: sameSpace, Verdict: FilterVerdictAccept})
		}
		if spaceID != SystemSpaceID {
			if system, err := prefix.SpaceCIDR(SystemSpaceID); err == nil {
				chain.Rules = append(chain.Rules, FilterRule{Saddr: system, Verdict: FilterVerdictAccept})
			}
		}
		chain.Rules = append(chain.Rules, overrideFilterRules(prefix, deploymentID, spaceID, rules)...)
		chain.Rules = append(chain.Rules, FilterRule{Saddr: prefix.CIDR(), Counter: true, Verdict: FilterVerdictDrop})
		state.DstChains = append(state.DstChains, chain)
	}
	return state
}

func overrideFilterRules(prefix Prefix, deploymentID, spaceID int32, rules []PolicyRule) []FilterRule {
	var out []FilterRule
	for _, rule := range rules {
		if rule.Destination.SpaceID != spaceID {
			continue
		}
		if rule.Destination.DeploymentID != 0 && rule.Destination.DeploymentID != deploymentID {
			continue
		}
		var source netip.Prefix
		var err error
		if rule.Source.DeploymentID == 0 {
			source, err = prefix.SpaceCIDR(rule.Source.SpaceID)
		} else {
			source, err = prefix.DeploymentCIDR(rule.Source.SpaceID, rule.Source.DeploymentID)
		}
		if err != nil {
			continue
		}
		if len(rule.Ports) == 0 {
			out = append(out, FilterRule{Saddr: source, Verdict: FilterVerdictAccept})
			continue
		}
		for _, port := range rule.Ports {
			out = append(out, FilterRule{Saddr: source, Protocol: port.Protocol, Port: port.Port, PortEnd: port.PortEnd, Verdict: FilterVerdictAccept})
		}
	}
	slices.SortFunc(out, func(a, b FilterRule) int {
		if c := strings.Compare(a.Saddr.String(), b.Saddr.String()); c != 0 {
			return c
		}
		if c := cmp.Compare(a.Protocol, b.Protocol); c != 0 {
			return c
		}
		if c := cmp.Compare(a.Port, b.Port); c != 0 {
			return c
		}
		return cmp.Compare(a.PortEnd, b.PortEnd)
	})
	return slices.CompactFunc(out, func(a, b FilterRule) bool { return a == b })
}

func filterProtoName(proto uint8) string {
	switch proto {
	case unix.IPPROTO_TCP:
		return "tcp"
	case unix.IPPROTO_UDP:
		return "udp"
	}
	return strconv.Itoa(int(proto))
}

func (r FilterRule) Key(family, chain string) string {
	parts := []string{family, chain}
	if r.CtEstablished {
		parts = append(parts, "ct established,related")
	}
	if r.CtDNAT {
		parts = append(parts, "ct status dnat")
	}
	if r.IifName != "" {
		if r.IifNameInvert {
			parts = append(parts, "iifname != "+r.IifName)
		} else {
			parts = append(parts, "iifname "+r.IifName)
		}
	}
	if r.IifSet != "" {
		if r.IifSetInvert {
			parts = append(parts, "iifname != @"+r.IifSet)
		} else {
			parts = append(parts, "iifname @"+r.IifSet)
		}
	}
	if r.OifName != "" {
		parts = append(parts, "oifname "+r.OifName)
	}
	if r.OifSet != "" {
		parts = append(parts, "oifname @"+r.OifSet)
	}
	if r.SrcPairSet != "" {
		if r.SrcPairInvert {
			parts = append(parts, "iifname . saddr != @"+r.SrcPairSet)
		} else {
			parts = append(parts, "iifname . saddr @"+r.SrcPairSet)
		}
	}
	if r.Saddr.IsValid() {
		parts = append(parts, "saddr "+r.Saddr.String())
	}
	if r.Daddr.IsValid() {
		parts = append(parts, "daddr "+r.Daddr.String())
	}
	if r.DaddrVmap != "" {
		parts = append(parts, "daddr vmap @"+r.DaddrVmap)
	}
	if r.Protocol != 0 {
		if r.Port != 0 {
			if r.PortEnd != 0 {
				parts = append(parts, fmt.Sprintf("%s dport %d-%d", filterProtoName(r.Protocol), r.Port, r.PortEnd))
			} else {
				parts = append(parts, fmt.Sprintf("%s dport %d", filterProtoName(r.Protocol), r.Port))
			}
		} else {
			parts = append(parts, filterProtoName(r.Protocol))
		}
	}
	if r.Counter {
		parts = append(parts, "counter")
	}
	switch {
	case r.Verdict == FilterVerdictJump:
		parts = append(parts, "jump "+r.JumpTarget)
	case r.Verdict != "":
		parts = append(parts, string(r.Verdict))
	}
	return strings.Join(parts, " ")
}

func ManagedElementKey(family, veth string) string {
	return family + " set " + NftSetManaged + " " + veth
}

func SrcOKElementKey(family, veth string, addr netip.Addr) string {
	return family + " set " + NftSetSrcOK + " " + veth + " . " + addr.String()
}

func BlockedOutElementKey(veth string) string {
	return "ip6 set " + NftSetBlockedOut + " " + veth
}

func BuildElementKey(family, veth string) string {
	return family + " set " + NftSetBuild + " " + veth
}

func DispatchElementKey(addr netip.Addr, chain string) string {
	return "ip6 map " + NftMapDstDispatch + " " + addr.String() + " : jump " + chain
}

func (s FilterState) RuleKeys() map[string]int {
	keys := map[string]int{}
	for _, rule := range StaticFilterRules6() {
		keys[rule.Key("ip6", NftChainForward)]++
	}
	for _, rule := range StaticFilterRules4() {
		keys[rule.Key("ip", NftChainForward)]++
	}
	for _, rule := range StaticInputRules6() {
		keys[rule.Key("ip6", NftChainInput)]++
	}
	for _, rule := range StaticInputRules4() {
		keys[rule.Key("ip", NftChainInput)]++
	}
	for _, chain := range s.DstChains {
		for _, rule := range chain.Rules {
			keys[rule.Key("ip6", chain.Name)]++
		}
	}
	for _, rule := range s.BuildEgress6.Rules {
		keys[rule.Key("ip6", s.BuildEgress6.Name)]++
	}
	for _, rule := range s.BuildEgress4.Rules {
		keys[rule.Key("ip", s.BuildEgress4.Name)]++
	}
	for _, rule := range s.External6.Rules {
		keys[rule.Key("ip6", s.External6.Name)]++
	}
	for _, rule := range s.External4.Rules {
		keys[rule.Key("ip", s.External4.Name)]++
	}
	return keys
}

func (s FilterState) ElementKeys() map[string]int {
	keys := map[string]int{}
	for _, veth := range s.Managed6 {
		keys[ManagedElementKey("ip6", veth)]++
	}
	for _, pair := range s.SrcOK6 {
		keys[SrcOKElementKey("ip6", pair.Veth, pair.Addr)]++
	}
	for _, veth := range s.BlockedOut {
		keys[BlockedOutElementKey(veth)]++
	}
	for _, veth := range s.Build6 {
		keys[BuildElementKey("ip6", veth)]++
	}
	for _, veth := range s.Build4 {
		keys[BuildElementKey("ip", veth)]++
	}
	for _, elem := range s.Dispatch {
		keys[DispatchElementKey(elem.Addr, elem.Chain)]++
	}
	for _, veth := range s.Managed4 {
		keys[ManagedElementKey("ip", veth)]++
	}
	for _, pair := range s.SrcOK4 {
		keys[SrcOKElementKey("ip", pair.Veth, pair.Addr)]++
	}
	return keys
}

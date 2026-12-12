package network

import (
	"context"
	"fmt"
	"log/slog"
	"net/netip"
	"slices"
	"sync"
	"sync/atomic"
	"time"

	"github.com/jptrs93/goutil/logu"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

// Manager is the machine-local networking reconciler: it owns per-container
// netns/veth/route state and the machine's nftables ruleset (egress
// masquerade for both families and port-forwarding DNAT). It runs in-process
// in the agent; the network data plane itself is the kernel, so manager
// availability is irrelevant to existing traffic. All operations are
// full-state and idempotent.
//
// Default is the process-wide instance, wired by the bootstrap.
var Default = New(Prefix{}, 0)

func New(prefix Prefix, nodeID int32) *Manager {
	return &Manager{
		ctx:           logu.AddTag(context.Background(), "Network"),
		prefix:        prefix,
		hasPrefix:     !prefix.IsZero(),
		nodeID:        nodeID,
		containerNets: map[string]*ContainerNet{},
		filterNets:    map[string]*ContainerNet{},
		hostPorts:     map[int32]hostPortsEntry{},
		current:       map[int32]*ContainerNet{},
	}
}

func SetDefault(manager *Manager) {
	Default = manager
}

type Manager struct {
	// ctx is the component root logging context, tagged at construction.
	ctx         context.Context
	mu          sync.Mutex
	containerMu sync.Mutex
	prefix      Prefix
	hasPrefix   bool
	// containerNets tracks networks created or recovered by this process. It is
	// guarded by containerMu and lets stale cleanup preserve concurrent runners.
	containerNets map[string]*ContainerNet

	filterNets map[string]*ContainerNet

	policyRules []PolicyRule

	// peerUnderlays are the remote nodes' underlay addresses from the last
	// applied topology; build attachments may not reach them. Guarded by mu.
	peerUnderlays []netip.Addr

	// buildSeq distinguishes the outbound addresses of concurrent build
	// attachments, which share the reserved build identity.
	buildSeq atomic.Uint32

	// nodeID is the node of this machine, which the address of its proxy
	// derives from. 0 until the first snapshot.
	nodeID int32

	// hostPorts is the desired DNAT state per deployment; the nftables table is
	// rebuilt from this map on every change.
	hostPorts map[int32]hostPortsEntry

	// netproxyPublish is the (host address, port) set the primary evaluated for
	// this node's ingress routes. It is forwarded to the current netproxy
	// container separately from the immutable netproxy deployment spec.
	netproxyPublish []IngressPublish

	// current tracks which container currently receives each deployment's stable
	// route after publication or promotion.
	current map[int32]*ContainerNet

	// baseDone latches EnsureBase success only; a failed attempt is retried on
	// the next call rather than cached for the process lifetime.
	baseMu   sync.Mutex
	baseDone bool

	// retryPending dedupes scheduled reconcile retries. Guarded by mu.
	retryPending bool

	nftSkeletonReady bool
	nftNatHash       uint64
	nftDstChains     map[string]uint64
	nftEgressHash    [2]uint64

	// wgPrivateKey is the node-local transport key loaded at boot; nil until
	// SetWGPrivateKey. Guarded by mu.
	wgPrivateKey *wgtypes.Key

	// wgDesired is the WireGuard state of the last successfully reconciled
	// topology, kept for netaudit. Guarded by mu.
	wgDesired *WGAuditState

	// wgEndpoints is the underlay endpoint the last successfully reconciled
	// topology wanted for each peer, by public key. Nil until the first
	// reconcile after a start of the agent. Guarded by mu.
	wgEndpoints map[wgtypes.Key]netip.AddrPort
}

const reconcileRetryDelay = 5 * time.Second

// scheduleReconcileRetryLocked arranges a background rebuild after a failed
// one. Two failure modes require it: a rejected batch following a
// desired-state removal (the removal is authoritative and cannot be rolled
// back, so the kernel keeps publishing stale rules until a rebuild succeeds),
// and a batch the kernel actually committed although Flush reported an error
// (netlink ack loss), which leaves the kernel out of sync with the rolled-back
// desired state. Rebuilding from desired state converges both. Caller holds
// m.mu.
func (m *Manager) scheduleReconcileRetryLocked() {
	if m.retryPending {
		return
	}
	m.retryPending = true
	time.AfterFunc(reconcileRetryDelay, func() {
		m.mu.Lock()
		defer m.mu.Unlock()
		m.retryPending = false
		if err := m.reconcileNft(); err != nil {
			slog.WarnContext(m.ctx, "retrying nftables rebuild failed", "err", err)
			m.scheduleReconcileRetryLocked()
		}
	})
}

// HostPortRule publishes one container port on the machine's host interfaces.
// IPv4 traffic DNATs to the container's machine-local v4; IPv6 traffic DNATs
// to the stable inbound address I. An empty Dest publishes on every local
// address; otherwise only traffic addressed to one of the Dest prefixes is
// forwarded, per address family. SkipLoopback keeps an unrestricted rule off
// loopback destinations.
type HostPortRule struct {
	Protocol     uint8
	HostPort     uint16
	TargetPort   uint16
	TargetV6     netip.Addr
	TargetV4     netip.Addr
	Filtered     bool
	AllowV4      []netip.Prefix
	AllowV6      []netip.Prefix
	Dest         []netip.Prefix
	SkipLoopback bool
}

var (
	LoopbackV4 = netip.MustParsePrefix("127.0.0.0/8")
	LoopbackV6 = netip.MustParsePrefix("::1/128")
)

// DestFor returns the destination prefixes of one family. restricted reports
// whether the rule names destinations at all; a restricted rule with no
// prefixes of the family publishes nothing on that family.
func (r HostPortRule) DestFor(is6 bool) (dests []netip.Prefix, restricted bool) {
	if len(r.Dest) == 0 {
		return nil, false
	}
	for _, dest := range r.Dest {
		if dest.Addr().Is6() == is6 {
			dests = append(dests, dest)
		}
	}
	return dests, true
}

// IngressPublish is one (host address, TCP port) the node forwards to its
// netproxy. A zero Address publishes on every local address.
type IngressPublish struct {
	Address netip.Addr
	Port    uint16
}

// ContainerNet describes the netns wiring of one running container.
type ContainerNet struct {
	ContainerID  string
	DeploymentID int32
	NetnsPath    string // bind-mount path for the OCI spec network namespace
	HostVeth     string // host-side veth name
	// HostVethIndex rejects a reused interface name during teardown.
	HostVethIndex int
	// InboundAddr is stable for the instance and routed only to the current run.
	InboundAddr netip.Addr
	// OutboundAddr is preferred and routed for this network namespace's lifetime.
	OutboundAddr netip.Addr
	V4           netip.Addr // container-side machine-local v4
	HostV4       netip.Addr
	Slot         int
}

func (m *Manager) outboundAddressInUse(deploymentID int32, containerID string, addr netip.Addr) bool {
	for _, cn := range m.containerNets {
		if cn.DeploymentID == deploymentID && cn.ContainerID != containerID && cn.OutboundAddr == addr {
			return true
		}
	}
	return false
}

func validateContainerAddressIdentity(prefix Prefix, deploymentID int32, inboundAddr, outboundAddr netip.Addr) error {
	outbound, err := prefix.ParseAddr(outboundAddr)
	if err != nil {
		return fmt.Errorf("invalid outbound address %v: %w", outboundAddr, err)
	}
	if !outbound.IsOutbound() {
		return fmt.Errorf("outbound address %v uses the inbound address form", outboundAddr)
	}
	inbound, err := prefix.ParseAddr(inboundAddr)
	if err != nil {
		return fmt.Errorf("invalid inbound address %v: %w", inboundAddr, err)
	}
	if !inbound.IsInbound() {
		return fmt.Errorf("inbound address %v uses the outbound address form", inboundAddr)
	}
	if outbound.SpaceID != inbound.SpaceID || outbound.DeploymentID != inbound.DeploymentID || outbound.Ordinal != inbound.Ordinal || inbound.DeploymentID != deploymentID {
		return fmt.Errorf("container inbound and outbound identities do not match deployment %d", deploymentID)
	}
	return nil
}

// DefaultWGListenPort is the cluster-wide WireGuard UDP listen port stamped
// into the network map. Deliberately not the stock 51820, so a host already
// running its own WireGuard does not collide with the managed device.
const DefaultWGListenPort uint16 = 51833

// WGLinkName is the managed WireGuard device carrying cross-node traffic.
const WGLinkName = "odwg0"

// SetWGPrivateKey installs the node-local WireGuard private key loaded at
// boot. The key never appears in the network map; the map only carries each
// node's registered public key, and the reconciler pairs that with this
// identity to configure the device.
func (m *Manager) SetWGPrivateKey(key wgtypes.Key) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.wgPrivateKey = &key
}

func (m *Manager) wgPrivateKeyValue() (wgtypes.Key, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.wgPrivateKey == nil {
		return wgtypes.Key{}, false
	}
	return *m.wgPrivateKey, true
}

// Peer describes the WireGuard pairing to one remote cluster node: the
// underlay endpoint plus the remote's registered public key and listen port
// from the network map. Every member node is keyed, so a peer without a key
// is a map rendering bug, not a transport downgrade.
type Peer struct {
	NodeID   int32
	Endpoint netip.Addr
	WGKey    string // base64 public key
	WGPort   uint16
}

// RemoteRoute selects a peer for one routed logical prefix: either a whole
// instance (/100) or a whole placement (/120).
type RemoteRoute struct {
	Prefix netip.Prefix
	NodeID int32
}

// Topology is the complete remote dataplane state derived from a network-map
// snapshot. Local workload routes remain owned by container lifecycle methods.
type Topology struct {
	Prefix      Prefix
	LocalNodeID int32
	LocalWGPort uint16
	Peers       []Peer
	Routes      []RemoteRoute
}

type retainedContainerNets struct {
	containerIDs map[string]struct{}
	hostVeths    map[string]struct{}
}

func newRetainedContainerNets(nets []*ContainerNet) retainedContainerNets {
	retained := retainedContainerNets{
		containerIDs: make(map[string]struct{}, len(nets)),
		hostVeths:    make(map[string]struct{}, len(nets)),
	}
	for _, cn := range nets {
		if cn == nil {
			continue
		}
		retained.containerIDs[cn.ContainerID] = struct{}{}
		retained.hostVeths[cn.HostVeth] = struct{}{}
	}
	return retained
}

func (m *Manager) retainedContainerNetsForDeployment(deploymentID int32) retainedContainerNets {
	var tracked []*ContainerNet
	for _, cn := range m.containerNets {
		if cn.DeploymentID == deploymentID {
			tracked = append(tracked, cn)
		}
	}
	return newRetainedContainerNets(tracked)
}

// keep retains a container this process does not track. hostVeth is empty when
// the container has no network namespace to find it through.
func (r retainedContainerNets) keep(containerID, hostVeth string) {
	r.containerIDs[containerID] = struct{}{}
	if hostVeth != "" {
		r.hostVeths[hostVeth] = struct{}{}
	}
}

func (r retainedContainerNets) keepsContainer(containerID string) bool {
	_, ok := r.containerIDs[containerID]
	return ok
}

func (r retainedContainerNets) keepsHostVeth(hostVeth string) bool {
	_, ok := r.hostVeths[hostVeth]
	return ok
}

func vethPeerIndexesMatch(hostIndex, hostPeerIndex, containerIndex, containerPeerIndex int) bool {
	// IFLA_LINK is exposed as ParentIndex. For veths it contains the peer's
	// ifindex, including when the peer is in another network namespace.
	return hostIndex > 0 && containerIndex > 0 &&
		hostPeerIndex == containerIndex && containerPeerIndex == hostIndex
}

// SetPrefix installs the cluster ULA prefix (from primary config locally, or
// from the cluster stream on secondaries). The IPv6 egress masquerade rule is
// keyed on the prefix, so an already-installed ruleset is rebuilt when the
// prefix arrives after the base ruleset (secondaries learn it from the first
// accepted map).
func (m *Manager) SetPrefix(p Prefix) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.prefix == p {
		return
	}
	m.prefix = p
	m.hasPrefix = !p.IsZero()
	if !m.nftSkeletonReady {
		return
	}
	if err := m.reconcileNft(); err != nil {
		slog.WarnContext(m.ctx, "rebuilding nftables for cluster prefix failed", "err", err)
		m.scheduleReconcileRetryLocked()
	}
}

func (m *Manager) PrefixValue() (Prefix, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.prefix, m.hasPrefix
}

// SetNodeID records the node of this machine. The address of its proxy, the
// machine-local DNS address, derives from it.
func (m *Manager) SetNodeID(id int32) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.nodeID = id
}

// addressDeployment is the deployment the addresses of a container of
// deploymentID encode: the node for the proxy, which is keyed as deployment
// NetproxyDeploymentID, and the deployment itself otherwise.
func (m *Manager) addressDeployment(deploymentID int32) int32 {
	if deploymentID == NetproxyDeploymentID {
		return m.NodeID()
	}
	return deploymentID
}

// NodeID is the node of this machine, 0 until it is known.
func (m *Manager) NodeID() int32 {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.nodeID
}

// DNSAddr returns the machine-local netproxy DNS address, and whether both the
// prefix and the node are known yet.
func (m *Manager) DNSAddr() (netip.Addr, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.dnsAddrLocked()
}

func (m *Manager) dnsAddrLocked() (netip.Addr, bool) {
	if !m.hasPrefix || m.nodeID == 0 {
		return netip.Addr{}, false
	}
	addr, err := NetproxyAddr(m.prefix, m.nodeID)
	return addr, err == nil
}

func (m *Manager) syncFilterNets() error {
	nets := make(map[string]*ContainerNet, len(m.containerNets))
	for id, cn := range m.containerNets {
		nets[id] = cn
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	previous := m.filterNets
	m.filterNets = nets
	if err := m.reconcileNft(); err != nil {
		m.filterNets = previous
		m.scheduleReconcileRetryLocked()
		return err
	}
	return nil
}

func (m *Manager) filterNetList() []*ContainerNet {
	nets := make([]*ContainerNet, 0, len(m.filterNets))
	for _, cn := range m.filterNets {
		nets = append(nets, cn)
	}
	return nets
}

func (m *Manager) SetPolicyRules(rules []PolicyRule) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	previous := m.policyRules
	m.policyRules = rules
	if err := m.reconcileNft(); err != nil {
		m.policyRules = previous
		m.scheduleReconcileRetryLocked()
		return err
	}
	return nil
}

// SetPeerUnderlays records the remote nodes' underlay addresses so the build
// egress policy can deny them, rebuilding the ruleset when the set changes.
func (m *Manager) SetPeerUnderlays(addrs []netip.Addr) error {
	peers := slices.Clone(addrs)
	slices.SortFunc(peers, func(a, b netip.Addr) int { return a.Compare(b) })
	peers = slices.Compact(peers)
	m.mu.Lock()
	defer m.mu.Unlock()
	if slices.Equal(peers, m.peerUnderlays) {
		return nil
	}
	previous := m.peerUnderlays
	m.peerUnderlays = peers
	if !m.nftSkeletonReady {
		return nil
	}
	if err := m.reconcileNft(); err != nil {
		m.peerUnderlays = previous
		m.scheduleReconcileRetryLocked()
		return err
	}
	return nil
}

// BuildContainerID names the netns of one build attachment. The deployment
// segment is the reserved build identity, so stale build namespaces are
// swept by CleanupContainerNets like any deployment's.
func BuildContainerID(buildID string) string {
	return fmt.Sprintf("opendeploy-%d-%s", BuildDeploymentID, buildID)
}

// BuildNetSpec derives the reserved system-space identity for one build
// attachment. Every build shares the inbound address, which is never routed;
// the outbound address differs per build.
func (m *Manager) BuildNetSpec(buildID string) (ContainerNetSpec, error) {
	prefix, ok := m.PrefixValue()
	if !ok {
		return ContainerNetSpec{}, fmt.Errorf("cluster prefix is not known")
	}
	inbound, err := prefix.InboundAddr(SystemSpaceID, BuildDeploymentID, 0)
	if err != nil {
		return ContainerNetSpec{}, err
	}
	seq := int32(m.buildSeq.Add(1)%uint32(MaxPlacementSlot)) + 1
	outbound, err := prefix.OutboundAddr(SystemSpaceID, BuildDeploymentID, 0, seq, 1)
	if err != nil {
		return ContainerNetSpec{}, err
	}
	return ContainerNetSpec{
		ContainerID:  BuildContainerID(buildID),
		DeploymentID: BuildDeploymentID,
		InboundAddr:  inbound,
		OutboundAddr: outbound,
	}, nil
}

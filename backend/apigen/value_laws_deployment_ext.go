package apigen

import (
	"net/netip"
	"path"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"unicode/utf8"
)

// The value laws of a deployment and of the types it holds.

const (
	readinessSockPathEnvKey  = "OPENDEPLOY_READINESS_SOCK_PATH"
	defaultIngressHostPort   = 443
	netproxyDNSHostPort      = 53
	httpsRedirectHostPort    = 80
	maxIssuedTLSExtraNames   = 16
	maxIssuedNameLength      = 253
	minMemoryBytes           = 4 << 20
	flakeFileName            = "flake.nix"
	localFlakeSelectorPrefix = ".#"
)

var fullCommitHash = regexp.MustCompile(`^[0-9a-fA-F]{40}$`)

// protectedHostPaths is the paths of a node that no host mount of a user
// names, is under, or is a parent of.
var protectedHostPaths = []string{
	"/boot",
	"/dev",
	"/etc",
	"/proc",
	"/root",
	"/run",
	"/sys",
	"/var/run",
	"/var/lib/containerd",
	"/var/lib/docker",
	"/var/lib/opendeploy",
	"/var/lib/opendeploy-assets",
	"/var/lib/opendeploy-build-logs",
	"/var/lib/opendeploy-containerd",
	"/var/lib/opendeploy-log-archive",
	"/var/lib/opendeploy-metrics",
	"/var/lib/opendeploy-releases",
	"/var/lib/opendeploy-run-logs",
	"/var/lib/opendeploy-volumes",
}

func cleanAbsolutePath(p string) bool {
	return trimmed(p) && path.IsAbs(p) && path.Clean(p) == p && p != "/"
}

func pathEqualOrUnder(p, root string) bool {
	return p == root || strings.HasPrefix(p, root+"/")
}

func protectedHostPath(host string) bool {
	host = path.Clean(host)
	if host == "/" {
		return true
	}
	for _, root := range protectedHostPaths {
		if pathEqualOrUnder(host, root) || pathEqualOrUnder(root, host) {
			return true
		}
	}
	return false
}

func cleanFlakePath(flake string) bool {
	if flake == "" || !trimmed(flake) || path.Clean(flake) != flake {
		return false
	}
	if flake == "." || path.IsAbs(flake) || flake == ".." || strings.HasPrefix(flake, "../") {
		return false
	}
	return !strings.ContainsAny(flake, "\x00\n\r") && path.Base(flake) == flakeFileName
}

func normalHTTPSPathPrefix(prefix string) bool {
	if prefix == "/" {
		return true
	}
	if !trimmed(prefix) || !strings.HasPrefix(prefix, "/") || strings.ContainsAny(prefix, "?#\\ \t") {
		return false
	}
	if strings.HasSuffix(prefix, "/") || path.Clean(prefix) != prefix {
		return false
	}
	for _, r := range prefix {
		if r <= 0x20 || r == 0x7f {
			return false
		}
	}
	return true
}

func lawEnvKey(c *ValueCheck, at At, s string) {
	if s == "" {
		c.law(LawEnvKeyNotEmpty, at)
	}
	if !trimmed(s) {
		c.law(LawEnvKeyTrimmed, at)
	}
}

func lawContainerPath(c *ValueCheck, at At, s string) {
	if !cleanAbsolutePath(s) {
		c.law(LawContainerPathCleanAbsolute, at)
	}
}

func lawHostPath(c *ValueCheck, at At, s string) {
	if !cleanAbsolutePath(s) {
		c.law(LawHostPathCleanAbsolute, at)
	}
}

func lawIssuedName(c *ValueCheck, at At, s string) {
	if s == "" {
		c.law(LawIssuedNameNotEmpty, at)
	}
	if utf8.RuneCountInString(s) > maxIssuedNameLength {
		c.law(LawIssuedNameMaxLength, at)
	}
	if !trimmed(s) || strings.ContainsAny(s, " \t\n,*") {
		c.law(LawIssuedNamePlain, at)
	}
}

// checkValue checks a prefix of either family and returns it, or the zero
// prefix when it is not of its type or longer than its family allows. at is
// the place of the union.
func (p *IpPrefix) checkValue(c *ValueCheck, at At) netip.Prefix {
	switch {
	case p.Value.Ipv4 != nil && p.Value.Ipv6 == nil:
		return p.Value.Ipv4.checkValue(c, at.Alt(1))
	case p.Value.Ipv6 != nil && p.Value.Ipv4 == nil:
		return p.Value.Ipv6.checkValue(c, at.Alt(2))
	}
	c.notOfType(at)
	return netip.Prefix{}
}

func (p *IPv4Prefix) checkValue(c *ValueCheck, at At) netip.Prefix {
	if len(p.Address.Octets) != 4 {
		c.notOfType(at.F(1).F(1))
		return netip.Prefix{}
	}
	if p.PrefixLength > 32 {
		c.law(LawIPv4PrefixPrefixLengthMax, at.F(2))
		return netip.Prefix{}
	}
	addr, _ := netip.AddrFromSlice(p.Address.Octets)
	prefix := netip.PrefixFrom(addr, int(p.PrefixLength))
	if prefix.Masked() != prefix {
		c.law(LawIPv4PrefixNoHostBits, at.F(1))
	}
	return prefix.Masked()
}

func (p *IPv6Prefix) checkValue(c *ValueCheck, at At) netip.Prefix {
	if len(p.Address.Octets) != 16 {
		c.notOfType(at.F(1).F(1))
		return netip.Prefix{}
	}
	if p.PrefixLength > 128 {
		c.law(LawIPv6PrefixPrefixLengthMax, at.F(2))
		return netip.Prefix{}
	}
	addr, _ := netip.AddrFromSlice(p.Address.Octets)
	if addr.Is4In6() {
		c.law(LawIPv6PrefixNotIpv4Mapped, at.F(1))
	}
	prefix := netip.PrefixFrom(addr, int(p.PrefixLength))
	if prefix.Masked() != prefix {
		c.law(LawIPv6PrefixNoHostBits, at.F(1))
	}
	return prefix.Masked()
}

// repeated is the positions of the keys that are in the list more than
// once. A key that ok refuses is left out.
func repeated[K comparable](n int, key func(i int) (K, bool)) []int {
	first := map[K]int{}
	listed := map[int]bool{}
	var out []int
	for i := range n {
		k, ok := key(i)
		if !ok {
			continue
		}
		j, seen := first[k]
		if !seen {
			first[k] = i
			continue
		}
		if !listed[j] {
			listed[j] = true
			out = append(out, j)
		}
		out = append(out, i)
	}
	slices.Sort(out)
	return out
}

func places(at At, positions []int) []At {
	out := make([]At, len(positions))
	for i, p := range positions {
		out[i] = at.I(p)
	}
	return out
}

func (d *Deployment) checkValue(c *ValueCheck, at At) {
	lawNonEmptyString(c, at.F(2), d.Name)
	if d.SpaceID == 0 {
		c.law(LawDeploymentNotInSpaceZero, at.F(3))
	}
	spec, scheduling := at.F(4), at.F(5)

	var ownNode uint64
	placement := d.Scheduling.Placement.Value.DedicatedNodes
	if placement == nil {
		c.notOfType(scheduling.F(2))
	} else {
		if len(placement.Nodes) != 1 {
			c.law(LawDedicatedNodesSchedulingExactlyOneNode, scheduling.F(2).Alt(1).F(1))
		} else {
			ownNode = placement.Nodes[0]
		}
	}

	container := d.Spec.Workload.Value.Container
	if container == nil {
		c.notOfType(spec.F(1))
	} else {
		containerAt := spec.F(1).Alt(1)
		container.checkValue(c, containerAt)
		var protected []At
		for i := range container.Runtime.Mounts {
			host := strings.TrimSpace(container.Runtime.Mounts[i].HostPath)
			if path.IsAbs(host) && protectedHostPath(host) {
				protected = append(protected, containerAt.F(2).F(7).I(i).F(1))
			}
		}
		if len(protected) > 0 {
			c.law(LawDeploymentProtectedHostPathsReserved, protected...)
		}
		if d.Scheduling.Running && container.Version == "" {
			c.law(LawDeploymentRunningNeedsVersion, containerAt.F(3))
		}
		if mount := container.Runtime.IssuedTlsMount; mount.Present {
			zone := ".space-" + strconv.FormatUint(d.SpaceID, 10) + ".internal"
			for i, name := range mount.Value.ExtraNames {
				lower := strings.TrimSuffix(strings.ToLower(strings.TrimSpace(name)), ".")
				if _, err := netip.ParseAddr(lower); err == nil {
					continue
				}
				if (lower == "internal" || strings.HasSuffix(lower, ".internal")) && !strings.HasSuffix(lower, zone) {
					c.law(LawDeploymentIssuedNamesInOwnZone, containerAt.F(2).F(11).F(2).I(i))
				}
			}
		}
	}

	d.Spec.Networking.checkValue(c, spec.F(2))
	if ownNode != 0 {
		for i := range d.Spec.Networking.Ingress {
			for j := range d.Spec.Networking.Ingress[i].Listen {
				node := d.Spec.Networking.Ingress[i].Listen[j].Node
				if !node.Present || node.Value.Value.Specific == nil {
					continue
				}
				if id := node.Value.Value.Specific.NodeID; id != 0 && id != ownNode {
					c.law(LawDeploymentListenNodeIsOwnNode, spec.F(2).F(3).I(i).F(2).I(j).F(1).Alt(2).F(1))
				}
			}
		}
	}
}

func (s *ContainerSpec) checkValue(c *ValueCheck, at At) {
	nix, remote := s.Source.Value.NixImageBuild, s.Source.Value.RemoteImage
	switch {
	case nix != nil && remote == nil:
		source := at.F(1).Alt(1)
		if nix.Repo == "" {
			c.law(LawNixImageBuildRepoNotEmpty, source.F(1))
		}
		if !cleanFlakePath(nix.Flake) {
			c.law(LawNixImageBuildFlakePath, source.F(2))
		}
		if nix.Target != "" && (!trimmed(nix.Target) || !strings.HasPrefix(nix.Target, localFlakeSelectorPrefix)) {
			c.law(LawNixImageBuildTargetIsLocalSelector, source.F(3))
		}
		if s.Version != "" && !fullCommitHash.MatchString(s.Version) {
			c.law(LawContainerSpecNixVersionIsCommit, at.F(3))
		}
	case remote != nil && nix == nil:
		source := at.F(1).Alt(2)
		if remote.Image == "" {
			c.law(LawRemoteImageImageNotEmpty, source.F(1))
		}
	default:
		c.notOfType(at.F(1))
	}

	s.Runtime.checkValue(c, at.F(2))

	if !caseOf(s.UpgradeStrategy, ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE, ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER) {
		c.notOfType(at.F(4))
	}
	rollover := s.UpgradeStrategy == ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER
	if rollover {
		if _, ok := s.Runtime.EnvVars[readinessSockPathEnvKey]; ok {
			c.law(LawContainerSpecReadinessEnvKeyReserved, at.F(2).F(2).K(readinessSockPathEnvKey))
		}
	}
	if rollover && len(s.Runtime.Resources.Value.Devices) > 0 {
		c.law(LawContainerSpecDevicesNeedRecreate, at.F(4))
	}
	if s.ReadinessSignal.Present {
		if s.UpgradeStrategy == ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE {
			c.law(LawContainerSpecReadinessOnlyWithRollover, at.F(5))
		}
		if timeout := s.ReadinessSignal.Value.TimeoutSeconds; timeout.Present {
			lawPositiveU32(c, at.F(5).F(1), timeout.Value)
		}
	}
}

func (r *ContainerRuntime) checkValue(c *ValueCheck, at At) {
	keys := make([]string, 0, len(r.EnvVars))
	for key := range r.EnvVars {
		keys = append(keys, key)
	}
	slices.Sort(keys)
	for _, key := range keys {
		value := r.EnvVars[key]
		lawEnvKey(c, at.F(2).K(key), key)
		value.checkValue(c, at.F(2).K(key))
	}

	for i, arg := range r.OverrideCommand {
		if arg == "" || !trimmed(arg) {
			c.law(LawContainerRuntimeCommandArgsNormal, at.F(3).I(i))
		}
	}

	if p := r.DefaultVolume.ContainerPath; p != "" && !cleanAbsolutePath(p) {
		c.law(LawDefaultVolumeMountContainerPathClean, at.F(5).F(1))
	}

	for i := range r.CrossDeploymentMounts {
		m, mount := &r.CrossDeploymentMounts[i], at.F(6).I(i)
		lawContainerPath(c, mount.F(2), m.ContainerPath)
		if filePermission(c, mount.F(3), m.Permission) && m.Permission == FilePermission_FILE_PERMISSION_READ_EXECUTE {
			c.law(LawCrossDeploymentMountPermissionReadWriteOrReadOnly, mount.F(3))
		}
	}
	for i := range r.Mounts {
		m, mount := &r.Mounts[i], at.F(7).I(i)
		lawHostPath(c, mount.F(1), m.HostPath)
		lawContainerPath(c, mount.F(2), m.ContainerPath)
		if filePermission(c, mount.F(3), m.Permission) && m.Permission == FilePermission_FILE_PERMISSION_READ_EXECUTE {
			c.law(LawHostMountPermissionReadWriteOrReadOnly, mount.F(3))
		}
	}
	for i := range r.AssetMounts {
		m, mount := &r.AssetMounts[i], at.F(8).I(i)
		m.Asset.checkValue(c, mount.F(1))
		lawContainerPath(c, mount.F(2), m.ContainerPath)
		if filePermission(c, mount.F(3), m.Permission) && m.Permission == FilePermission_FILE_PERMISSION_READ_WRITE {
			c.law(LawAssetMountPermissionReadOnlyOrExecute, mount.F(3))
		}
	}

	if r.DevShmSizeKb.Present {
		lawPositiveU32(c, at.F(9), r.DevShmSizeKb.Value)
	}
	if r.FileDescriptorLimit.Present {
		lawPositiveU32(c, at.F(10), r.FileDescriptorLimit.Value)
	}

	if r.Resources.Present {
		r.Resources.Value.checkValue(c, at.F(12))
	}

	if r.IssuedTlsMount.Present {
		m, mount := &r.IssuedTlsMount.Value, at.F(11)
		lawContainerPath(c, mount.F(1), m.ContainerPath)
		if m.CaOnly && len(m.ExtraNames) > 0 {
			c.law(LawIssuedTLSMountNoExtraNamesWithCaOnly, mount.F(2))
		}
		if len(m.ExtraNames) > maxIssuedTLSExtraNames {
			c.law(LawIssuedTLSMountExtraNamesMax, mount.F(2))
		}
		for i, name := range m.ExtraNames {
			lawIssuedName(c, mount.F(2).I(i), name)
		}
	}
}

func (r *ContainerResources) checkValue(c *ValueCheck, at At) {
	if !r.MemoryBytes.Present && !r.CpuMillis.Present && !r.CpuLimitMillis.Present && len(r.Devices) == 0 {
		c.law(LawContainerResourcesStatesAResource, at)
	}
	if r.MemoryBytes.Present {
		lawPositiveU64(c, at.F(1), r.MemoryBytes.Value)
		if r.MemoryBytes.Value >= 1 && r.MemoryBytes.Value < minMemoryBytes {
			c.law(LawContainerResourcesMemoryAtLeast4Mib, at.F(1))
		}
	}
	if r.CpuMillis.Present {
		lawPositiveU32(c, at.F(2), r.CpuMillis.Value)
	}
	if r.CpuLimitMillis.Present {
		lawPositiveU32(c, at.F(3), r.CpuLimitMillis.Value)
		if r.CpuMillis.Present && r.CpuLimitMillis.Value >= 1 && r.CpuLimitMillis.Value < r.CpuMillis.Value {
			c.law(LawContainerResourcesCpuLimitAtLeastReservation, at.F(3))
		}
	}
	var unordered []int
	for i := range r.Devices {
		d, device := &r.Devices[i], at.F(4).I(i)
		if !caseOf(d.Kind, DeviceKind_DEVICE_KIND_NVIDIA_GPU, DeviceKind_DEVICE_KIND_NVIDIA_GPU) {
			c.notOfType(device.F(1))
		}
		lawPositiveU32(c, device.F(2), d.Count)
		if i > 0 && d.Kind <= r.Devices[i-1].Kind {
			unordered = append(unordered, i)
		}
	}
	c.lawAt(LawContainerResourcesDevicesSortedUnique, at.F(4), unordered)
}

// filePermission reports whether the permission is a case of its enum, and
// states that it is not of its type otherwise.
func filePermission(c *ValueCheck, at At, p FilePermission) bool {
	if caseOf(p, FilePermission_FILE_PERMISSION_READ_WRITE, FilePermission_FILE_PERMISSION_READ_EXECUTE) {
		return true
	}
	c.notOfType(at)
	return false
}

// checkValue checks the value of an environment variable. at is the place
// of the union.
func (e *EnvVar) checkValue(c *ValueCheck, at At) {
	set := 0
	if e.Value.Literal != nil {
		set++
	}
	if e.Value.Secret != nil {
		set++
		e.Value.Secret.Secret.checkValue(c, at.Alt(2).F(1))
	}
	if e.Value.PlainValue != nil {
		set++
		e.Value.PlainValue.PlainValue.checkValue(c, at.Alt(3).F(1))
	}
	if e.Value.Asset != nil {
		set++
		e.Value.Asset.Asset.checkValue(c, at.Alt(4).F(2))
	}
	if e.Value.Address != nil {
		set++
	}
	if set != 1 {
		c.notOfType(at)
	}
}

func (n *NetworkingConfig) checkValue(c *ValueCheck, at At) {
	if !caseOf(n.Mode, NetworkingMode_NETWORKING_MODE_VIRTUAL, NetworkingMode_NETWORKING_MODE_HOST) {
		c.notOfType(at.F(1))
	}
	if n.Mode == NetworkingMode_NETWORKING_MODE_HOST {
		if len(n.PortForwarding) > 0 {
			c.law(LawNetworkingConfigPortForwardingNeedsVirtual, at.F(2))
		}
		if len(n.Ingress) > 0 {
			c.law(LawNetworkingConfigIngressNeedsVirtual, at.F(3))
		}
	}

	for i := range n.PortForwarding {
		n.PortForwarding[i].checkValue(c, at.F(2).I(i))
	}
	type forward struct {
		protocol PortForwardProtocol
		hostPort uint32
	}
	c.lawAt(LawNetworkingConfigPortForwardsDistinct, at.F(2), repeated(len(n.PortForwarding), func(i int) (forward, bool) {
		return forward{n.PortForwarding[i].Protocol, n.PortForwarding[i].HostPort}, true
	}))

	for i := range n.Ingress {
		n.Ingress[i].checkValue(c, at.F(3).I(i))
	}
	type passthrough struct {
		hostname string
		hostPort uint32
	}
	type https struct {
		hostname   string
		pathPrefix string
	}
	c.lawAt(LawNetworkingConfigPassthroughRoutesDistinct, at.F(3), repeated(len(n.Ingress), func(i int) (passthrough, bool) {
		cfg := n.Ingress[i].Config.Value.TlsPassthrough
		if cfg == nil {
			return passthrough{}, false
		}
		return passthrough{n.Ingress[i].Hostname, ingressHostPort(cfg.HostPort)}, true
	}))
	c.lawAt(LawNetworkingConfigHttpsRoutesDistinct, at.F(3), repeated(len(n.Ingress), func(i int) (https, bool) {
		cfg := n.Ingress[i].Config.Value.Https
		if cfg == nil {
			return https{}, false
		}
		return https{n.Ingress[i].Hostname, cfg.PathPrefix}, true
	}))

	httpsHosts, passthroughHosts := map[string]bool{}, map[string]bool{}
	methods, mixed := map[string]AcmeChallenge{}, map[string]bool{}
	for i := range n.Ingress {
		route := &n.Ingress[i]
		switch cfg := route.Config.Value; {
		case cfg.Https != nil:
			httpsHosts[route.Hostname] = true
			if method, ok := acmeMethod(cfg.Https); ok {
				if other, stated := methods[route.Hostname]; stated && other != method {
					mixed[route.Hostname] = true
				}
				methods[route.Hostname] = method
			}
		case cfg.TlsPassthrough != nil:
			if ingressHostPort(cfg.TlsPassthrough.HostPort) == defaultIngressHostPort {
				passthroughHosts[route.Hostname] = true
			}
		}
	}
	var bothKinds, twoMethods []int
	for i := range n.Ingress {
		route := &n.Ingress[i]
		https, passthrough := route.Config.Value.Https, route.Config.Value.TlsPassthrough
		onDefaultPort := passthrough != nil && ingressHostPort(passthrough.HostPort) == defaultIngressHostPort
		if httpsHosts[route.Hostname] && passthroughHosts[route.Hostname] && (https != nil || onDefaultPort) {
			bothKinds = append(bothKinds, i)
		}
		if https != nil && mixed[route.Hostname] {
			if _, ok := acmeMethod(https); ok {
				twoMethods = append(twoMethods, i)
			}
		}
	}
	c.lawAt(LawNetworkingConfigOneKindPerHostname, at.F(3), bothKinds)
	c.lawAt(LawNetworkingConfigAcmeMethodPerHostname, at.F(3), twoMethods)
}

// lawAt states that the elements of a list at the positions break the law
// together. No position is no violation.
func (c *ValueCheck) lawAt(l Law, list At, positions []int) {
	if len(positions) > 0 {
		c.law(l, places(list, positions)...)
	}
}

func ingressHostPort(port Maybe[uint32]) uint32 {
	if !port.Present || port.Value == 0 {
		return defaultIngressHostPort
	}
	return port.Value
}

// acmeMethod is the challenge by which an HTTPS route obtains its
// certificate, and false for a route whose certificate is a secret. A route
// that states no source and a source that states no challenge use HTTP-01.
func acmeMethod(cfg *HttpsConfig) (AcmeChallenge, bool) {
	if !cfg.CertSource.Present {
		return AcmeChallenge_ACME_CHALLENGE_HTTP_01, true
	}
	acme := cfg.CertSource.Value.Value.Acme
	if acme == nil {
		return 0, false
	}
	if acme.Challenge == AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01 {
		return acme.Challenge, true
	}
	return AcmeChallenge_ACME_CHALLENGE_HTTP_01, true
}

func (f *PortForward) checkValue(c *ValueCheck, at At) {
	if !caseOf(f.Protocol, PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP, PortForwardProtocol_PORT_FORWARD_PROTOCOL_UDP) {
		c.notOfType(at.F(1))
	}
	lawPort(c, at.F(2), f.HostPort)
	lawPort(c, at.F(3), f.ContainerPort)
	prefixes := make([]netip.Prefix, len(f.IpFilter))
	for i := range f.IpFilter {
		filter, entry := &f.IpFilter[i], at.F(4).I(i)
		switch filter.Mode {
		case IpFilterMode_IP_FILTER_MODE_ALLOW:
		case IpFilterMode_IP_FILTER_MODE_DENY:
			c.law(LawIpFilterDenyNotSupported, entry.F(1))
		default:
			c.notOfType(entry.F(1))
		}
		prefixes[i] = filter.Prefix.checkValue(c, entry.F(2))
	}
	c.lawAt(LawPortForwardIpFilterDistinct, at.F(4), repeated(len(prefixes), func(i int) (netip.Prefix, bool) {
		return prefixes[i], prefixes[i].IsValid()
	}))
}

func (r *Ingress) checkValue(c *ValueCheck, at At) {
	lawHostname(c, at.F(1), r.Hostname)
	for i := range r.Listen {
		r.Listen[i].checkValue(c, at.F(2).I(i))
	}
	passthrough, https := r.Config.Value.TlsPassthrough, r.Config.Value.Https
	switch {
	case passthrough != nil && https == nil:
		passthrough.checkValue(c, at.F(3).Alt(1))
	case https != nil && passthrough == nil:
		https.checkValue(c, at.F(3).Alt(2))
	default:
		c.notOfType(at.F(3))
	}
}

func (l *IngressListen) checkValue(c *ValueCheck, at At) {
	if l.Node.Present {
		if node := l.Node.Value.Value; (node.Any == nil) == (node.Specific == nil) {
			c.notOfType(at.F(1))
		}
	}
	prefixes := make([]netip.Prefix, len(l.Addresses))
	for i := range l.Addresses {
		prefixes[i] = l.Addresses[i].checkValue(c, at.F(2).I(i))
	}
	c.lawAt(LawIngressListenAddressesDistinct, at.F(2), repeated(len(prefixes), func(i int) (netip.Prefix, bool) {
		return prefixes[i], prefixes[i].IsValid()
	}))
}

func (t *TlsPassthroughConfig) checkValue(c *ValueCheck, at At) {
	if t.HostPort.Present {
		lawPort(c, at.F(1), t.HostPort.Value)
		if t.HostPort.Value == netproxyDNSHostPort || t.HostPort.Value == httpsRedirectHostPort {
			c.law(LawTlsPassthroughConfigHostPortNotReserved, at.F(1))
		}
	}
	lawPort(c, at.F(2), t.ContainerPort)
}

func (h *HttpsConfig) checkValue(c *ValueCheck, at At) {
	lawPort(c, at.F(1), h.ContainerPort)
	if !normalHTTPSPathPrefix(h.PathPrefix) {
		c.law(LawHttpsConfigPathPrefixNormal, at.F(2))
	}
	if !caseOf(h.BackendProtocol, HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_H2C, HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1) {
		c.notOfType(at.F(4))
	}
	if h.MaxRequestBodyBytes.Present {
		lawPositiveU64(c, at.F(5), h.MaxRequestBodyBytes.Value)
	}
	if h.FlushIntervalMs.Present {
		lawPositiveU32(c, at.F(6), h.FlushIntervalMs.Value)
	}
	if !h.CertSource.Present {
		return
	}
	acme, secret := h.CertSource.Value.Value.Acme, h.CertSource.Value.Value.Secret
	switch {
	case acme != nil && secret == nil:
		if !caseOf(acme.Challenge, AcmeChallenge_ACME_CHALLENGE_HTTP_01, AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01) {
			c.notOfType(at.F(7).Alt(1).F(1))
		}
	case secret != nil && acme == nil:
		secret.Secret.checkValue(c, at.F(7).Alt(2).F(1))
	default:
		c.notOfType(at.F(7))
	}
}

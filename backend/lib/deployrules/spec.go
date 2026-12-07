package deployrules

import (
	"crypto/tls"
	"crypto/x509"
	"fmt"
	"net/http"
	"net/netip"
	"path"
	"path/filepath"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/imageref"
	"github.com/jptrs93/opsagent/backend/lib/network"
	gitrepo "github.com/jptrs93/opsagent/backend/lib/repo/git"
)

var InvalidConfigErr = apigen.NewApiErr("", "invalid_config", http.StatusBadRequest)

// SecretRefOutsideSpaceErr refuses a deployment write pinning a secret version
// outside the deployment's own space and the global space.
var SecretRefOutsideSpaceErr = apigen.NewApiErr("Deployment references a secret outside its own or the global space", "secret_reference_outside_space", http.StatusBadRequest)

var PlainValueRefOutsideSpaceErr = apigen.NewApiErr("Deployment references a plain value outside its own or the global space", "plain_value_reference_outside_space", http.StatusBadRequest)

var AssetRefOutsideSpaceErr = apigen.NewApiErr("Deployment references an asset outside its own or the global space", "asset_reference_outside_space", http.StatusBadRequest)

// AssetResolver answers whether a version of an asset exists, for a spec
// that pins it.
type AssetResolver interface {
	AssetVersionExists(ref apigen.ValueRef) bool
}

// SecretResolver answers whether a version of a secret exists.
type SecretResolver interface {
	SecretVersionExists(ref apigen.ValueRef) bool
}

type PlainValueResolver interface {
	ResolvePlainValue(ref apigen.ValueRef) (string, bool)
}

func ValidateSpecWithResolvers(spec *apigen.DeploymentSpec, assets AssetResolver, secretStore SecretResolver, plainValues PlainValueResolver) (*apigen.DeploymentSpec, error) {
	if spec == nil {
		return nil, InvalidConfigErrf("spec is required")
	}
	out, err := CloneSpec(spec)
	if err != nil {
		return nil, InvalidConfigErrf("spec is invalid: %v", err)
	}
	container := out.Workload.Value.Container
	if container == nil {
		return nil, InvalidConfigErrf("container1Spec is required")
	}
	if err := validateContainerSource(&container.Source); err != nil {
		return nil, err
	}
	if err := validateContainerSpec(container, assets); err != nil {
		return nil, err
	}
	if err := validateNetworkingConfig(&out.Networking, secretStore); err != nil {
		return nil, err
	}
	if err := validateRuntimeEnvRefs(out, secretStore, plainValues); err != nil {
		return nil, err
	}
	return out, nil
}

func CloneSpec(spec *apigen.DeploymentSpec) (*apigen.DeploymentSpec, error) {
	if spec == nil {
		return nil, nil
	}
	b, err := spec.EncodeChecked()
	if err != nil {
		return nil, err
	}
	return apigen.DecodeDeploymentSpec(b)
}

func validateNetworkingConfig(cfg *apigen.NetworkingConfig, secretStore SecretResolver) error {
	if cfg == nil {
		return nil
	}
	switch cfg.Mode {
	case apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL:
		if err := validatePortForwarding(cfg.PortForwarding); err != nil {
			return err
		}
		return validateIngress(cfg.Ingress, secretStore)
	case apigen.NetworkingMode_NETWORKING_MODE_HOST:
		if len(cfg.PortForwarding) > 0 {
			return InvalidConfigErrf("networking.portForwarding requires virtual mode")
		}
		if len(cfg.Ingress) > 0 {
			return InvalidConfigErrf("networking.ingress requires virtual mode")
		}
		return nil
	default:
		return InvalidConfigErrf("networking.mode: unsupported value %d", cfg.Mode)
	}
}

func validatePortForwarding(portForwarding []apigen.PortForward) error {
	seen := map[portForwardKey]bool{}
	for i := range portForwarding {
		pf := &portForwarding[i]
		switch pf.Protocol {
		case apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP, apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_UDP:
		default:
			return InvalidConfigErrf("networking.portForwarding.protocol: unsupported value %d", pf.Protocol)
		}
		if pf.HostPort < 1 || pf.HostPort > 65535 {
			return InvalidConfigErrf("networking.portForwarding.hostPort must be between 1 and 65535")
		}
		if pf.ContainerPort < 1 || pf.ContainerPort > 65535 {
			return InvalidConfigErrf("networking.portForwarding.containerPort must be between 1 and 65535")
		}
		if err := validatePortForwardIpFilter(pf.IpFilter); err != nil {
			return err
		}
		key := portForwardKey{protocol: pf.Protocol, hostPort: pf.HostPort}
		if seen[key] {
			return InvalidConfigErrf("networking.portForwarding: duplicate %s host port %d", portForwardProtocolName(pf.Protocol), pf.HostPort)
		}
		seen[key] = true
	}
	return nil
}

func validatePortForwardIpFilter(filters []apigen.IpFilter) error {
	seen := map[netip.Prefix]bool{}
	for i := range filters {
		filter := &filters[i]
		switch filter.Mode {
		case apigen.IpFilterMode_IP_FILTER_MODE_ALLOW:
		case apigen.IpFilterMode_IP_FILTER_MODE_DENY:
			return InvalidConfigErrf("networking.portForwarding.ipFilter.deny is not supported yet")
		default:
			return InvalidConfigErrf("networking.portForwarding.ipFilter.mode: unsupported value %d", filter.Mode)
		}
		prefix := filter.Prefix.Prefix()
		if !prefix.IsValid() {
			return InvalidConfigErrf("networking.portForwarding.ipFilter.allow: entry is not a valid IP address or CIDR prefix")
		}
		if prefix.Addr().Is4In6() {
			return InvalidConfigErrf("networking.portForwarding.ipFilter.allow: %q must use the plain IPv4 form", network.FilterEntryString(prefix))
		}
		if !filter.Prefix.Masked() {
			return InvalidConfigErrf("networking.portForwarding.ipFilter.allow: %q has host bits set", filter.Prefix.Prefix())
		}
		if seen[prefix] {
			return InvalidConfigErrf("networking.portForwarding.ipFilter.allow: duplicate entry %q", network.FilterEntryString(prefix))
		}
		seen[prefix] = true
		filter.Prefix = apigen.PrefixOf(prefix)
	}
	return nil
}

const (
	defaultIngressHostPort = uint32(443)
	netproxyDNSPort        = uint32(53)
	httpsRedirectHostPort  = uint32(80)
)

func validateIngress(ingress []apigen.Ingress, secretStore SecretResolver) error {
	seen := map[ingressRouteKey]bool{}
	seenHTTPS := map[httpsRouteKey]bool{}
	for i := range ingress {
		route := &ingress[i]
		hostname, ok := ingressHostname(route.Hostname)
		if !ok {
			return InvalidConfigErrf("networking.ingress.hostname must be a valid DNS hostname")
		}
		route.Hostname = hostname
		if err := ValidateIngressListen(route.Listen); err != nil {
			return err
		}
		switch config := route.Config.Value; {
		case config.TlsPassthrough != nil && config.Https != nil:
			return InvalidConfigErrf("networking.ingress.config: exactly one of tlsPassthrough or https must be set")
		case config.TlsPassthrough != nil:
			cfg := config.TlsPassthrough
			if cfg.HostPort.Present && (cfg.HostPort.Value < 1 || cfg.HostPort.Value > 65535) {
				return InvalidConfigErrf("networking.ingress.tlsPassthroughConfig.hostPort must be between 1 and 65535 when set")
			}
			if cfg.ContainerPort < 1 || cfg.ContainerPort > 65535 {
				return InvalidConfigErrf("networking.ingress.tlsPassthroughConfig.containerPort must be between 1 and 65535")
			}
			hostPort := ingressHostPort(cfg.HostPort)
			if hostPort == netproxyDNSPort {
				return InvalidConfigErrf("networking.ingress.tlsPassthroughConfig.hostPort %d is reserved for opendeploy-net DNS", hostPort)
			}
			if hostPort == httpsRedirectHostPort {
				return InvalidConfigErrf("networking.ingress.tlsPassthroughConfig.hostPort %d is reserved for HTTPS ingress redirects", hostPort)
			}
			key := ingressRouteKey{hostPort: hostPort, hostname: hostname}
			if seen[key] {
				return InvalidConfigErrf("networking.ingress: duplicate TLS_PASSTHROUGH route for %s on host port %d", hostname, key.hostPort)
			}
			seen[key] = true
		case config.Https != nil:
			if err := validateHTTPSConfig(config.Https, hostname, secretStore); err != nil {
				return err
			}
			key := httpsRouteKey{hostname: hostname, pathPrefix: config.Https.PathPrefix}
			if seenHTTPS[key] {
				return InvalidConfigErrf("networking.ingress: duplicate HTTPS route for %s%s", hostname, key.pathPrefix)
			}
			seenHTTPS[key] = true
		default:
			return InvalidConfigErrf("networking.ingress.config: exactly one of tlsPassthrough or https must be set")
		}
	}
	for key := range seenHTTPS {
		if seen[ingressRouteKey{hostPort: defaultIngressHostPort, hostname: key.hostname}] {
			return InvalidConfigErrf("networking.ingress: %s cannot use both HTTPS and TLS_PASSTHROUGH on host port %d", key.hostname, defaultIngressHostPort)
		}
	}
	return nil
}

// ValidateIngressListen checks each listen selector's shape and canonicalises
// its address prefixes in place: a prefix is masked to its length, and the
// same prefix may appear only once per selector.
func ValidateIngressListen(entries []apigen.IngressListen) error {
	for i := range entries {
		entry := &entries[i]
		if entry.Node.Present {
			node := entry.Node.Value.Value
			if node.Any == nil && node.Specific == nil {
				return InvalidConfigErrf("networking.ingress.listen.node: any or specific is required")
			}
			if node.Specific != nil && node.Specific.NodeID == 0 {
				return InvalidConfigErrf("networking.ingress.listen.node.nodeId must be positive")
			}
		}
		seen := map[netip.Prefix]bool{}
		for j := range entry.Addresses {
			prefix := entry.Addresses[j].Prefix()
			if !prefix.IsValid() {
				return InvalidConfigErrf("networking.ingress.listen.address: entry is not an IP address or CIDR prefix")
			}
			if prefix.Addr().Is4In6() {
				return InvalidConfigErrf("networking.ingress.listen.address: %q must be a plain IPv4 or IPv6 prefix", prefix)
			}
			canonical := prefix.Masked()
			if seen[canonical] {
				return InvalidConfigErrf("networking.ingress.listen.address: duplicate entry %q", network.FilterEntryString(canonical))
			}
			seen[canonical] = true
			entry.Addresses[j] = apigen.PrefixOf(canonical)
		}
	}
	return nil
}

func validateHTTPSConfig(cfg *apigen.HttpsConfig, hostname string, secretStore SecretResolver) error {
	if cfg.ContainerPort < 1 || cfg.ContainerPort > 65535 {
		return InvalidConfigErrf("networking.ingress.httpsConfig.containerPort must be between 1 and 65535")
	}
	prefix, ok := normalizeHTTPSPathPrefix(cfg.PathPrefix)
	if !ok {
		return InvalidConfigErrf("networking.ingress.httpsConfig.pathPrefix must be a clean absolute path")
	}
	cfg.PathPrefix = prefix
	switch cfg.BackendProtocol {
	case apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_UNSPECIFIED, apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_H2C, apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1:
	default:
		return InvalidConfigErrf("networking.ingress.httpsConfig.backendProtocol: unsupported value %d", cfg.BackendProtocol)
	}
	if cfg.MaxRequestBodyBytes.Present && cfg.MaxRequestBodyBytes.Value == 0 {
		return InvalidConfigErrf("networking.ingress.httpsConfig.maxRequestBodyBytes must be at least 1 when set")
	}
	if !cfg.CertSource.Present {
		return nil
	}
	source := cfg.CertSource.Value.Value
	hasAcme := source.Acme != nil
	hasSecret := source.Secret != nil
	if hasAcme == hasSecret {
		return InvalidConfigErrf("networking.ingress.httpsConfig.certSource: exactly one of acme or secret must be set")
	}
	if hasAcme {
		switch source.Acme.Challenge {
		case apigen.AcmeChallenge_ACME_CHALLENGE_UNSPECIFIED, apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01:
		default:
			return InvalidConfigErrf("networking.ingress.httpsConfig.certSource.acme.challenge: unsupported value %d", source.Acme.Challenge)
		}
	}
	if hasSecret {
		ref := source.Secret.Secret.Ref()
		if !ref.Valid() {
			return InvalidConfigErrf("networking.ingress.httpsConfig.certSource.secret.secret: id and version must be positive")
		}
		if secretStore == nil {
			return InvalidConfigErrf("networking.ingress.httpsConfig.certSource.secret: secrets cannot be resolved here")
		}
		if !secretStore.SecretVersionExists(ref) {
			return InvalidConfigErrf("networking.ingress.httpsConfig.certSource.secret: unknown secret %s", ref)
		}
	}
	return nil
}

// CheckCertificate reads value as the certificate an ingress route of
// hostname serves: a PEM certificate and its private key, which covers the
// hostname and has not expired at now. notAfter is the end of the validity
// of the certificate, when value holds one. No write makes this check. A
// client asks for it before a write, and a node makes it when it prepares an
// instance.
func CheckCertificate(value []byte, hostname string, now time.Time) (result apigen.CertificateCheckResult, notAfter time.Time) {
	pair, err := tls.X509KeyPair(value, value)
	if err != nil {
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_NOT_A_CERTIFICATE_AND_KEY, time.Time{}
	}
	leaf, err := x509.ParseCertificate(pair.Certificate[0])
	if err != nil {
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_NOT_A_CERTIFICATE_AND_KEY, time.Time{}
	}
	switch {
	case leaf.VerifyHostname(hostname) != nil:
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_HOSTNAME_NOT_COVERED, leaf.NotAfter
	case now.After(leaf.NotAfter):
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_EXPIRED, leaf.NotAfter
	}
	return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_OK, leaf.NotAfter
}

// CertificateLeaf is the leaf of value, a PEM certificate chain and the
// private key of its leaf, when the leaf covers hostname.
func CertificateLeaf(value []byte, hostname string) (*x509.Certificate, bool) {
	pair, err := tls.X509KeyPair(value, value)
	if err != nil {
		return nil, false
	}
	leaf, err := x509.ParseCertificate(pair.Certificate[0])
	if err != nil || leaf.VerifyHostname(hostname) != nil {
		return nil, false
	}
	return leaf, true
}

func normalizeHTTPSPathPrefix(prefix string) (string, bool) {
	prefix = strings.TrimSpace(prefix)
	if prefix == "" || prefix == "/" {
		return "/", true
	}
	if !strings.HasPrefix(prefix, "/") || strings.ContainsAny(prefix, "?#\\ \t") {
		return "", false
	}
	prefix = strings.TrimSuffix(prefix, "/")
	if path.Clean(prefix) != prefix {
		return "", false
	}
	for _, char := range prefix {
		if char <= 0x20 || char == 0x7f {
			return "", false
		}
	}
	return prefix, true
}

type httpsRouteKey struct {
	hostname   string
	pathPrefix string
}

type ingressRouteKey struct {
	hostPort uint32
	hostname string
}

func ingressHostPort(port apigen.Maybe[uint32]) uint32 {
	if !port.Present || port.Value == 0 {
		return defaultIngressHostPort
	}
	return port.Value
}

func ingressHostname(value string) (string, bool) {
	return network.CanonicalHostname(value)
}

type portForwardKey struct {
	protocol apigen.PortForwardProtocol
	hostPort uint32
}

func portForwardProtocolName(protocol apigen.PortForwardProtocol) string {
	switch protocol {
	case apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP:
		return "TCP"
	case apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_UDP:
		return "UDP"
	default:
		return fmt.Sprintf("protocol %d", protocol)
	}
}

func validateRuntimeEnvRefs(spec *apigen.DeploymentSpec, secretStore SecretResolver, plainValues PlainValueResolver) error {
	if spec == nil || spec.Container() == nil || len(spec.Container().Runtime.EnvVars) == 0 {
		return nil
	}
	for _, value := range spec.Container().Runtime.EnvVars {
		if secret := value.Value.Secret; secret != nil {
			if secretStore == nil {
				return InvalidConfigErrf("container1Spec.runtime.envVars: secrets cannot be resolved here")
			}
			if !secretStore.SecretVersionExists(secret.Secret.Ref()) {
				return InvalidConfigErrf("container1Spec.runtime.envVars: unknown secret %s", secret.Secret)
			}
		}
		if plainValue := value.Value.PlainValue; plainValue != nil {
			if plainValues == nil {
				return InvalidConfigErrf("container1Spec.runtime.envVars: configs cannot be resolved here")
			}
			if _, ok := plainValues.ResolvePlainValue(plainValue.PlainValue.Ref()); !ok {
				return InvalidConfigErrf("container1Spec.runtime.envVars: unknown plain value %s", plainValue.PlainValue)
			}
		}
	}
	return nil
}

func validateContainerSource(source *apigen.ContainerSource) error {
	if source == nil {
		return InvalidConfigErrf("container1Spec.source is required")
	}
	nix, remote := source.Value.NixImageBuild, source.Value.RemoteImage
	hasNixDocker := nix != nil
	hasRemoteImage := remote != nil
	if hasNixDocker == hasRemoteImage {
		return InvalidConfigErrf("container1Spec.source: exactly one of nixDockerBuild or remoteImage must be set")
	}
	if hasNixDocker {
		if nix.Repo == "" {
			return InvalidConfigErrf("container1Spec.source.nixDockerBuild: repo is required")
		}
		if nix.Flake == "" {
			return InvalidConfigErrf("container1Spec.source.nixDockerBuild: flake is required")
		}
		flakePath, err := gitrepo.CleanFlakePath(nix.Flake)
		if err != nil {
			return InvalidConfigErrf("container1Spec.source.nixDockerBuild.flake: %v", err)
		}
		nix.Flake = flakePath
		target := nix.Target
		if target != "" && (target != strings.TrimSpace(target) || !strings.HasPrefix(target, ".#")) {
			return InvalidConfigErrf("container1Spec.source.nixDockerBuild.target: must be a local flake selector starting with .#")
		}
	}
	if hasRemoteImage {
		if remote.Image == "" {
			return InvalidConfigErrf("container1Spec.source.remoteImage: image is required")
		}
	}
	return nil
}

func validateNixWorkloadVersion(def *apigen.Deployment) error {
	spec := &def.Spec
	if NixSource(spec) == nil {
		return nil
	}
	version := spec.WorkloadVersion()
	if version == "" {
		if def.Running() {
			return InvalidConfigErrf("container1Spec.version is required for a running Nix deployment")
		}
		return nil
	}
	if err := gitrepo.ValidateFullCommitHash(version); err != nil {
		return InvalidConfigErrf("container1Spec.version: %v", err)
	}
	return nil
}

func NixSource(spec *apigen.DeploymentSpec) *apigen.NixImageBuild {
	if spec == nil || spec.Container() == nil {
		return nil
	}
	return spec.Container().Source.Value.NixImageBuild
}

func SameDesiredVersionSource(a, b *apigen.DeploymentSpec) bool {
	if a == nil || b == nil {
		return a == b
	}
	aContainer, bContainer := a.Container(), b.Container()
	switch {
	case aContainer != nil && bContainer != nil && aContainer.Source.Value.NixImageBuild != nil && bContainer.Source.Value.NixImageBuild != nil:
		aNix, bNix := aContainer.Source.Value.NixImageBuild, bContainer.Source.Value.NixImageBuild
		aFlake, aErr := gitrepo.CleanFlakePath(aNix.Flake)
		bFlake, bErr := gitrepo.CleanFlakePath(bNix.Flake)
		if aErr != nil || bErr != nil {
			return aNix.Repo == bNix.Repo && aNix.Flake == bNix.Flake
		}
		return aNix.Repo == bNix.Repo && aFlake == bFlake
	case aContainer != nil && bContainer != nil && aContainer.Source.Value.RemoteImage != nil && bContainer.Source.Value.RemoteImage != nil:
		// A tag inside the stored reference is a version, not a source.
		aImage, bImage := aContainer.Source.Value.RemoteImage.Image, bContainer.Source.Value.RemoteImage.Image
		aRef, aErr := imageref.RepositoryRef(aImage)
		bRef, bErr := imageref.RepositoryRef(bImage)
		if aErr != nil || bErr != nil {
			return aImage == bImage
		}
		return aRef == bRef
	default:
		return false
	}
}

func validateContainerSpec(container *apigen.ContainerSpec, assets AssetResolver) error {
	if container == nil {
		return InvalidConfigErrf("container1Spec is required")
	}
	validateContainerCommand(&container.Runtime)
	if err := validateEnvVars("container1Spec.runtime.envVars", container.Runtime.EnvVars); err != nil {
		return err
	}
	if err := validateContainerUpgrade(container); err != nil {
		return err
	}
	if err := validateContainerDevShmSizeKb(&container.Runtime); err != nil {
		return err
	}
	if err := validateContainerFileDescriptorLimit(&container.Runtime); err != nil {
		return err
	}
	if err := validateDefaultVolume(&container.Runtime.DefaultVolume); err != nil {
		return err
	}
	if err := resolveEnvAssetRefs("container1Spec.runtime.envVars", container.Runtime.EnvVars, assets); err != nil {
		return err
	}
	if err := validateCustomHostMounts(container.Runtime.Mounts); err != nil {
		return err
	}
	if err := validateCrossDeploymentMounts(container.Runtime.CrossDeploymentMounts); err != nil {
		return err
	}
	assetMounts, err := resolveAssetMounts(container.Runtime.AssetMounts, assets)
	if err != nil {
		return err
	}
	container.Runtime.AssetMounts = assetMounts
	if container.Runtime.IssuedTlsMount.Present {
		if err := validateIssuedTLSMount(&container.Runtime.IssuedTlsMount.Value); err != nil {
			return err
		}
	}
	return nil
}

func validateIssuedTLSMount(mount *apigen.IssuedTLSMount) error {
	path := strings.TrimSpace(mount.ContainerPath)
	if path == "" {
		return InvalidConfigErrf("container1Spec.runtime.issuedTlsMount: containerPath is required")
	}
	if !filepath.IsAbs(path) {
		return InvalidConfigErrf("container1Spec.runtime.issuedTlsMount: containerPath must be absolute")
	}
	cleanPath := filepath.Clean(path)
	if cleanPath != path || cleanPath == "/" || strings.HasSuffix(path, "/") {
		return InvalidConfigErrf("container1Spec.runtime.issuedTlsMount: containerPath must be an absolute directory path")
	}
	mount.ContainerPath = cleanPath
	if mount.CaOnly && len(mount.ExtraNames) > 0 {
		return InvalidConfigErrf("container1Spec.runtime.issuedTlsMount: extraNames are not allowed with caOnly")
	}
	if len(mount.ExtraNames) > 16 {
		return InvalidConfigErrf("container1Spec.runtime.issuedTlsMount: at most 16 extra names are allowed")
	}
	for i, name := range mount.ExtraNames {
		name = strings.TrimSpace(name)
		if name == "" || len(name) > 253 || strings.ContainsAny(name, " \t\n,*") {
			return InvalidConfigErrf("container1Spec.runtime.issuedTlsMount: extraNames[%d] is not a valid host name or IP address", i)
		}
		mount.ExtraNames[i] = name
	}
	return nil
}

func ValidateIssuedTLSNames(spec *apigen.DeploymentSpec, deploymentID, spaceID uint64) error {
	if spec == nil || spec.Container() == nil || !spec.Container().Runtime.IssuedTlsMount.Present {
		return nil
	}
	prefix, hasPrefix := network.Default.PrefixValue()
	for i, name := range spec.Container().Runtime.IssuedTlsMount.Value.ExtraNames {
		if err := network.ValidateIssuedName(name, int32(spaceID), int32(deploymentID), prefix, hasPrefix); err != nil {
			return InvalidConfigErrf("container1Spec.runtime.issuedTlsMount: extraNames[%d] %v", i, err)
		}
	}
	return nil
}

func validateContainerCommand(cfg *apigen.ContainerRuntime) {
	if cfg == nil || len(cfg.OverrideCommand) == 0 {
		return
	}
	out := make([]string, 0, len(cfg.OverrideCommand))
	for _, arg := range cfg.OverrideCommand {
		arg = strings.TrimSpace(arg)
		if arg != "" {
			out = append(out, arg)
		}
	}
	cfg.OverrideCommand = out
}

func validateContainerUpgrade(cfg *apigen.ContainerSpec) error {
	if cfg == nil {
		return nil
	}
	switch cfg.UpgradeStrategy {
	// A default is not written: a rollover with no readiness signal waits
	// the default time.
	case apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_UNSPECIFIED, apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE:
		cfg.ReadinessSignal = apigen.Maybe[apigen.ContainerReadinessSignal]{}
	case apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER:
		if cfg.Runtime.EnvVars != nil {
			if _, ok := cfg.Runtime.EnvVars["OPENDEPLOY_READINESS_SOCK_PATH"]; ok {
				return InvalidConfigErrf("container1Spec.runtime.envVars: OPENDEPLOY_READINESS_SOCK_PATH is reserved for rollover readiness")
			}
		}
		if timeout := cfg.ReadinessSignal.Value.TimeoutSeconds; timeout.Present && timeout.Value == 0 {
			return InvalidConfigErrf("container1Spec.readinessSignal.timeoutSeconds must be at least 1 when set")
		}
	default:
		return InvalidConfigErrf("container1Spec.upgradeStrategy: unsupported value %d", cfg.UpgradeStrategy)
	}
	return nil
}

func validateContainerDevShmSizeKb(cfg *apigen.ContainerRuntime) error {
	if cfg == nil || !cfg.DevShmSizeKb.Present {
		return nil
	}
	if cfg.DevShmSizeKb.Value == 0 {
		return InvalidConfigErrf("container1Spec.runtime.devShmSizeKb must be at least 1 when set")
	}
	return nil
}

func validateContainerFileDescriptorLimit(cfg *apigen.ContainerRuntime) error {
	if cfg == nil || !cfg.FileDescriptorLimit.Present {
		return nil
	}
	if cfg.FileDescriptorLimit.Value == 0 {
		return InvalidConfigErrf("container1Spec.runtime.fileDescriptorLimit must be at least 1 when set")
	}
	return nil
}

func validateDefaultVolume(mount *apigen.DefaultVolumeMount) error {
	if mount == nil || mount.ContainerPath == "" {
		return nil
	}
	path, err := cleanContainerPath(mount.ContainerPath)
	if err != nil {
		return InvalidConfigErrf("container1Spec.runtime.defaultVolume.containerPath: %v", err)
	}
	mount.ContainerPath = path
	return nil
}

func validateCustomHostMounts(mounts []apigen.HostMount) error {
	for i := range mounts {
		m := &mounts[i]
		if strings.TrimSpace(m.HostPath) == "" || strings.TrimSpace(m.ContainerPath) == "" {
			return InvalidConfigErrf("container1Spec.runtime.mounts: hostPath and containerPath are both required")
		}
		host := strings.TrimSpace(m.HostPath)
		container := strings.TrimSpace(m.ContainerPath)
		if !filepath.IsAbs(host) {
			return InvalidConfigErrf("container1Spec.runtime.mounts: hostPath must be absolute")
		}
		if filepath.Clean(host) != host || host == "/" {
			return InvalidConfigErrf("container1Spec.runtime.mounts: hostPath must be a clean absolute path")
		}
		cleaned, err := cleanContainerPath(container)
		if err != nil {
			return InvalidConfigErrf("container1Spec.runtime.mounts.containerPath: %v", err)
		}
		if containerHostMountDenied(host) {
			return InvalidConfigErrf("container1Spec.runtime.mounts: host path %q is not allowed", host)
		}
		if !validMountPermission(m.Permission) {
			return InvalidConfigErrf("container1Spec.runtime.mounts: permission is required")
		}
		m.HostPath = host
		m.ContainerPath = cleaned
	}
	return nil
}

func validateCrossDeploymentMounts(mounts []apigen.CrossDeploymentMount) error {
	for i := range mounts {
		mount := &mounts[i]
		if mount.DeploymentID == 0 {
			return InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts: deploymentId is required")
		}
		path, err := cleanContainerPath(mount.ContainerPath)
		if err != nil {
			return InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts.containerPath: %v", err)
		}
		if !validMountPermission(mount.Permission) {
			return InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts: permission is required")
		}
		mount.ContainerPath = path
	}
	return nil
}

func cleanContainerPath(path string) (string, error) {
	path = strings.TrimSpace(path)
	if !filepath.IsAbs(path) || filepath.Clean(path) != path || path == "/" {
		return "", fmt.Errorf("must be a clean absolute path other than root")
	}
	return path, nil
}

func validMountPermission(permission apigen.FilePermission) bool {
	return permission == apigen.FilePermission_FILE_PERMISSION_READ_WRITE || permission == apigen.FilePermission_FILE_PERMISSION_READ_ONLY
}

var deniedContainerHostMountRoots = []string{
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

func containerHostMountDenied(host string) bool {
	host = filepath.Clean(host)
	if host == "/" {
		return true
	}
	for _, root := range deniedContainerHostMountRoots {
		// Mounting a parent exposes the protected tree just as mounting the
		// tree itself does. This is a lexical guardrail; administrators own
		// symlinks and other filesystem aliases on the target node.
		if pathEqualOrUnder(host, root) || pathEqualOrUnder(root, host) {
			return true
		}
	}
	return false
}

func pathEqualOrUnder(path, root string) bool {
	root = filepath.Clean(root)
	return path == root || strings.HasPrefix(path, root+string(filepath.Separator))
}

func resolveAssetMounts(in []apigen.AssetMount, assets AssetResolver) ([]apigen.AssetMount, error) {
	if len(in) == 0 {
		return nil, nil
	}
	if assets == nil {
		return nil, InvalidConfigErrf("container1Spec.runtime.assetMounts: assets cannot be resolved here")
	}
	out := make([]apigen.AssetMount, 0, len(in))
	for _, m := range in {
		path := strings.TrimSpace(m.ContainerPath)
		if !m.Asset.Valid() || path == "" {
			return nil, InvalidConfigErrf("container1Spec.runtime.assetMounts: asset and path are both required")
		}
		if !filepath.IsAbs(path) {
			return nil, InvalidConfigErrf("container1Spec.runtime.assetMounts: path must be absolute")
		}
		cleanPath := filepath.Clean(path)
		if cleanPath != path || cleanPath == "/" || strings.HasSuffix(path, "/") {
			return nil, InvalidConfigErrf("container1Spec.runtime.assetMounts: path must be an absolute file path")
		}
		if !assets.AssetVersionExists(m.Asset.Ref()) {
			return nil, InvalidConfigErrf("container1Spec.runtime.assetMounts: asset %s not found", m.Asset)
		}
		if m.Permission != apigen.FilePermission_FILE_PERMISSION_READ_ONLY && m.Permission != apigen.FilePermission_FILE_PERMISSION_READ_EXECUTE {
			return nil, InvalidConfigErrf("container1Spec.runtime.assetMounts: permission must be READ_ONLY or READ_EXECUTE")
		}
		out = append(out, apigen.AssetMount{Asset: m.Asset, ContainerPath: cleanPath, Permission: m.Permission})
	}
	return out, nil
}

func resolveEnvAssetRefs(scope string, env map[string]apigen.EnvVar, assets AssetResolver) error {
	for key, value := range env {
		if value.Value.Asset == nil {
			continue
		}
		if assets == nil {
			return InvalidConfigErrf("%s.%s: assets cannot be resolved here", scope, key)
		}
		if !assets.AssetVersionExists(value.Value.Asset.Asset.Ref()) {
			return InvalidConfigErrf("%s.%s: asset %s not found", scope, key, value.Value.Asset.Asset)
		}
	}
	return nil
}

// validateEnvVars trims and validates env keys and typed values. Duplicate keys
// after trimming are rejected so the resulting process environment is unambiguous.
func validateEnvVars(scope string, in map[string]apigen.EnvVar) error {
	seen := make(map[string]struct{}, len(in))
	out := make(map[string]apigen.EnvVar, len(in))
	for rawKey, value := range in {
		key := strings.TrimSpace(rawKey)
		if key == "" {
			return InvalidConfigErrf("%s: key is required", scope)
		}
		if _, dup := seen[key]; dup {
			return InvalidConfigErrf("%s: duplicate key %q", scope, key)
		}
		seen[key] = struct{}{}
		set := 0
		if value.Value.Literal != nil {
			set++
		}
		if secret := value.Value.Secret; secret != nil {
			set++
			if !secret.Secret.Valid() {
				return InvalidConfigErrf("%s.%s: secret id and version must be positive", scope, key)
			}
		}
		if plainValue := value.Value.PlainValue; plainValue != nil {
			set++
			if !plainValue.PlainValue.Valid() {
				return InvalidConfigErrf("%s.%s: config id and version must be positive", scope, key)
			}
		}
		if asset := value.Value.Asset; asset != nil {
			set++
			if !asset.Asset.Valid() {
				return InvalidConfigErrf("%s.%s: asset id and version must be positive", scope, key)
			}
		}
		if address := value.Value.Address; address != nil {
			set++
			if address.DeploymentID == 0 {
				return InvalidConfigErrf("%s.%s: addressDeploymentId must be positive", scope, key)
			}
			if address.DeploymentID > uint64(network.MaxDeploymentID) {
				return InvalidConfigErrf("%s.%s: addressDeploymentId must not exceed %d", scope, key, network.MaxDeploymentID)
			}
			if address.SpaceID > uint64(network.MaxSpaceID) {
				return InvalidConfigErrf("%s.%s: addressSpaceId must be between 0 and %d", scope, key, network.MaxSpaceID)
			}
		}
		if set != 1 {
			return InvalidConfigErrf("%s.%s: exactly one of literal, secret, config, asset, or address is required", scope, key)
		}
		out[key] = value
	}
	for key := range in {
		delete(in, key)
	}
	for key, value := range out {
		in[key] = value
	}
	return nil
}

func InvalidConfigErrf(format string, args ...any) error {
	e := InvalidConfigErr
	msg := fmt.Sprintf(format, args...)
	e.InternalErr = msg
	e.DisplayErr = msg
	return e
}

// CertSecret is a secret that an ingress of a spec names as the certificate
// of a hostname.
type CertSecret struct {
	Ref      apigen.ValueRef
	Hostname string
}

// CertSecrets is the secrets the ingress of a spec in its normal form names
// as certificates.
func CertSecrets(spec *apigen.DeploymentSpec) []CertSecret {
	var out []CertSecret
	for i := range spec.Networking.Ingress {
		route := &spec.Networking.Ingress[i]
		https := route.Config.Value.Https
		if https == nil || !https.CertSource.Present || https.CertSource.Value.Value.Secret == nil {
			continue
		}
		out = append(out, CertSecret{Ref: https.CertSource.Value.Value.Secret.Secret.Ref(), Hostname: route.Hostname})
	}
	return out
}

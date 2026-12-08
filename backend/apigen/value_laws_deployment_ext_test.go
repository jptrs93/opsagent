package apigen

import (
	"fmt"
	"slices"
	"strings"
	"testing"
)

const testCommit = "0123456789abcdef0123456789abcdef01234567"

func v4Prefix(length uint32, octets ...byte) IpPrefix {
	return IpPrefix{Value: IpPrefixValueOneof{Ipv4: &IPv4Prefix{Address: IPv4Address{Octets: octets}, PrefixLength: length}}}
}

func v6Prefix(length uint32, head ...byte) IpPrefix {
	octets := make([]byte, 16)
	copy(octets, head)
	return IpPrefix{Value: IpPrefixValueOneof{Ipv6: &IPv6Prefix{Address: IPv6Address{Octets: octets}, PrefixLength: length}}}
}

func passthroughRoute(hostname string, hostPort Maybe[uint32]) Ingress {
	return Ingress{Hostname: hostname, Config: IngressConfig{Value: IngressConfigValueOneof{TlsPassthrough: &TlsPassthroughConfig{HostPort: hostPort, ContainerPort: 8443}}}}
}

// fullDeployment is a deployment of space 3 on node 5 that states a value
// for every part a value law reads, and breaks none.
func fullDeployment() *Deployment {
	return &Deployment{
		ID:      9,
		Name:    "web",
		SpaceID: 3,
		Spec: DeploymentSpec{
			Workload: Workload{Value: WorkloadValueOneof{Container: &ContainerSpec{
				Source: ContainerSource{Value: ContainerSourceValueOneof{NixImageBuild: &NixImageBuild{Repo: "github.com/acme/web", Flake: "nix/flake.nix", Target: ".#image"}}},
				Runtime: ContainerRuntime{
					User: "1000",
					EnvVars: map[string]EnvVar{
						"LITERAL": {Value: EnvVarValueOneof{Literal: &LiteralEnv{Value: "x"}}},
						"SECRET":  {Value: EnvVarValueOneof{Secret: &SecretEnv{Secret: SecretRef{SecretID: 4, Version: 1}}}},
						"PLAIN":   {Value: EnvVarValueOneof{PlainValue: &PlainValueEnv{PlainValue: PlainValueRef{PlainValueID: 5, Version: 2}}}},
						"ASSET":   {Value: EnvVarValueOneof{Asset: &AssetEnv{Asset: AssetRef{AssetID: 6, Version: 3}}}},
						"PEER":    {Value: EnvVarValueOneof{Address: &AddressEnv{DeploymentID: 7, SpaceID: 3}}},
					},
					OverrideCommand:       []string{"/bin/web", "--serve"},
					DefaultVolume:         DefaultVolumeMount{ContainerPath: "/data"},
					CrossDeploymentMounts: []CrossDeploymentMount{{DeploymentID: 7, ContainerPath: "/peer", Permission: FilePermission_FILE_PERMISSION_READ_ONLY}},
					Mounts:                []HostMount{{HostPath: "/srv/web", ContainerPath: "/srv", Permission: FilePermission_FILE_PERMISSION_READ_WRITE}},
					AssetMounts:           []AssetMount{{Asset: AssetRef{AssetID: 6, Version: 3}, ContainerPath: "/etc/web.conf", Permission: FilePermission_FILE_PERMISSION_READ_EXECUTE}},
					DevShmSizeKb:          Some[uint32](64),
					FileDescriptorLimit:   Some[uint32](1024),
					IssuedTlsMount:        Some(IssuedTLSMount{ContainerPath: "/tls", ExtraNames: []string{"web.example.com", "api.space-3.internal", "10.0.0.1"}}),
					Resources:             Some(ContainerResources{MemoryBytes: Some[uint64](256 << 20), CpuMillis: Some[uint32](500), CpuLimitMillis: Some[uint32](1000)}),
				},
				Version:         testCommit,
				UpgradeStrategy: ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER,
				ReadinessSignal: Some(ContainerReadinessSignal{TimeoutSeconds: Some[uint32](30)}),
			}}},
			Networking: NetworkingConfig{
				Mode: NetworkingMode_NETWORKING_MODE_VIRTUAL,
				PortForwarding: []PortForward{
					{Protocol: PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP, HostPort: 2222, ContainerPort: 22, IpFilter: []IpFilter{
						{Mode: IpFilterMode_IP_FILTER_MODE_ALLOW, Prefix: v4Prefix(8, 10, 0, 0, 0)},
						{Mode: IpFilterMode_IP_FILTER_MODE_ALLOW, Prefix: v6Prefix(32, 0x20, 0x01, 0x0d, 0xb8)},
					}},
					{Protocol: PortForwardProtocol_PORT_FORWARD_PROTOCOL_UDP, HostPort: 2222, ContainerPort: 22},
				},
				Ingress: []Ingress{
					{
						Hostname: "web.example.com",
						Listen: []IngressListen{{
							Node:      Some(IngressNode{Value: IngressNodeValueOneof{Specific: &SpecificNode{NodeID: 5}}}),
							Addresses: []IpPrefix{v4Prefix(32, 192, 0, 2, 1)},
						}},
						Config: IngressConfig{Value: IngressConfigValueOneof{Https: &HttpsConfig{
							ContainerPort:       8080,
							PathPrefix:          "/",
							BackendProtocol:     HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_H2C,
							MaxRequestBodyBytes: Some[uint64](1 << 20),
							FlushIntervalMs:     Some[uint32](100),
							CertSource:          Some(CertSource{Value: CertSourceValueOneof{Acme: &AcmeCertSource{Challenge: AcmeChallenge_ACME_CHALLENGE_HTTP_01}}}),
						}}},
					},
					{
						Hostname: "web.example.com",
						Config: IngressConfig{Value: IngressConfigValueOneof{Https: &HttpsConfig{
							ContainerPort:   8081,
							PathPrefix:      "/api",
							BackendProtocol: HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1,
							CertSource:      Some(CertSource{Value: CertSourceValueOneof{Secret: &SecretCertSource{Secret: SecretRef{SecretID: 4, Version: 1}}}}),
						}}},
					},
					passthroughRoute("tls.example.com", Maybe[uint32]{}),
					passthroughRoute("tls.example.com", Some[uint32](8443)),
				},
			},
		},
		Scheduling: DedicatedScheduling(true, 5),
	}
}

func checkOf(d *Deployment) ValueCheck {
	return entity(CoreEntityValueOneof{Deployment: d}).CheckValue()
}

func placeText(p Path) string {
	var b strings.Builder
	for _, s := range p.Steps {
		switch s.Kind {
		case PathStepKind_PATH_STEP_KIND_FIELD:
			fmt.Fprintf(&b, ".%d", s.N)
		case PathStepKind_PATH_STEP_KIND_INDEX:
			fmt.Fprintf(&b, "[%d]", s.N)
		case PathStepKind_PATH_STEP_KIND_MAP_KEY:
			fmt.Fprintf(&b, "{%s}", s.Key)
		case PathStepKind_PATH_STEP_KIND_ALTERNATIVE:
			fmt.Fprintf(&b, "|%d", s.N)
		}
	}
	return b.String()
}

func lawPaths(vs Violations, law Law) []string {
	var out []string
	for i := range vs {
		if vs[i].Law.Law() != law {
			continue
		}
		for _, p := range vs[i].Paths {
			out = append(out, placeText(p))
		}
	}
	return out
}

func notOfTypeAt(c ValueCheck) []string {
	out := make([]string, len(c.NotOfType))
	for i := range c.NotOfType {
		out[i] = placeText(c.NotOfType[i])
	}
	return out
}

func container(d *Deployment) *ContainerSpec { return d.Spec.Workload.Value.Container }

func recreate(d *Deployment) {
	container(d).UpgradeStrategy = ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE
	container(d).ReadinessSignal = Maybe[ContainerReadinessSignal]{}
}

func TestAFullDeploymentBreaksNoValueLaw(t *testing.T) {
	if c := checkOf(fullDeployment()); !c.OK() {
		t.Fatalf("laws = %v, not of type = %v", lawsOf(c.Laws), notOfTypeAt(c))
	}
	stopped := fullDeployment()
	stopped.Scheduling.Running = false
	container(stopped).Version = ""
	container(stopped).UpgradeStrategy = ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE
	container(stopped).ReadinessSignal = Maybe[ContainerReadinessSignal]{}
	stopped.Spec.Networking = NetworkingConfig{Mode: NetworkingMode_NETWORKING_MODE_HOST}
	if c := checkOf(stopped); !c.OK() {
		t.Fatalf("a stopped deployment in host mode: laws = %v, not of type = %v", lawsOf(c.Laws), notOfTypeAt(c))
	}
}

func TestEachValueLawOfADeploymentBrokenOnce(t *testing.T) {
	cases := []struct {
		name  string
		edit  func(d *Deployment)
		law   Law
		paths []string
	}{
		{"no name", func(d *Deployment) { d.Name = "" }, LawNonEmptyStringNotEmpty, []string{".2"}},
		{"running with no version", func(d *Deployment) { container(d).Version = "" }, LawDeploymentRunningNeedsVersion, []string{".4.1|1.3"}},
		{"an internal name of another space", func(d *Deployment) { container(d).Runtime.IssuedTlsMount.Value.ExtraNames[1] = "api.space-4.internal" },
			LawDeploymentIssuedNamesInOwnZone, []string{".4.1|1.2.11.2[1]"}},
		{"a listen selector of another node", func(d *Deployment) { d.Spec.Networking.Ingress[0].Listen[0].Node.Value.Value.Specific.NodeID = 6 },
			LawDeploymentListenNodeIsOwnNode, []string{".4.2.3[0].2[0].1|2.1"}},
		{"space 0", func(d *Deployment) {
			d.SpaceID = 0
			container(d).Runtime.IssuedTlsMount = Maybe[IssuedTLSMount]{}
		}, LawDeploymentNotInSpaceZero, []string{".3"}},
		{"two nodes", func(d *Deployment) { d.Scheduling = DedicatedScheduling(true, 5, 6) }, LawDedicatedNodesSchedulingExactlyOneNode, []string{".5.2|1.1"}},

		{"no repository", func(d *Deployment) { container(d).Source.Value.NixImageBuild.Repo = "" }, LawNixImageBuildRepoNotEmpty, []string{".4.1|1.1|1.1"}},
		{"a flake path that is not clean", func(d *Deployment) { container(d).Source.Value.NixImageBuild.Flake = "./nix/flake.nix" }, LawNixImageBuildFlakePath, []string{".4.1|1.1|1.2"}},
		{"a flake path above the repository", func(d *Deployment) { container(d).Source.Value.NixImageBuild.Flake = "../flake.nix" }, LawNixImageBuildFlakePath, nil},
		{"a flake path of another file", func(d *Deployment) { container(d).Source.Value.NixImageBuild.Flake = "nix/default.nix" }, LawNixImageBuildFlakePath, nil},
		{"no flake path", func(d *Deployment) { container(d).Source.Value.NixImageBuild.Flake = "" }, LawNixImageBuildFlakePath, nil},
		{"a target that is no local selector", func(d *Deployment) { container(d).Source.Value.NixImageBuild.Target = "github:acme/web#image" }, LawNixImageBuildTargetIsLocalSelector, []string{".4.1|1.1|1.3"}},
		{"a branch as the version of a Nix source", func(d *Deployment) { container(d).Version = "main" }, LawContainerSpecNixVersionIsCommit, []string{".4.1|1.3"}},
		{"no image", func(d *Deployment) {
			container(d).Source = ContainerSource{Value: ContainerSourceValueOneof{RemoteImage: &RemoteImage{}}}
		}, LawRemoteImageImageNotEmpty, []string{".4.1|1.1|2.1"}},

		{"the readiness key under rollover", func(d *Deployment) {
			container(d).Runtime.EnvVars["OPENDEPLOY_READINESS_SOCK_PATH"] = EnvVar{Value: EnvVarValueOneof{Literal: &LiteralEnv{}}}
		}, LawContainerSpecReadinessEnvKeyReserved, []string{".4.1|1.2.2{OPENDEPLOY_READINESS_SOCK_PATH}"}},
		{"a readiness signal under recreate", func(d *Deployment) {
			container(d).UpgradeStrategy = ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE
		}, LawContainerSpecReadinessOnlyWithRollover, []string{".4.1|1.5"}},
		{"a readiness timeout of 0", func(d *Deployment) { container(d).ReadinessSignal.Value.TimeoutSeconds = Some[uint32](0) }, LawPositiveU32Positive, []string{".4.1|1.5.1"}},

		{"an empty environment key", func(d *Deployment) {
			container(d).Runtime.EnvVars[""] = EnvVar{Value: EnvVarValueOneof{Literal: &LiteralEnv{}}}
		}, LawEnvKeyNotEmpty, []string{".4.1|1.2.2{}"}},
		{"an environment key with a trailing space", func(d *Deployment) {
			container(d).Runtime.EnvVars["KEY "] = EnvVar{Value: EnvVarValueOneof{Literal: &LiteralEnv{}}}
		}, LawEnvKeyTrimmed, []string{".4.1|1.2.2{KEY }"}},
		{"a secret pin of version 0", func(d *Deployment) {
			container(d).Runtime.EnvVars["SECRET"] = EnvVar{Value: EnvVarValueOneof{Secret: &SecretEnv{Secret: SecretRef{SecretID: 4}}}}
		}, LawPositiveU32Positive, []string{".4.1|1.2.2{SECRET}|2.1.2"}},
		{"an asset pin of version 0 in the environment", func(d *Deployment) {
			container(d).Runtime.EnvVars["ASSET"] = EnvVar{Value: EnvVarValueOneof{Asset: &AssetEnv{Asset: AssetRef{AssetID: 6}}}}
		}, LawPositiveU32Positive, []string{".4.1|1.2.2{ASSET}|4.2.2"}},
		{"an empty command argument", func(d *Deployment) { container(d).Runtime.OverrideCommand = []string{"/bin/web", "", " --serve"} },
			LawContainerRuntimeCommandArgsNormal, []string{".4.1|1.2.3[1]", ".4.1|1.2.3[2]"}},
		{"a relative default volume path", func(d *Deployment) { container(d).Runtime.DefaultVolume.ContainerPath = "data" }, LawDefaultVolumeMountContainerPathClean, []string{".4.1|1.2.5.1"}},
		{"a cross-deployment mount at the root", func(d *Deployment) { container(d).Runtime.CrossDeploymentMounts[0].ContainerPath = "/" }, LawContainerPathCleanAbsolute, []string{".4.1|1.2.6[0].2"}},
		{"a cross-deployment mount that executes", func(d *Deployment) {
			container(d).Runtime.CrossDeploymentMounts[0].Permission = FilePermission_FILE_PERMISSION_READ_EXECUTE
		}, LawCrossDeploymentMountPermissionReadWriteOrReadOnly, []string{".4.1|1.2.6[0].3"}},
		{"a host path that is not clean", func(d *Deployment) { container(d).Runtime.Mounts[0].HostPath = "/srv//web" }, LawHostPathCleanAbsolute, []string{".4.1|1.2.7[0].1"}},
		{"a protected host path", func(d *Deployment) { container(d).Runtime.Mounts[0].HostPath = "/etc/web" }, LawDeploymentProtectedHostPathsReserved, []string{".4.1|1.2.7[0].1"}},
		{"a parent of a protected host path", func(d *Deployment) { container(d).Runtime.Mounts[0].HostPath = "/var/lib" }, LawDeploymentProtectedHostPathsReserved, nil},
		{"a host mount with a trailing slash in the container", func(d *Deployment) { container(d).Runtime.Mounts[0].ContainerPath = "/srv/" }, LawContainerPathCleanAbsolute, []string{".4.1|1.2.7[0].2"}},
		{"a host mount that executes", func(d *Deployment) {
			container(d).Runtime.Mounts[0].Permission = FilePermission_FILE_PERMISSION_READ_EXECUTE
		},
			LawHostMountPermissionReadWriteOrReadOnly, []string{".4.1|1.2.7[0].3"}},
		{"an asset mount that is written", func(d *Deployment) {
			container(d).Runtime.AssetMounts[0].Permission = FilePermission_FILE_PERMISSION_READ_WRITE
		},
			LawAssetMountPermissionReadOnlyOrExecute, []string{".4.1|1.2.8[0].3"}},
		{"an asset mount of version 0", func(d *Deployment) { container(d).Runtime.AssetMounts[0].Asset.Version = 0 }, LawPositiveU32Positive, []string{".4.1|1.2.8[0].1.2"}},
		{"an asset mount with surrounding space", func(d *Deployment) { container(d).Runtime.AssetMounts[0].ContainerPath = " /etc/web.conf" }, LawContainerPathCleanAbsolute, []string{".4.1|1.2.8[0].2"}},
		{"a dev shm size of 0", func(d *Deployment) { container(d).Runtime.DevShmSizeKb = Some[uint32](0) }, LawPositiveU32Positive, []string{".4.1|1.2.9"}},
		{"a file descriptor limit of 0", func(d *Deployment) { container(d).Runtime.FileDescriptorLimit = Some[uint32](0) }, LawPositiveU32Positive, []string{".4.1|1.2.10"}},
		{"resources that state nothing", func(d *Deployment) { container(d).Runtime.Resources = Some(ContainerResources{}) }, LawContainerResourcesStatesAResource, []string{".4.1|1.2.12"}},
		{"memory of 0", func(d *Deployment) { container(d).Runtime.Resources.Value.MemoryBytes = Some[uint64](0) }, LawPositiveU64Positive, []string{".4.1|1.2.12.1"}},
		{"memory below 4 MiB", func(d *Deployment) { container(d).Runtime.Resources.Value.MemoryBytes = Some[uint64](4<<20 - 1) }, LawContainerResourcesMemoryAtLeast4Mib, []string{".4.1|1.2.12.1"}},
		{"a CPU reservation of 0", func(d *Deployment) { container(d).Runtime.Resources.Value.CpuMillis = Some[uint32](0) }, LawPositiveU32Positive, []string{".4.1|1.2.12.2"}},
		{"a CPU limit of 0", func(d *Deployment) { container(d).Runtime.Resources.Value.CpuLimitMillis = Some[uint32](0) }, LawPositiveU32Positive, []string{".4.1|1.2.12.3"}},
		{"a CPU limit below the reservation", func(d *Deployment) { container(d).Runtime.Resources.Value.CpuLimitMillis = Some[uint32](499) }, LawContainerResourcesCpuLimitAtLeastReservation, []string{".4.1|1.2.12.3"}},
		{"a device under rollover", func(d *Deployment) {
			container(d).Runtime.Resources.Value.Devices = []DeviceRequest{{Kind: DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: 1}}
		}, LawContainerSpecDevicesNeedRecreate, []string{".4.1|1.4"}},
		{"a device count of 0", func(d *Deployment) {
			recreate(d)
			container(d).Runtime.Resources.Value.Devices = []DeviceRequest{{Kind: DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: 0}}
		}, LawPositiveU32Positive, []string{".4.1|1.2.12.4[0].2"}},
		{"a kind of device twice", func(d *Deployment) {
			recreate(d)
			container(d).Runtime.Resources.Value.Devices = []DeviceRequest{{Kind: DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: 1}, {Kind: DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: 1}}
		}, LawContainerResourcesDevicesSortedUnique, []string{".4.1|1.2.12.4[1]"}},
		{"an issued TLS mount with no path", func(d *Deployment) { container(d).Runtime.IssuedTlsMount.Value.ContainerPath = "" }, LawContainerPathCleanAbsolute, []string{".4.1|1.2.11.1"}},
		{"extra names with the CA alone", func(d *Deployment) { container(d).Runtime.IssuedTlsMount.Value.CaOnly = true }, LawIssuedTLSMountNoExtraNamesWithCaOnly, []string{".4.1|1.2.11.2"}},
		{"17 extra names", func(d *Deployment) {
			container(d).Runtime.IssuedTlsMount.Value.ExtraNames = slices.Repeat([]string{"a.example.com"}, 17)
		}, LawIssuedTLSMountExtraNamesMax, []string{".4.1|1.2.11.2"}},
		{"an empty extra name", func(d *Deployment) { container(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = "" }, LawIssuedNameNotEmpty, []string{".4.1|1.2.11.2[0]"}},
		{"an extra name of 254 characters", func(d *Deployment) {
			container(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = strings.Repeat("a", 254)
		},
			LawIssuedNameMaxLength, []string{".4.1|1.2.11.2[0]"}},
		{"a wildcard extra name", func(d *Deployment) { container(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = "*.example.com" }, LawIssuedNamePlain, []string{".4.1|1.2.11.2[0]"}},

		{"a port forward in host mode", func(d *Deployment) {
			d.Spec.Networking.Mode, d.Spec.Networking.Ingress = NetworkingMode_NETWORKING_MODE_HOST, nil
		}, LawNetworkingConfigPortForwardingNeedsVirtual, []string{".4.2.2"}},
		{"an ingress route in host mode", func(d *Deployment) {
			d.Spec.Networking.Mode, d.Spec.Networking.PortForwarding = NetworkingMode_NETWORKING_MODE_HOST, nil
		}, LawNetworkingConfigIngressNeedsVirtual, []string{".4.2.3"}},
		{"two forwards of one host port", func(d *Deployment) {
			d.Spec.Networking.PortForwarding[1].Protocol = PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP
		}, LawNetworkingConfigPortForwardsDistinct, []string{".4.2.2[0]", ".4.2.2[1]"}},
		{"two passthrough routes of one port", func(d *Deployment) {
			d.Spec.Networking.Ingress[3].Config.Value.TlsPassthrough.HostPort = Some[uint32](443)
		},
			LawNetworkingConfigPassthroughRoutesDistinct, []string{".4.2.3[2]", ".4.2.3[3]"}},
		{"two HTTPS routes of one path", func(d *Deployment) { d.Spec.Networking.Ingress[1].Config.Value.Https.PathPrefix = "/" },
			LawNetworkingConfigHttpsRoutesDistinct, []string{".4.2.3[0]", ".4.2.3[1]"}},
		{"HTTPS and passthrough of one hostname on 443", func(d *Deployment) { d.Spec.Networking.Ingress[2].Hostname = "web.example.com" },
			LawNetworkingConfigOneKindPerHostname, []string{".4.2.3[0]", ".4.2.3[1]", ".4.2.3[2]"}},
		{"two ACME challenges of one hostname", func(d *Deployment) {
			d.Spec.Networking.Ingress[1].Config.Value.Https.CertSource = Some(CertSource{Value: CertSourceValueOneof{Acme: &AcmeCertSource{Challenge: AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01}}})
		}, LawNetworkingConfigAcmeMethodPerHostname, []string{".4.2.3[0]", ".4.2.3[1]"}},

		{"a host port of 0", func(d *Deployment) { d.Spec.Networking.PortForwarding[0].HostPort = 0 }, LawPortInRange, []string{".4.2.2[0].2"}},
		{"a container port above 65535", func(d *Deployment) { d.Spec.Networking.PortForwarding[0].ContainerPort = 65536 }, LawPortInRange, []string{".4.2.2[0].3"}},
		{"a deny filter", func(d *Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Mode = IpFilterMode_IP_FILTER_MODE_DENY
		},
			LawIpFilterDenyNotSupported, []string{".4.2.2[0].4[0].1"}},
		{"a filter entry twice", func(d *Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[1].Prefix = v4Prefix(8, 10, 0, 0, 0)
		}, LawPortForwardIpFilterDistinct, []string{".4.2.2[0].4[0]", ".4.2.2[0].4[1]"}},
		{"an IPv4 prefix of 33 bits", func(d *Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = v4Prefix(33, 10, 0, 0, 0)
		},
			LawIPv4PrefixPrefixLengthMax, []string{".4.2.2[0].4[0].2|1.2"}},
		{"an IPv4 prefix with host bits", func(d *Deployment) { d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = v4Prefix(8, 10, 0, 0, 1) },
			LawIPv4PrefixNoHostBits, []string{".4.2.2[0].4[0].2|1.1"}},
		{"an IPv6 prefix of 129 bits", func(d *Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[1].Prefix = v6Prefix(129, 0x20, 0x01)
		},
			LawIPv6PrefixPrefixLengthMax, []string{".4.2.2[0].4[1].2|2.2"}},
		{"an IPv6 prefix with host bits", func(d *Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[1].Prefix = v6Prefix(16, 0x20, 0x01, 0x0d)
		},
			LawIPv6PrefixNoHostBits, []string{".4.2.2[0].4[1].2|2.1"}},
		{"an IPv4-mapped IPv6 prefix", func(d *Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[1].Prefix = v6Prefix(128, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 10, 0, 0, 1)
		}, LawIPv6PrefixNotIpv4Mapped, []string{".4.2.2[0].4[1].2|2.1"}},

		{"no hostname", func(d *Deployment) { d.Spec.Networking.Ingress[2].Hostname = "" }, LawHostnameNotEmpty, []string{".4.2.3[2].1"}},
		{"a hostname in upper case", func(d *Deployment) { d.Spec.Networking.Ingress[2].Hostname = "TLS.example.com" }, LawHostnameCanonical, []string{".4.2.3[2].1"}},
		{"a hostname with a trailing dot", func(d *Deployment) { d.Spec.Networking.Ingress[2].Hostname = "tls.example.com." }, LawHostnameCanonical, nil},
		{"a listen address twice", func(d *Deployment) {
			d.Spec.Networking.Ingress[0].Listen[0].Addresses = []IpPrefix{v4Prefix(32, 192, 0, 2, 1), v4Prefix(32, 192, 0, 2, 1)}
		}, LawIngressListenAddressesDistinct, []string{".4.2.3[0].2[0].2[0]", ".4.2.3[0].2[0].2[1]"}},
		{"a listen address with host bits", func(d *Deployment) { d.Spec.Networking.Ingress[0].Listen[0].Addresses[0] = v4Prefix(24, 192, 0, 2, 1) },
			LawIPv4PrefixNoHostBits, []string{".4.2.3[0].2[0].2[0]|1.1"}},
		{"a passthrough host port of 53", func(d *Deployment) {
			d.Spec.Networking.Ingress[3].Config.Value.TlsPassthrough.HostPort = Some[uint32](53)
		},
			LawTlsPassthroughConfigHostPortNotReserved, []string{".4.2.3[3].3|1.1"}},
		{"a passthrough host port of 80", func(d *Deployment) {
			d.Spec.Networking.Ingress[3].Config.Value.TlsPassthrough.HostPort = Some[uint32](80)
		},
			LawTlsPassthroughConfigHostPortNotReserved, nil},
		{"a passthrough host port of 0", func(d *Deployment) {
			d.Spec.Networking.Ingress[3].Hostname = "other.example.com"
			d.Spec.Networking.Ingress[3].Config.Value.TlsPassthrough.HostPort = Some[uint32](0)
		}, LawPortInRange, []string{".4.2.3[3].3|1.1"}},
		{"a passthrough container port of 0", func(d *Deployment) { d.Spec.Networking.Ingress[3].Config.Value.TlsPassthrough.ContainerPort = 0 }, LawPortInRange, []string{".4.2.3[3].3|1.2"}},
		{"an HTTPS container port of 0", func(d *Deployment) { d.Spec.Networking.Ingress[0].Config.Value.Https.ContainerPort = 0 }, LawPortInRange, []string{".4.2.3[0].3|2.1"}},
		{"an empty path prefix", func(d *Deployment) { d.Spec.Networking.Ingress[1].Config.Value.Https.PathPrefix = "" }, LawHttpsConfigPathPrefixNormal, []string{".4.2.3[1].3|2.2"}},
		{"a path prefix with a trailing slash", func(d *Deployment) { d.Spec.Networking.Ingress[1].Config.Value.Https.PathPrefix = "/api/" }, LawHttpsConfigPathPrefixNormal, nil},
		{"a path prefix with a query", func(d *Deployment) { d.Spec.Networking.Ingress[1].Config.Value.Https.PathPrefix = "/api?x" }, LawHttpsConfigPathPrefixNormal, nil},
		{"a maximum body of 0", func(d *Deployment) {
			d.Spec.Networking.Ingress[0].Config.Value.Https.MaxRequestBodyBytes = Some[uint64](0)
		}, LawPositiveU64Positive, []string{".4.2.3[0].3|2.5"}},
		{"a flush interval of 0", func(d *Deployment) { d.Spec.Networking.Ingress[0].Config.Value.Https.FlushIntervalMs = Some[uint32](0) }, LawPositiveU32Positive, []string{".4.2.3[0].3|2.6"}},
		{"a certificate secret of version 0", func(d *Deployment) {
			d.Spec.Networking.Ingress[1].Config.Value.Https.CertSource.Value.Value.Secret.Secret.Version = 0
		},
			LawPositiveU32Positive, []string{".4.2.3[1].3|2.7|2.1.2"}},
	}
	for _, c := range cases {
		d := fullDeployment()
		c.edit(d)
		check := checkOf(d)
		if got := lawsOf(check.Laws); !slices.Equal(got, []string{c.law.String()}) || len(check.NotOfType) != 0 {
			t.Errorf("%s: laws = %v, not of type = %v, want %s alone", c.name, got, notOfTypeAt(check), c.law)
			continue
		}
		if c.paths == nil {
			continue
		}
		if got := lawPaths(check.Laws, c.law); !slices.Equal(got, c.paths) {
			t.Errorf("%s: paths = %v, want %v", c.name, got, c.paths)
		}
	}
}

func TestADeploymentWithADeviceUnderRecreateBreaksNoValueLaw(t *testing.T) {
	d := fullDeployment()
	recreate(d)
	container(d).Runtime.Resources = Some(ContainerResources{Devices: []DeviceRequest{{Kind: DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: 2}}})
	if c := checkOf(d); !c.OK() {
		t.Fatalf("laws = %v, not of type = %v", lawsOf(c.Laws), notOfTypeAt(c))
	}
	container(d).Runtime.Resources.Value.Devices[0].Kind = 9
	if c := checkOf(d); len(c.Laws) != 0 || !slices.Equal(notOfTypeAt(c), []string{".4.1|1.2.12.4[0].1"}) {
		t.Fatalf("a kind that is no case: laws = %v, not of type = %v", lawsOf(c.Laws), notOfTypeAt(c))
	}
}

func TestADeploymentValueThatIsNotOfItsType(t *testing.T) {
	cases := []struct {
		name string
		edit func(d *Deployment)
		path string
	}{
		{"no workload", func(d *Deployment) { d.Spec.Workload = Workload{}; d.Scheduling.Running = false }, ".4.1"},
		{"no source", func(d *Deployment) { container(d).Source = ContainerSource{} }, ".4.1|1.1"},
		{"an upgrade strategy that is no case", func(d *Deployment) { container(d).UpgradeStrategy = 3 }, ".4.1|1.4"},
		{"no upgrade strategy", func(d *Deployment) { container(d).UpgradeStrategy = 0 }, ".4.1|1.4"},
		{"no backend protocol", func(d *Deployment) { d.Spec.Networking.Ingress[0].Config.Value.Https.BackendProtocol = 0 }, ".4.2.3[0].3|2.4"},
		{"no challenge", func(d *Deployment) {
			d.Spec.Networking.Ingress[0].Config.Value.Https.CertSource.Value.Value.Acme.Challenge = 0
		}, ".4.2.3[0].3|2.7|1.1"},
		{"an environment variable with no value", func(d *Deployment) { container(d).Runtime.EnvVars["LITERAL"] = EnvVar{} }, ".4.1|1.2.2{LITERAL}"},
		{"a mount with no permission", func(d *Deployment) { container(d).Runtime.Mounts[0].Permission = 0 }, ".4.1|1.2.7[0].3"},
		{"an asset mount permission that is no case", func(d *Deployment) { container(d).Runtime.AssetMounts[0].Permission = 4 }, ".4.1|1.2.8[0].3"},
		{"no networking mode", func(d *Deployment) { d.Spec.Networking.Mode = 0 }, ".4.2.1"},
		{"no protocol", func(d *Deployment) { d.Spec.Networking.PortForwarding[1].Protocol = 0 }, ".4.2.2[1].1"},
		{"no filter mode", func(d *Deployment) { d.Spec.Networking.PortForwarding[0].IpFilter[0].Mode = 0 }, ".4.2.2[0].4[0].1"},
		{"a filter with no prefix", func(d *Deployment) { d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = IpPrefix{} }, ".4.2.2[0].4[0].2"},
		{"an IPv4 address of three octets", func(d *Deployment) { d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = v4Prefix(8, 10, 0, 0) }, ".4.2.2[0].4[0].2|1.1.1"},
		{"a listen selector with a node of no kind", func(d *Deployment) { d.Spec.Networking.Ingress[0].Listen[0].Node = Some(IngressNode{}) }, ".4.2.3[0].2[0].1"},
		{"a route with no config", func(d *Deployment) { d.Spec.Networking.Ingress[2].Config = IngressConfig{} }, ".4.2.3[2].3"},
		{"a backend protocol that is no case", func(d *Deployment) { d.Spec.Networking.Ingress[0].Config.Value.Https.BackendProtocol = 3 }, ".4.2.3[0].3|2.4"},
		{"a certificate source of no kind", func(d *Deployment) { d.Spec.Networking.Ingress[1].Config.Value.Https.CertSource = Some(CertSource{}) }, ".4.2.3[1].3|2.7"},
		{"a challenge that is no case", func(d *Deployment) {
			d.Spec.Networking.Ingress[0].Config.Value.Https.CertSource.Value.Value.Acme.Challenge = 3
		}, ".4.2.3[0].3|2.7|1.1"},
		{"no placement", func(d *Deployment) { d.Scheduling.Placement = Placement{} }, ".5.2"},
	}
	for _, c := range cases {
		d := fullDeployment()
		c.edit(d)
		check := checkOf(d)
		if got := notOfTypeAt(check); len(check.Laws) != 0 || !slices.Equal(got, []string{c.path}) {
			t.Errorf("%s: not of type = %v, laws = %v, want %s alone", c.name, got, lawsOf(check.Laws), c.path)
		}
	}
}

func TestADeploymentOfTheProxyIsADeploymentOfAUser(t *testing.T) {
	netproxy := &Deployment{
		ID:      2,
		SpaceID: 3,
		Name:    "opendeploy-net",
		Spec: DeploymentSpec{
			Workload: Workload{Value: WorkloadValueOneof{Container: &ContainerSpec{
				Source:          ContainerSource{Value: ContainerSourceValueOneof{RemoteImage: &RemoteImage{Image: "opendeploy-net"}}},
				Runtime:         ContainerRuntime{Mounts: []HostMount{{HostPath: "/var/lib/opendeploy/netproxy", ContainerPath: "/var/lib/opendeploy/netproxy", Permission: FilePermission_FILE_PERMISSION_READ_ONLY}}},
				Version:         "v0.0.643",
				UpgradeStrategy: ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
			}}},
			Networking: NetworkingConfig{Mode: NetworkingMode_NETWORKING_MODE_VIRTUAL},
		},
		Scheduling: DedicatedScheduling(true, 1),
	}
	if got := lawsOf(checkOf(netproxy).Laws); !slices.Equal(got, []string{LawDeploymentProtectedHostPathsReserved.String()}) {
		t.Fatalf("laws = %v, want the protected host paths alone", got)
	}
	netproxy.SpaceID = 0
	want := []string{LawDeploymentProtectedHostPathsReserved.String(), LawDeploymentNotInSpaceZero.String()}
	slices.Sort(want)
	if got := lawsOf(checkOf(netproxy).Laws); !slices.Equal(got, want) {
		t.Fatalf("in space 0: laws = %v, want %v", got, want)
	}
}

func TestTheReferencesOfADeployment(t *testing.T) {
	var got []string
	for _, r := range entity(CoreEntityValueOneof{Deployment: fullDeployment()}).References() {
		got = append(got, fmt.Sprintf("%d:%d %s %s", r.Type, r.ID, r.Law, placeText(r.At.Path())))
	}
	want := []string{
		fmt.Sprintf("%d:3 %s .3", CoreEntityType_CORE_ENTITY_SPACE, LawDeploymentSpaceIdExists),
		fmt.Sprintf("%d:5 %s .5.2|1.1[0]", CoreEntityType_CORE_ENTITY_NODE, LawDedicatedNodesSchedulingNodesExists),
		fmt.Sprintf("%d:5 %s .4.2.3[0].2[0].1|2.1", CoreEntityType_CORE_ENTITY_NODE, LawSpecificNodeNodeIdExists),
		fmt.Sprintf("%d:7 %s .4.1|1.2.2{PEER}|5.1", CoreEntityType_CORE_ENTITY_DEPLOYMENT, LawAddressEnvDeploymentIdExists),
		fmt.Sprintf("%d:3 %s .4.1|1.2.2{PEER}|5.2", CoreEntityType_CORE_ENTITY_SPACE, LawAddressEnvSpaceIdExists),
		fmt.Sprintf("%d:7 %s .4.1|1.2.6[0].1", CoreEntityType_CORE_ENTITY_DEPLOYMENT, LawCrossDeploymentMountDeploymentIdExists),
		fmt.Sprintf("%d:4 %s .4.2.3[1].3|2.7|2.1.1", CoreEntityType_CORE_ENTITY_SECRET, LawSecretRefSecretIdExists),
		fmt.Sprintf("%d:6 %s .4.1|1.2.2{ASSET}|4.2.1", CoreEntityType_CORE_ENTITY_ASSET, LawAssetRefAssetIdExists),
		fmt.Sprintf("%d:5 %s .4.1|1.2.2{PLAIN}|3.1.1", CoreEntityType_CORE_ENTITY_PLAIN_VALUE, LawPlainValueRefPlainValueIdExists),
		fmt.Sprintf("%d:4 %s .4.1|1.2.2{SECRET}|2.1.1", CoreEntityType_CORE_ENTITY_SECRET, LawSecretRefSecretIdExists),
		fmt.Sprintf("%d:6 %s .4.1|1.2.8[0].1.1", CoreEntityType_CORE_ENTITY_ASSET, LawAssetRefAssetIdExists),
	}
	if !slices.Equal(got, want) {
		t.Fatalf("references =\n%s\nwant\n%s", strings.Join(got, "\n"), strings.Join(want, "\n"))
	}
}

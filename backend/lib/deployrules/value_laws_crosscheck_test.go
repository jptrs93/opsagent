package deployrules

import (
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// The value check of apigen against the rules it replaces: the generated
// validation, CheckShape and the normal form of a spec.

func crossDeployment() *apigen.Deployment {
	return &apigen.Deployment{
		ID:      9,
		Name:    "web",
		SpaceID: 3,
		Spec: apigen.DeploymentSpec{
			Workload: containerWorkload(&apigen.ContainerSpec{
				Source: nixSourceOf("github.com/acme/web", "nix/flake.nix", ".#image"),
				Runtime: apigen.ContainerRuntime{
					EnvVars: map[string]apigen.EnvVar{
						"LITERAL": {Value: apigen.EnvVarValueOneof{Literal: &apigen.LiteralEnv{Value: "x"}}},
						"SECRET":  {Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{SecretID: 4, Version: 1}}}},
						"PEER":    {Value: apigen.EnvVarValueOneof{Address: &apigen.AddressEnv{DeploymentID: 7, SpaceID: 3}}},
					},
					OverrideCommand:       []string{"/bin/web", "--serve"},
					DefaultVolume:         apigen.DefaultVolumeMount{ContainerPath: "/data"},
					CrossDeploymentMounts: []apigen.CrossDeploymentMount{{DeploymentID: 7, ContainerPath: "/peer", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}},
					Mounts:                []apigen.HostMount{{HostPath: "/srv/web", ContainerPath: "/srv", Permission: apigen.FilePermission_FILE_PERMISSION_READ_WRITE}},
					AssetMounts:           []apigen.AssetMount{{Asset: apigen.AssetRef{AssetID: 6, Version: 3}, ContainerPath: "/etc/web.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}},
					DevShmSizeKb:          apigen.Some[uint32](64),
					FileDescriptorLimit:   apigen.Some[uint32](1024),
					IssuedTlsMount:        apigen.Some(apigen.IssuedTLSMount{ContainerPath: "/tls", ExtraNames: []string{"web.example.com"}}),
				},
				Version:         testNixCommit,
				UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER,
				ReadinessSignal: apigen.Some(apigen.ContainerReadinessSignal{TimeoutSeconds: apigen.Some[uint32](30)}),
			}),
			Networking: apigen.NetworkingConfig{
				Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL,
				PortForwarding: []apigen.PortForward{{
					Protocol: apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP, HostPort: 2222, ContainerPort: 22,
					IpFilter: []apigen.IpFilter{{Mode: apigen.IpFilterMode_IP_FILTER_MODE_ALLOW, Prefix: mustPrefix("10.0.0.0/8")}},
				}},
				Ingress: []apigen.Ingress{
					{
						Hostname: "web.example.com",
						Listen:   []apigen.IngressListen{{Addresses: []apigen.IpPrefix{mustPrefix("192.0.2.1")}}},
						Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{
							ContainerPort:   8080,
							PathPrefix:      "/",
							BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_H2C,
							CertSource:      apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Acme: &apigen.AcmeCertSource{Challenge: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01}}}),
						}}},
					},
					{Hostname: "tls.example.com", Config: tlsPassthrough(apigen.Some[uint32](8443), 8443)},
				},
			},
		},
		Scheduling: apigen.DedicatedScheduling(true, 5),
	}
}

func crossContainer(d *apigen.Deployment) *apigen.ContainerSpec {
	return d.Spec.Workload.Value.Container
}

func crossHTTPS(d *apigen.Deployment) *apigen.HttpsConfig {
	return d.Spec.Networking.Ingress[0].Config.Value.Https
}

func rawPrefix(length uint32, octets ...byte) apigen.IpPrefix {
	return apigen.IpPrefix{Value: apigen.IpPrefixValueOneof{Ipv4: &apigen.IPv4Prefix{Address: apigen.IPv4Address{Octets: octets}, PrefixLength: length}}}
}

// codeAccepts is the answer of the rules that the value check replaces: the
// generated validation, CheckShape, and a spec that is its own normal form.
func codeAccepts(d *apigen.Deployment) bool {
	if d.Validate() != nil || CheckShape(d) != nil {
		return false
	}
	normal, err := ValidateSpecWithResolvers(&d.Spec, anyValue{}, anyValue{}, anyValue{})
	return err == nil && SpecsEqual(normal, &d.Spec)
}

func valueCheckAccepts(d *apigen.Deployment) bool {
	check := (&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: d}}).CheckValue()
	return check.OK()
}

func TestTheValueCheckAgreesWithTheRulesItReplaces(t *testing.T) {
	type edit = func(d *apigen.Deployment)
	accepted := map[string]edit{
		"the deployment as it is": func(d *apigen.Deployment) {},
		"a create":                func(d *apigen.Deployment) { d.ID = 0 },
		"stopped with no version": func(d *apigen.Deployment) { d.Scheduling.Running = false; crossContainer(d).Version = "" },
		"a rollover with no readiness signal": func(d *apigen.Deployment) {
			crossContainer(d).ReadinessSignal = apigen.Maybe[apigen.ContainerReadinessSignal]{}
		},
		"a remote image in host mode": func(d *apigen.Deployment) {
			crossContainer(d).Source, crossContainer(d).Version = remoteSource("ghcr.io/acme/web"), "v1"
			d.Spec.Networking = hostNetworking()
		},
		"no default volume path": func(d *apigen.Deployment) { crossContainer(d).Runtime.DefaultVolume.ContainerPath = "" },
		"an asset mount that executes": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.AssetMounts[0].Permission = apigen.FilePermission_FILE_PERMISSION_READ_EXECUTE
		},
		"a certificate from a secret": func(d *apigen.Deployment) {
			crossHTTPS(d).CertSource = apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Secret: &apigen.SecretCertSource{Secret: apigen.SecretRef{SecretID: 4, Version: 1}}}})
		},
		"a passthrough route on the default port": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[1].Config = tlsPassthrough(apigen.Maybe[uint32]{}, 8443)
		},
		"an IPv6 filter entry": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = mustPrefix("2001:db8::/32")
		},
		"the image of the proxy": func(d *apigen.Deployment) {
			crossContainer(d).Source, crossContainer(d).Version = remoteSource("opendeploy-net"), "v1"
		},
	}
	refused := map[string]edit{
		"no name":       func(d *apigen.Deployment) { d.Name = "" },
		"two nodes":     func(d *apigen.Deployment) { d.Scheduling = apigen.DedicatedScheduling(true, 5, 6) },
		"no node":       func(d *apigen.Deployment) { d.Scheduling = apigen.DedicatedScheduling(true) },
		"no placement":  func(d *apigen.Deployment) { d.Scheduling.Placement = apigen.Placement{} },
		"no workload":   func(d *apigen.Deployment) { d.Spec.Workload = apigen.Workload{}; d.Scheduling.Running = false },
		"no source":     func(d *apigen.Deployment) { crossContainer(d).Source = apigen.ContainerSource{} },
		"no repository": func(d *apigen.Deployment) { crossContainer(d).Source = nixSourceOf("", "flake.nix", "") },
		"no flake":      func(d *apigen.Deployment) { crossContainer(d).Source = nixSourceOf("github.com/acme/web", "", "") },
		"a flake path to clean": func(d *apigen.Deployment) {
			crossContainer(d).Source = nixSourceOf("github.com/acme/web", "./nix//flake.nix", "")
		},
		"a flake above the repo": func(d *apigen.Deployment) {
			crossContainer(d).Source = nixSourceOf("github.com/acme/web", "../flake.nix", "")
		},
		"a flake of another name": func(d *apigen.Deployment) {
			crossContainer(d).Source = nixSourceOf("github.com/acme/web", "nix/default.nix", "")
		},
		"a remote flake target": func(d *apigen.Deployment) {
			crossContainer(d).Source = nixSourceOf("github.com/acme/web", "flake.nix", "github:acme/web#image")
		},
		"a target with a space": func(d *apigen.Deployment) {
			crossContainer(d).Source = nixSourceOf("github.com/acme/web", "flake.nix", ".#image ")
		},
		"a branch as a Nix version":            func(d *apigen.Deployment) { crossContainer(d).Version = "main" },
		"a running Nix source with no version": func(d *apigen.Deployment) { crossContainer(d).Version = "" },
		"no image": func(d *apigen.Deployment) {
			crossContainer(d).Source, crossContainer(d).Version = remoteSource(""), "v1"
		},
		"no upgrade strategy":      func(d *apigen.Deployment) { crossContainer(d).UpgradeStrategy = 0 },
		"no backend protocol":      func(d *apigen.Deployment) { crossHTTPS(d).BackendProtocol = 0 },
		"no ACME challenge":        func(d *apigen.Deployment) { crossHTTPS(d).CertSource.Value.Value.Acme.Challenge = 0 },
		"an upgrade strategy of 9": func(d *apigen.Deployment) { crossContainer(d).UpgradeStrategy = 9 },
		"the readiness key under rollover": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.EnvVars["OPENDEPLOY_READINESS_SOCK_PATH"] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Literal: &apigen.LiteralEnv{}}}
		},
		"a readiness signal under recreate": func(d *apigen.Deployment) {
			crossContainer(d).UpgradeStrategy = apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE
		},
		"a readiness timeout of 0": func(d *apigen.Deployment) {
			crossContainer(d).ReadinessSignal.Value.TimeoutSeconds = apigen.Some[uint32](0)
		},
		"an empty environment key": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.EnvVars[""] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Literal: &apigen.LiteralEnv{}}}
		},
		"an environment key to trim": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.EnvVars[" KEY"] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Literal: &apigen.LiteralEnv{}}}
		},
		"an environment variable with no value": func(d *apigen.Deployment) { crossContainer(d).Runtime.EnvVars["LITERAL"] = apigen.EnvVar{} },
		"a secret pin of version 0": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.EnvVars["SECRET"] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{SecretID: 4}}}}
		},
		"a command argument to trim": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.OverrideCommand = []string{"/bin/web ", "--serve"}
		},
		"an empty command argument":        func(d *apigen.Deployment) { crossContainer(d).Runtime.OverrideCommand = []string{"/bin/web", ""} },
		"a relative default volume":        func(d *apigen.Deployment) { crossContainer(d).Runtime.DefaultVolume.ContainerPath = "data" },
		"a default volume to clean":        func(d *apigen.Deployment) { crossContainer(d).Runtime.DefaultVolume.ContainerPath = "/data/" },
		"a cross mount at the root":        func(d *apigen.Deployment) { crossContainer(d).Runtime.CrossDeploymentMounts[0].ContainerPath = "/" },
		"a cross mount with no permission": func(d *apigen.Deployment) { crossContainer(d).Runtime.CrossDeploymentMounts[0].Permission = 0 },
		"a cross mount that executes": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.CrossDeploymentMounts[0].Permission = apigen.FilePermission_FILE_PERMISSION_READ_EXECUTE
		},
		"a relative host path":    func(d *apigen.Deployment) { crossContainer(d).Runtime.Mounts[0].HostPath = "srv/web" },
		"a host path to clean":    func(d *apigen.Deployment) { crossContainer(d).Runtime.Mounts[0].HostPath = "/srv/web/" },
		"a host path to trim":     func(d *apigen.Deployment) { crossContainer(d).Runtime.Mounts[0].HostPath = " /srv/web" },
		"the root as a host path": func(d *apigen.Deployment) { crossContainer(d).Runtime.Mounts[0].HostPath = "/" },
		"a protected host path": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.Mounts[0].HostPath = "/var/lib/opendeploy/netproxy"
		},
		"a parent of a protected path":        func(d *apigen.Deployment) { crossContainer(d).Runtime.Mounts[0].HostPath = "/var" },
		"a host mount with no container path": func(d *apigen.Deployment) { crossContainer(d).Runtime.Mounts[0].ContainerPath = "" },
		"a host mount that executes": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.Mounts[0].Permission = apigen.FilePermission_FILE_PERMISSION_READ_EXECUTE
		},
		"an asset mount of version 0":   func(d *apigen.Deployment) { crossContainer(d).Runtime.AssetMounts[0].Asset.Version = 0 },
		"an asset mount on a directory": func(d *apigen.Deployment) { crossContainer(d).Runtime.AssetMounts[0].ContainerPath = "/etc/" },
		"an asset mount that is written": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.AssetMounts[0].Permission = apigen.FilePermission_FILE_PERMISSION_READ_WRITE
		},
		"a dev shm size of 0":              func(d *apigen.Deployment) { crossContainer(d).Runtime.DevShmSizeKb = apigen.Some[uint32](0) },
		"a file descriptor limit of 0":     func(d *apigen.Deployment) { crossContainer(d).Runtime.FileDescriptorLimit = apigen.Some[uint32](0) },
		"an issued TLS mount with no path": func(d *apigen.Deployment) { crossContainer(d).Runtime.IssuedTlsMount.Value.ContainerPath = "" },
		"extra names with the CA alone":    func(d *apigen.Deployment) { crossContainer(d).Runtime.IssuedTlsMount.Value.CaOnly = true },
		"17 extra names": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.IssuedTlsMount.Value.ExtraNames = strings.Split(strings.Repeat("a.example.com ", 17), " ")[:17]
		},
		"a wildcard extra name": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = "*.example.com"
		},
		"an extra name to trim": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = "web.example.com "
		},
		"an extra name of 254 letters": func(d *apigen.Deployment) {
			crossContainer(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = strings.Repeat("a", 254)
		},
		"no networking mode": func(d *apigen.Deployment) { d.Spec.Networking.Mode = 0 },
		"a port forward in host mode": func(d *apigen.Deployment) {
			d.Spec.Networking.Mode, d.Spec.Networking.Ingress = apigen.NetworkingMode_NETWORKING_MODE_HOST, nil
		},
		"an ingress route in host mode": func(d *apigen.Deployment) {
			d.Spec.Networking.Mode, d.Spec.Networking.PortForwarding = apigen.NetworkingMode_NETWORKING_MODE_HOST, nil
		},
		"no protocol":               func(d *apigen.Deployment) { d.Spec.Networking.PortForwarding[0].Protocol = 0 },
		"a host port of 0":          func(d *apigen.Deployment) { d.Spec.Networking.PortForwarding[0].HostPort = 0 },
		"a container port of 70000": func(d *apigen.Deployment) { d.Spec.Networking.PortForwarding[0].ContainerPort = 70000 },
		"two forwards of one host port": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding = append(d.Spec.Networking.PortForwarding, apigen.PortForward{
				Protocol: apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP, HostPort: 2222, ContainerPort: 23})
		},
		"a deny filter": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Mode = apigen.IpFilterMode_IP_FILTER_MODE_DENY
		},
		"no filter mode":          func(d *apigen.Deployment) { d.Spec.Networking.PortForwarding[0].IpFilter[0].Mode = 0 },
		"a filter with no prefix": func(d *apigen.Deployment) { d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = apigen.IpPrefix{} },
		"a filter prefix of 33 bits": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = rawPrefix(33, 10, 0, 0, 0)
		},
		"a filter address of 3 octets": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = rawPrefix(8, 10, 0, 0)
		},
		"a filter with host bits": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = rawPrefix(8, 10, 0, 0, 1)
		},
		"an IPv4-mapped filter entry": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter[0].Prefix = apigen.IpPrefix{Value: apigen.IpPrefixValueOneof{Ipv6: &apigen.IPv6Prefix{
				Address: apigen.IPv6Address{Octets: []byte{0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 10, 0, 0, 1}}, PrefixLength: 128}}}
		},
		"a filter entry twice": func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding[0].IpFilter = append(d.Spec.Networking.PortForwarding[0].IpFilter,
				apigen.IpFilter{Mode: apigen.IpFilterMode_IP_FILTER_MODE_ALLOW, Prefix: mustPrefix("10.0.0.0/8")})
		},
		"no hostname":                    func(d *apigen.Deployment) { d.Spec.Networking.Ingress[1].Hostname = "" },
		"a hostname in upper case":       func(d *apigen.Deployment) { d.Spec.Networking.Ingress[1].Hostname = "TLS.example.com" },
		"a hostname with a trailing dot": func(d *apigen.Deployment) { d.Spec.Networking.Ingress[1].Hostname = "tls.example.com." },
		"a hostname with an underscore":  func(d *apigen.Deployment) { d.Spec.Networking.Ingress[1].Hostname = "tls_a.example.com" },
		"a listen node of no kind": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[0].Listen[0].Node = apigen.Some(apigen.IngressNode{})
		},
		"a listen address with host bits": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[0].Listen[0].Addresses[0] = rawPrefix(24, 192, 0, 2, 1)
		},
		"a listen address twice": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[0].Listen[0].Addresses = []apigen.IpPrefix{mustPrefix("192.0.2.1"), mustPrefix("192.0.2.1")}
		},
		"a route with no config": func(d *apigen.Deployment) { d.Spec.Networking.Ingress[1].Config = apigen.IngressConfig{} },
		"a passthrough host port of 53": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[1].Config = tlsPassthrough(apigen.Some[uint32](53), 8443)
		},
		"a passthrough host port of 80": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[1].Config = tlsPassthrough(apigen.Some[uint32](80), 8443)
		},
		"a passthrough host port of 0": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[1].Config = tlsPassthrough(apigen.Some[uint32](0), 8443)
		},
		"a passthrough container port of 0": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[1].Config = tlsPassthrough(apigen.Some[uint32](8443), 0)
		},
		"two passthrough routes of one port": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress = append(d.Spec.Networking.Ingress, d.Spec.Networking.Ingress[1])
		},
		"two HTTPS routes of one path": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress = append(d.Spec.Networking.Ingress, d.Spec.Networking.Ingress[0])
		},
		"HTTPS and passthrough of one hostname on 443": func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[1] = apigen.Ingress{Hostname: "web.example.com", Config: tlsPassthrough(apigen.Maybe[uint32]{}, 8443)}
		},
		"an HTTPS container port of 0":        func(d *apigen.Deployment) { crossHTTPS(d).ContainerPort = 0 },
		"an empty path prefix":                func(d *apigen.Deployment) { crossHTTPS(d).PathPrefix = "" },
		"a relative path prefix":              func(d *apigen.Deployment) { crossHTTPS(d).PathPrefix = "api" },
		"a path prefix with a trailing slash": func(d *apigen.Deployment) { crossHTTPS(d).PathPrefix = "/api/" },
		"a path prefix with a fragment":       func(d *apigen.Deployment) { crossHTTPS(d).PathPrefix = "/api#x" },
		"a path prefix to clean":              func(d *apigen.Deployment) { crossHTTPS(d).PathPrefix = "/api/../x" },
		"a backend protocol of 9":             func(d *apigen.Deployment) { crossHTTPS(d).BackendProtocol = 9 },
		"a maximum body of 0":                 func(d *apigen.Deployment) { crossHTTPS(d).MaxRequestBodyBytes = apigen.Some[uint64](0) },
		"a flush interval of 0":               func(d *apigen.Deployment) { crossHTTPS(d).FlushIntervalMs = apigen.Some[uint32](0) },
		"a certificate source of no kind":     func(d *apigen.Deployment) { crossHTTPS(d).CertSource = apigen.Some(apigen.CertSource{}) },
		"a challenge of 9":                    func(d *apigen.Deployment) { crossHTTPS(d).CertSource.Value.Value.Acme.Challenge = 9 },
		"a certificate secret of version 0": func(d *apigen.Deployment) {
			crossHTTPS(d).CertSource = apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Secret: &apigen.SecretCertSource{Secret: apigen.SecretRef{SecretID: 4}}}})
		},
	}
	for name, change := range accepted {
		d := crossDeployment()
		change(d)
		if !codeAccepts(d) {
			t.Errorf("%s: the rules of today refuse it", name)
		}
		if check := (&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: d}}).CheckValue(); !check.OK() {
			t.Errorf("%s: the value check refuses it: %+v", name, check)
		}
	}
	for name, change := range refused {
		d := crossDeployment()
		change(d)
		if codeAccepts(d) {
			t.Errorf("%s: the rules of today accept it", name)
		}
		if valueCheckAccepts(d) {
			t.Errorf("%s: the value check accepts it", name)
		}
	}
}

// Where the value check and the rules of today differ, each by the decision
// or the classing that makes it so.
func TestWhereTheValueCheckDiffersFromTheRulesOfToday(t *testing.T) {
	cases := []struct {
		reason     string
		name       string
		change     func(d *apigen.Deployment)
		code, hand bool
	}{
		{"a running deployment states a version on every write", "a running remote image with no version", func(d *apigen.Deployment) {
			crossContainer(d).Source, crossContainer(d).Version = remoteSource("ghcr.io/acme/web"), ""
		}, true, false},

		{"lengths count characters", "an extra name of 200 two-byte characters", func(d *apigen.Deployment) {
			crossContainer(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = strings.Repeat("é", 200)
		}, false, true},

		{"a reference to nothing is access, not a law", "node 0", func(d *apigen.Deployment) { d.Scheduling = apigen.DedicatedScheduling(true, 0) }, false, true},
		{"a reference to nothing is access, not a law", "a space above 16 bits", func(d *apigen.Deployment) { d.SpaceID = 70000 }, false, true},
		{"a reference to nothing is access, not a law", "secret 0", func(d *apigen.Deployment) {
			crossContainer(d).Runtime.EnvVars["SECRET"] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{Version: 1}}}}
		}, false, true},
		{"a reference to nothing is access, not a law", "asset 0 in a mount", func(d *apigen.Deployment) { crossContainer(d).Runtime.AssetMounts[0].Asset.AssetID = 0 }, false, true},
		{"a reference to nothing is access, not a law", "a mount of deployment 0", func(d *apigen.Deployment) { crossContainer(d).Runtime.CrossDeploymentMounts[0].DeploymentID = 0 }, false, true},
		{"a reference to nothing is access, not a law", "the address of deployment 0", func(d *apigen.Deployment) {
			crossContainer(d).Runtime.EnvVars["PEER"] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Address: &apigen.AddressEnv{SpaceID: 3}}}
		}, false, true},
		{"a reference to nothing is access, not a law", "the address of a deployment above 24 bits", func(d *apigen.Deployment) {
			crossContainer(d).Runtime.EnvVars["PEER"] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Address: &apigen.AddressEnv{DeploymentID: 1 << 30, SpaceID: 3}}}
		}, false, true},
		{"a reference to nothing is access, not a law", "a listen selector of node 0", func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[0].Listen[0].Node = apigen.Some(apigen.IngressNode{Value: apigen.IngressNodeValueOneof{Specific: &apigen.SpecificNode{}}})
		}, false, true},

		{"a rule of the group, not a law", "a create with a volume id", func(d *apigen.Deployment) { d.ID, d.VolumeID = 0, apigen.Some[uint64](4) }, false, true},

		{"a value law that the engine checks today", "a listen selector of another node", func(d *apigen.Deployment) {
			d.Spec.Networking.Ingress[0].Listen[0].Node = apigen.Some(apigen.IngressNode{Value: apigen.IngressNodeValueOneof{Specific: &apigen.SpecificNode{NodeID: 6}}})
		}, true, false},
		{"a value law that the engine checks today", "an internal name of another space", func(d *apigen.Deployment) {
			crossContainer(d).Runtime.IssuedTlsMount.Value.ExtraNames[0] = "api.space-4.internal"
		}, true, false},
		{"a value law that the engine checks today", "two ACME challenges of one hostname", func(d *apigen.Deployment) {
			second := d.Spec.Networking.Ingress[0]
			second.Config = apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: 8081, PathPrefix: "/api", BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1,
				CertSource: apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Acme: &apigen.AcmeCertSource{Challenge: apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01}}})}}}
			d.Spec.Networking.Ingress = append(d.Spec.Networking.Ingress, second)
		}, true, false},
		{"a value law that the engine checks today", "space 0", func(d *apigen.Deployment) { d.SpaceID = 0 }, true, false},
	}
	for _, c := range cases {
		d := crossDeployment()
		c.change(d)
		if got := codeAccepts(d); got != c.code {
			t.Errorf("%s (%s): the rules of today accept = %v, want %v", c.name, c.reason, got, c.code)
		}
		if got := valueCheckAccepts(d); got != c.hand {
			t.Errorf("%s (%s): the value check accepts = %v, want %v", c.name, c.reason, got, c.hand)
		}
	}
}

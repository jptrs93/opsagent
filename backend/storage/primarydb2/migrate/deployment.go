package migrate

import (
	"crypto/sha256"
	"encoding/binary"
	"fmt"
	"maps"
	"reflect"
	"slices"
	"strings"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
)

// Format 8 increments a pin only when the content changes. The new model
// pins the entity version which first introduced that content.
type values struct {
	last        [32]byte
	versions    []uint32
	plain       []string
	lastVersion uint32
}

func (c *converter) index(m *old.Mutation) {
	if m.Entity() == nil {
		return
	}
	v := m.Entity().Value
	var digest [32]byte
	switch {
	case v.SystemConfig != nil:
		c.finalSettings = m.Header.Version
		return
	case v.Space != nil:
		if v.Space.ID != 0 && m.Header.Version == 1 {
			c.spaces = append(c.spaces, v.Space.ID)
			slices.Sort(c.spaces)
		}
		return
	case v.Secret != nil:
		digest = sha256.Sum256(v.Secret.Sealed.Value.Encode())
	case v.PlainValue != nil:
		digest = sha256.Sum256([]byte(v.PlainValue.Value))
	case v.Asset != nil:
		a := v.Asset
		digest = sha256.Sum256(append(binary.BigEndian.AppendUint64([]byte(a.StorageKey), a.SizeBytes), a.Sha256...))
	default:
		return
	}
	key := identity{dm.EntityType(m.Type()), m.EntityID()}
	p := c.pins[key]
	if p == nil {
		p = &values{}
		c.pins[key] = p
	}
	p.lastVersion = m.Header.Version
	if len(p.versions) == 0 || digest != p.last {
		p.versions = append(p.versions, m.Header.Version)
		p.last = digest
		if v.PlainValue != nil {
			p.plain = append(p.plain, v.PlainValue.Value)
		}
	}
}

func (c *converter) pin(t dm.EntityType, id uint64, n uint32) uint32 {
	p := c.pins[identity{t, id}]
	// Some compacted assets have repeated entity versions of the sole
	// surviving content. Old deployments still pin those exact numbers.
	if t == dm.TypeAsset && p != nil && len(p.versions) == 1 && n > 1 && n <= p.lastVersion {
		c.RepeatedAssetPins++
		return n
	}
	if p == nil || n == 0 || int(n) > len(p.versions) {
		c.pinError = fmt.Errorf("missing pin for type %d id %d version %d", t, id, n)
		return 0
	}
	return p.versions[n-1]
}

func (c *converter) secret(r old.SecretRef) dm.SecretRef {
	return dm.SecretRef{SecretID: r.SecretID, Version: c.pin(dm.TypeSecret, r.SecretID, r.Version)}
}

func (c *converter) plain(r old.PlainValueRef) dm.PlainValueRef {
	return dm.PlainValueRef{PlainValueID: r.PlainValueID, Version: c.pin(dm.TypePlainValue, r.PlainValueID, r.Version)}
}

func (c *converter) asset(r old.AssetRef) dm.AssetRef {
	return dm.AssetRef{AssetID: r.AssetID, Version: c.pin(dm.TypeAsset, r.AssetID, r.Version)}
}

func slot[T comparable](list *[]T, item T) uint32 {
	if n := slices.Index(*list, item); n >= 0 {
		return uint32(n)
	}
	*list = append(*list, item)
	return uint32(len(*list) - 1)
}

func prefix(p old.IpPrefix) (*dm.IPv4Prefix, *dm.IPv6Prefix) {
	a := p.Prefix()
	if a.Addr().Is4() {
		return &dm.IPv4Prefix{Address: dm.IPv4Address{Octets: a.Addr().As4()}, PrefixLength: uint8(a.Bits())}, nil
	}
	return nil, &dm.IPv6Prefix{Address: dm.IPv6Address{Octets: a.Addr().As16()}, PrefixLength: uint8(a.Bits())}
}

func (c *converter) deployment(d *old.Deployment) (*dm.Deployment, error) {
	source := d.Spec.Workload.Value.Container
	if source == nil || d.Scheduling.Placement.Value.DedicatedNodes == nil {
		return nil, fmt.Errorf("unsupported workload or placement")
	}
	spec := &dm.ContainerSpec{
		ServiceAccount: optional(d.Spec.ServiceAccount),
		Networking:     dm.NetworkingConfig{Mode: dm.NetworkingMode(d.Spec.Networking.Mode)},
	}
	out := &dm.Deployment{ID: d.ID, Name: d.Name, SpaceID: d.SpaceID, Spec: dm.DeploymentSpec{ContainerSpec: spec}, VolumeID: optional(d.VolumeID),
		Scheduling: dm.Scheduling{
			Running:           d.Scheduling.Running,
			RestartGeneration: d.Scheduling.RestartGeneration,
			Placement:         dm.SchedulingPlacement{DedicatedNodesScheduling: &dm.DedicatedNodesScheduling{Nodes: d.Scheduling.Placement.Value.DedicatedNodes.Nodes}},
		}}
	if n := source.Source.Value.NixImageBuild; n != nil {
		spec.Container.Source.NixImageBuild = &dm.NixImageBuild{Repo: n.Repo, Flake: n.Flake, Target: nonzero(n.Target), Version: nonzero(source.Version)}
	} else if image := source.Source.Value.RemoteImage; image != nil {
		spec.Container.Source.RemoteImage = &dm.RemoteImage{Image: image.Image, Version: nonzero(source.Version)}
	}
	switch source.UpgradeStrategy {
	case old.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER:
		r := &dm.Rollover{}
		if source.ReadinessSignal.Present {
			r.ReadinessSignal = &dm.ContainerReadinessSignal{TimeoutSeconds: optional(source.ReadinessSignal.Value.TimeoutSeconds)}
		}
		spec.UpgradeStrategy.Rollover = r
	case old.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE:
		spec.UpgradeStrategy.Recreate = &dm.Recreate{}
	}
	for _, p := range d.Spec.Networking.PortForwarding {
		port := dm.PortForward{Protocol: dm.PortForwardProtocol(p.Protocol), HostPort: p.HostPort, ContainerPort: p.ContainerPort}
		for _, f := range p.IpFilter {
			v4, v6 := prefix(f.Prefix)
			port.IpFilter = append(port.IpFilter, dm.IpFilter{Mode: dm.IpFilterMode(f.Mode), Prefix: dm.IpFilterPrefix{IPv4Prefix: v4, IPv6Prefix: v6}})
		}
		spec.Networking.PortForwarding = append(spec.Networking.PortForwarding, port)
	}
	v := source.Runtime
	r := &spec.Container.Runtime
	r.User, r.OverrideCommand, r.OverrideWorkingDir = nonzero(v.User), v.OverrideCommand, nonzero(v.OverrideWorkingDir)
	r.FileDescriptorLimit = optional(v.FileDescriptorLimit)
	if v.DevShmSizeKb.Present {
		n := uint64(v.DevShmSizeKb.Value) * 1024
		r.DevShmSizeBytes = &n
	}
	switch {
	case v.DefaultVolume.Disabled:
		r.DefaultVolume.NoVolume = &dm.NoVolume{}
	case v.DefaultVolume.ContainerPath == "":
		r.DefaultVolume.DefaultPath = &dm.DefaultPath{}
	default:
		r.DefaultVolume.AtPath = &dm.AtPath{ContainerPath: v.DefaultVolume.ContainerPath}
	}
	if v.Resources.Present {
		f := v.Resources.Value
		r.Resources = &dm.ContainerResources{
			MemoryBytes:    optional(f.MemoryBytes),
			CpuMillis:      optional(f.CpuMillis),
			CpuLimitMillis: optional(f.CpuLimitMillis),
		}
		for _, dev := range f.Devices {
			r.Resources.Devices = append(r.Resources.Devices, dm.DeviceRequest{Kind: dm.DeviceKind(dev.Kind), Count: dev.Count})
		}
	}
	deps := &out.Dependencies
	r.EnvVars = make(map[string]dm.ContainerRuntimeEnvVars, len(v.EnvVars))
	for _, key := range slices.Sorted(maps.Keys(v.EnvVars)) {
		e := v.EnvVars[key].Value
		var env dm.ContainerRuntimeEnvVars
		switch {
		case e.Secret != nil && !c.names(old.CoreEntityType_CORE_ENTITY_SECRET, e.Secret.Secret.SecretID),
			e.PlainValue != nil && !c.names(old.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, e.PlainValue.PlainValue.PlainValueID),
			e.Asset != nil && !c.names(old.CoreEntityType_CORE_ENTITY_ASSET, e.Asset.Asset.AssetID),
			e.Address != nil && e.Address.DeploymentID != d.ID && !c.names(deploymentType, e.Address.DeploymentID):
			continue
		case e.Literal != nil:
			env.LiteralEnv = &dm.LiteralEnv{Value: e.Literal.Value}
		case e.Secret != nil:
			env.SecretEnv = &dm.SecretEnv{SecretIndex: slot(&deps.Secrets, c.secret(e.Secret.Secret))}
		case e.PlainValue != nil:
			env.PlainValueEnv = &dm.PlainValueEnv{PlainValueIndex: slot(&deps.PlainValues, c.plain(e.PlainValue.PlainValue))}
		case e.Asset != nil:
			env.AssetEnv = &dm.AssetEnv{AssetIndex: slot(&deps.Assets, c.asset(e.Asset.Asset))}
		case e.Address != nil && e.Address.DeploymentID == d.ID:
			env.OwnAddressEnv = &dm.OwnAddressEnv{}
		case e.Address != nil:
			env.AddressEnv = &dm.AddressEnv{AddressIndex: slot(&deps.Addresses, dm.DeploymentAddress{DeploymentID: e.Address.DeploymentID, SpaceID: e.Address.SpaceID})}
		}
		r.EnvVars[key] = env
	}
	for _, m := range v.AssetMounts {
		if !c.names(old.CoreEntityType_CORE_ENTITY_ASSET, m.Asset.AssetID) {
			continue
		}
		r.AssetMounts = append(r.AssetMounts, dm.AssetMount{
			AssetIndex:    slot(&deps.Assets, c.asset(m.Asset)),
			ContainerPath: m.ContainerPath,
			Permission:    dm.FilePermission(m.Permission),
		})
	}
	for _, m := range v.CrossDeploymentMounts {
		if !c.names(deploymentType, m.DeploymentID) {
			continue
		}
		r.CrossDeploymentMounts = append(r.CrossDeploymentMounts, dm.CrossDeploymentMount{
			VolumeIndex:   slot(&deps.Volumes, dm.DeploymentVolume{DeploymentID: m.DeploymentID}),
			ContainerPath: m.ContainerPath,
			Permission:    dm.FilePermission(m.Permission),
		})
	}
	for _, m := range v.Mounts {
		r.HostMounts = append(r.HostMounts, dm.HostMount{HostPath: m.HostPath, ContainerPath: m.ContainerPath, Permission: dm.FilePermission(m.Permission)})
	}
	spec.UsesHostMounts = len(r.HostMounts) > 0
	return out, nil
}

type publication struct {
	value   *dm.Ingress
	version uint32
}

// The next format publishes a hostname for one deployment, and the source
// lets several deployments share one by path prefix. The deployment that
// claimed a hostname first holds it. A later claim is withheld, and is
// published once the holder lets the hostname go.
func (c *converter) ingress(id uint64, d *old.Deployment) ([]dm.Mutation, error) {
	before := c.publications[id]
	next := map[string]publication{}
	if d != nil {
		for _, i := range d.Spec.Networking.Ingress {
			if h := i.Config.Value.Https; h != nil && h.CertSource.Present && h.CertSource.Value.Value.Secret != nil &&
				!c.names(old.CoreEntityType_CORE_ENTITY_SECRET, h.CertSource.Value.Value.Secret.Secret.SecretID) {
				continue
			}
			host := strings.ToLower(i.Hostname)
			route := &dm.Ingress{Hostname: host}
			for _, l := range i.Listen {
				var listener dm.IngressListen
				if l.Node.Present {
					s := l.Node.Value.Value.Specific
					if s == nil {
						return nil, fmt.Errorf("deployment %d: any-node listener", id)
					}
					listener.Node = &dm.IngressListenNode{SpecificNode: &dm.SpecificNode{NodeID: s.NodeID}}
				}
				for _, a := range l.Addresses {
					v4, v6 := prefix(a)
					listener.Addresses = append(listener.Addresses, dm.IngressListenAddresses{IPv4Prefix: v4, IPv6Prefix: v6})
				}
				route.Listen = append(route.Listen, listener)
			}
			if t := i.Config.Value.TlsPassthrough; t != nil {
				route.Config.TlsPassthroughConfig = &dm.TlsPassthroughConfig{
					HostPort: optional(t.HostPort),
					Target:   dm.IngressTarget{DeploymentID: id, ContainerPort: t.ContainerPort},
				}
			} else if h := i.Config.Value.Https; h != nil {
				https := &dm.HttpsConfig{}
				if h.CertSource.Present {
					s := h.CertSource.Value.Value
					cert := &dm.HttpsConfigCertSource{}
					if s.Acme != nil {
						cert.AcmeCertSource = &dm.AcmeCertSource{Challenge: dm.AcmeChallenge(s.Acme.Challenge)}
					} else {
						cert.SecretCertSource = &dm.SecretCertSource{Secret: c.secret(s.Secret.Secret)}
					}
					https.CertSource = cert
				}
				path := h.PathPrefix
				if path == "" {
					path = "/"
				}
				https.Routes = []dm.HttpsRoute{{
					PathPrefix:          path,
					StripPrefix:         h.StripPrefix,
					Target:              dm.IngressTarget{DeploymentID: id, ContainerPort: h.ContainerPort},
					BackendProtocol:     dm.HttpBackendProtocol(h.BackendProtocol),
					MaxRequestBodyBytes: optional(h.MaxRequestBodyBytes),
					FlushIntervalMs:     optional(h.FlushIntervalMs),
				}}
				route.Config.HttpsConfig = https
			}
			if prior := next[host].value; prior != nil {
				a, b := prior.Config.HttpsConfig, route.Config.HttpsConfig
				if a == nil || b == nil || !reflect.DeepEqual(a.CertSource, b.CertSource) || !reflect.DeepEqual(prior.Listen, route.Listen) {
					return nil, fmt.Errorf("deployment %d: incompatible publications for one hostname", id)
				}
				for _, r := range a.Routes {
					if r.PathPrefix == b.Routes[0].PathPrefix {
						return nil, fmt.Errorf("deployment %d: duplicate path", id)
					}
				}
				a.Routes = append(a.Routes, b.Routes...)
			} else {
				next[host] = publication{value: route}
			}
		}
	}
	wanted := map[string]*dm.Ingress{}
	for host, p := range next {
		wanted[host] = p.value
		if holder, held := c.hosts[host]; held && holder != id {
			delete(next, host)
		}
	}
	if d == nil {
		delete(c.wanted, id)
	} else {
		c.wanted[id] = wanted
	}
	var result []dm.Mutation
	var released []string
	for _, host := range slices.Sorted(maps.Keys(before)) {
		if _, ok := next[host]; !ok {
			released = append(released, host)
			delete(c.hosts, host)
			old := before[host]
			result = append(result, dm.Mutation{Header: dm.MutationHeader{
				EntityType: uint32(dm.TypeIngress),
				EntityID:   old.value.ID,
				Version:    old.version + 1,
				Kind:       dm.MutationKindDelete,
			}})
		}
	}
	for _, host := range slices.Sorted(maps.Keys(next)) {
		p := next[host]
		if prev, ok := before[host]; ok {
			p.value.ID = prev.value.ID
			if reflect.DeepEqual(p.value, prev.value) {
				next[host] = prev
				continue
			}
			p.version = prev.version + 1
			update := create(p.value)
			update.Header.Version = p.version
			update.Header.Kind = dm.MutationKindUpdate
			result = append(result, update)
		} else {
			c.Ingresses++
			p.value.ID = c.Ingresses
			p.version = 1
			c.hosts[host] = id
			result = append(result, create(p.value))
		}
		next[host] = p
	}
	c.publications[id] = next
	for _, host := range released {
		for _, waiting := range slices.Sorted(maps.Keys(c.wanted)) {
			value, wants := c.wanted[waiting][host]
			if !wants || waiting == id {
				continue
			}
			c.Ingresses++
			published := *value
			published.ID = c.Ingresses
			c.hosts[host] = waiting
			c.publications[waiting][host] = publication{value: &published, version: 1}
			result = append(result, create(&published))
			break
		}
	}
	return result, nil
}

// Shared is a hostname more than one deployment claims: the deployment that
// holds it, and those whose routes for it the new history leaves out.
type Shared struct {
	Hostname string
	Holder   uint64
	Withheld []uint64
}

func (c *converter) shared() []Shared {
	var out []Shared
	for _, host := range slices.Sorted(maps.Keys(c.hosts)) {
		s := Shared{Hostname: host, Holder: c.hosts[host]}
		for _, id := range slices.Sorted(maps.Keys(c.wanted)) {
			if _, wants := c.wanted[id][host]; wants && id != s.Holder {
				s.Withheld = append(s.Withheld, id)
			}
		}
		if len(s.Withheld) > 0 {
			out = append(out, s)
		}
	}
	return out
}

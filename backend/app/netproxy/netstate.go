package netproxy

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"net/netip"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"github.com/jptrs93/opsagent/backend/lib/netmapstate"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage"
)

type instanceStore interface {
	FetchScheduledSnapshot() []apigen.InstanceState
	MustFetchScheduledSnapshotAndSubscribe(predicate storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func())
}

type CertSecretResolver interface {
	ResolveSecret(ref apigen.ValueRef) (string, bool)
}

type CertSecretResolverFunc func(ref apigen.ValueRef) (string, bool)

func (f CertSecretResolverFunc) ResolveSecret(ref apigen.ValueRef) (string, bool) { return f(ref) }

type NetSource interface {
	SnapshotAndSubscribe() (*netmapstate.Snapshot, <-chan *netmapstate.Snapshot, func())
}

type NetSourceFunc func() (*netmapstate.Snapshot, <-chan *netmapstate.Snapshot, func())

func (f NetSourceFunc) SnapshotAndSubscribe() (*netmapstate.Snapshot, <-chan *netmapstate.Snapshot, func()) {
	return f()
}

// NetStateWriter writes full protobuf netstate snapshots for the local
// netproxy process. It is intentionally full-state and idempotent. Each output
// file carries its own sequence and is rewritten only when its rendered
// content changed. Host-port forwarding to netproxy is not derived here: the
// primary evaluates each route's listen selectors and distributes the publish
// set in the node's projection.
type NetStateWriter struct {
	Store          instanceStore
	NodeIdentifier string
	Path           string
	Certs          CertSecretResolver
	Acme           *acmenode.Holder
	Nets           NetSource
	// CertsHeld signals that the node now holds a certificate secret it
	// lacked.
	CertsHeld <-chan struct{}
	// Served is called with the attempts whose answers netstate.pb holds.
	Served func([]uint64)
}

func (w NetStateWriter) Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "NetStateWriter")
	store, path := w.Store, w.Path
	bundlePath := filepath.Join(filepath.Dir(path), CertBundleFileName)
	netSeq := initialArtifactSequence(ctx, path, func(b []byte) (int64, error) {
		state, err := apigen.DecodeWorkerLocalNetState(b)
		if err != nil {
			return 0, err
		}
		return state.Seq, nil
	})
	held := &apigen.CertBundle{}
	bundleSeq := initialArtifactSequence(ctx, bundlePath, func(b []byte) (int64, error) {
		bundle, err := apigen.DecodeCertBundle(b)
		if err != nil {
			return 0, err
		}
		held = bundle
		return bundle.Seq, nil
	})
	var lastState []byte
	var acmeUpdates <-chan struct{}
	if w.Acme != nil {
		var unsubAcme func()
		acmeUpdates, unsubAcme = w.Acme.Subscribe()
		defer unsubAcme()
	}
	net := &netmapstate.Snapshot{NodeNet: &apigen.NodeNet{}}
	var netUpdates <-chan *netmapstate.Snapshot
	if w.Nets != nil {
		var unsubNets func()
		net, netUpdates, unsubNets = w.Nets.SnapshotAndSubscribe()
		defer unsubNets()
	}
	write := func(items []apigen.InstanceState) {
		if net == nil {
			return
		}
		var attempts []apigen.AcmeIssuanceAttempt
		if w.Acme != nil {
			attempts = w.Acme.Get().Attempts
		}
		ingress := net.Ingress
		if ingress == nil {
			ingress = assignedIngress(items)
		}
		bundle := renderCertBundle(ctx, held, ingress, w.Certs, acmenode.Bindings(attempts))
		if !sameCerts(bundle, held) {
			bundleSeq++
			bundle.Seq = bundleSeq
			if err := WriteCertBundle(bundlePath, bundle); err != nil {
				slog.WarnContext(ctx, fmt.Sprintf("writing netproxy cert bundle %s failed", bundlePath), "err", err)
			} else {
				held = bundle
			}
		}
		state := renderNetState(0, w.NodeIdentifier, ingress, acmenode.Answers(attempts), net.Services)
		if b := state.Encode(); !bytes.Equal(b, lastState) {
			netSeq++
			state.Seq = netSeq
			if err := WriteNetState(path, state); err != nil {
				slog.WarnContext(ctx, fmt.Sprintf("writing netproxy netstate %s failed", path), "err", err)
				return
			}
			lastState = b
		}
		if w.Served != nil {
			w.Served(acmenode.Answered(attempts))
		}
	}
	snapshot, updates, unsub := store.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer func() { unsub() }()
	write(snapshot)
	for {
		select {
		case <-ctx.Done():
			return
		case _, ok := <-updates:
			if !ok {
				unsub()
				slog.WarnContext(ctx, "instance subscription closed; resubscribing")
				snapshot, updates, unsub = store.MustFetchScheduledSnapshotAndSubscribe(nil)
				write(snapshot)
				continue
			}
			write(store.FetchScheduledSnapshot())
		case <-acmeUpdates:
			write(store.FetchScheduledSnapshot())
		case <-w.CertsHeld:
			write(store.FetchScheduledSnapshot())
		case next, ok := <-netUpdates:
			if !ok {
				netUpdates = nil
				continue
			}
			net = next
			write(store.FetchScheduledSnapshot())
		}
	}
}

func sameCerts(a, b *apigen.CertBundle) bool {
	return slices.EqualFunc(a.Certs, b.Certs, func(x, y apigen.CertBundleEntry) bool {
		return x.CertID == y.CertID && bytes.Equal(x.Pem, y.Pem)
	})
}

// initialArtifactSequence floors the sequence at the current unix
// milliseconds: netproxy runs in a separate process whose monotonic seq gates
// survive an agent state-dir wipe, so restarting the count from the file (or
// zero) would leave a running netproxy silently dropping every update until
// its own restart.
func initialArtifactSequence(ctx context.Context, path string, seqOf func([]byte) (int64, error)) int64 {
	now := time.Now().UnixMilli()
	b, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		return now
	}
	if err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("reading existing netproxy state file %s failed", path), "err", err)
		return now
	}
	seq, err := seqOf(b)
	if err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("decoding existing netproxy state file %s failed", path), "err", err)
		return now
	}
	return max(seq, now)
}

// RenderNetState derives DNS and ingress as a pure function of target state:
// an endpoint is published for every ordinal that is supposed to be serving,
// whether or not its workload is currently up. The catalog of the node's
// projection is scoped to the services this node may reach. Every catalogued service
// contributes its DNS name, so the DNS server can answer authoritatively for a
// service that exists but has no established ordinal instead of leaking the
// lookup upstream.
func RenderNetState(seq int64, nodeIdentifier string, items []apigen.InstanceState, challenges []apigen.AcmeHttpChallenge, catalog []apigen.ProjectionDnsService) *apigen.WorkerLocalNetState {
	return renderNetState(seq, nodeIdentifier, assignedIngress(items), challenges, catalog)
}

// Keep the Go core's deterministic ordering for legacy assignment routes.
func assignedIngress(items []apigen.InstanceState) []netmapstate.Ingress {
	virtual := make([]apigen.InstanceState, 0, len(items))
	for _, item := range items {
		cfg := item.Config.Deployment.Spec.Networking
		if cfg.Mode == apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL && len(cfg.Ingress) > 0 {
			virtual = append(virtual, item)
		}
	}
	sort.SliceStable(virtual, func(i, j int) bool {
		if a, b := virtual[i].Config.Deployment.ID, virtual[j].Config.Deployment.ID; a != b {
			return a < b
		}
		return virtual[i].Instance.ID < virtual[j].Instance.ID
	})
	result := make([]netmapstate.Ingress, 0, len(virtual))
	for _, item := range virtual {
		d := item.Config.Deployment
		result = append(result, netmapstate.Ingress{DeploymentID: d.ID, Routes: d.Spec.Networking.Ingress})
	}
	return result
}

func renderNetState(seq int64, nodeIdentifier string, publications []netmapstate.Ingress, challenges []apigen.AcmeHttpChallenge, catalog []apigen.ProjectionDnsService) *apigen.WorkerLocalNetState {
	prefix, _ := network.Default.PrefixValue()
	services := make([]*apigen.DnsService, 0)
	serviceByName := make(map[string]*apigen.DnsService)
	addService := func(name, env string, endpoints []apigen.Endpoint) {
		svc := serviceByName[env+"|"+name]
		if svc == nil {
			svc = &apigen.DnsService{Name: name, Environment: env}
			serviceByName[env+"|"+name] = svc
			services = append(services, svc)
		}
		svc.Endpoints = appendNewEndpoints(svc.Endpoints, endpoints)
	}
	endpointsByDeployment := make(map[uint64][]apigen.Endpoint)
	for i := range catalog {
		service := &catalog[i]
		spaceID, deploymentID := int32(service.SpaceID), int32(service.DeploymentID)
		endpoints := make([]apigen.Endpoint, 0, len(service.Ordinals))
		for _, ordinal := range service.Ordinals {
			addr := erru.Must(prefix.InboundAddr(spaceID, deploymentID, int32(ordinal.Ordinal)))
			endpoints = append(endpoints, apigen.Endpoint{
				Ordinal: ordinal.Ordinal,
				Address: addr.String(),
				State:   apigen.EndpointState_ENDPOINT_STATE_READY,
			})
		}
		endpointsByDeployment[service.DeploymentID] = appendNewEndpoints(endpointsByDeployment[service.DeploymentID], endpoints)
		addService(service.Name, network.SpaceDNSName(spaceID), endpoints)
	}

	// A route belongs to one deployment, and a hostname on a port to one
	// ingress kind: backends merge across the placements of a deployment, never
	// across deployments, and netproxy consults passthrough before HTTPS.
	// Validation refuses a second claimant, so one met here was stored before
	// it did. The lowest deployment id keeps the claim, as in ingressplan.
	type hostClaim struct {
		deploymentID uint64
		kind         apigen.IngressKind
	}
	ingress := make([]*apigen.NetIngress, 0)
	ingressByRoute := make(map[string]*apigen.NetIngress)
	routeOwner := make(map[string]uint64)
	hosts := make(map[string]hostClaim)
	for _, publication := range publications {
		deploymentID := publication.DeploymentID
		for _, route := range renderIngress(publication.Routes, endpointsByDeployment[deploymentID]) {
			host := ingressHostKey(route)
			held, claimed := hosts[host]
			if claimed && held.deploymentID != deploymentID && held.kind != route.Kind {
				continue
			}
			if !claimed {
				hosts[host] = hostClaim{deploymentID, route.Kind}
			}
			key := ingressRouteKey(route)
			existing := ingressByRoute[key]
			if existing == nil {
				ingressByRoute[key] = route
				routeOwner[key] = deploymentID
				ingress = append(ingress, route)
				continue
			}
			if routeOwner[key] != deploymentID {
				continue
			}
			mergeIngressBackends(existing, route)
		}
	}
	sort.Slice(services, func(i, j int) bool {
		if services[i].Environment != services[j].Environment {
			return services[i].Environment < services[j].Environment
		}
		return services[i].Name < services[j].Name
	})
	sort.Slice(ingress, func(i, j int) bool { return ingressRouteKey(ingress[i]) < ingressRouteKey(ingress[j]) })
	state := &apigen.WorkerLocalNetState{
		Seq:               seq,
		UlaPrefix:         prefix.Bytes(),
		NodeIdentifier:    nodeIdentifier,
		DnsServices:       make([]apigen.DnsService, 0, len(services)),
		UpstreamResolvers: hostResolvers(),
		Ingress:           make([]apigen.NetIngress, 0, len(ingress)),
		AcmeChallenges:    challenges,
	}
	for _, svc := range services {
		state.DnsServices = append(state.DnsServices, *svc)
	}
	for _, route := range ingress {
		state.Ingress = append(state.Ingress, *route)
	}
	return state
}

func renderIngress(routes []apigen.Ingress, endpoints []apigen.Endpoint) []*apigen.NetIngress {
	var out []*apigen.NetIngress
	for _, route := range routes {
		hostname := route.Hostname
		switch {
		case route.Config.Value.TlsPassthrough != nil:
			cfg := route.Config.Value.TlsPassthrough
			port := cfg.HostPort.Value
			if port == 0 {
				port = 443
			}
			out = append(out, &apigen.NetIngress{
				Kind:     apigen.IngressKind_INGRESS_KIND_TLS_PASSTHROUGH,
				Hostname: hostname,
				TlsPassthrough: apigen.Some(apigen.TlsPassthroughNetIngress{
					HostPort: port,
					Backends: ingressBackends(endpoints, cfg.ContainerPort),
				}),
			})
		case route.Config.Value.Https != nil:
			cfg := route.Config.Value.Https
			out = append(out, &apigen.NetIngress{
				Kind:     apigen.IngressKind_INGRESS_KIND_HTTPS,
				Hostname: hostname,
				Https: apigen.Some(apigen.HttpsNetIngress{
					PathPrefix:          cfg.PathPrefix,
					StripPrefix:         cfg.StripPrefix,
					BackendProtocol:     cfg.BackendProtocol,
					MaxRequestBodyBytes: cfg.MaxRequestBodyBytes.Value,
					FlushIntervalMs:     cfg.FlushIntervalMs.Value,
					CertID:              HTTPSCertID(cfg, hostname),
					Backends:            ingressBackends(endpoints, cfg.ContainerPort),
				}),
			})
		}
	}
	return out
}

func ingressRouteKey(route *apigen.NetIngress) string {
	switch route.Kind {
	case apigen.IngressKind_INGRESS_KIND_TLS_PASSTHROUGH:
		return "tls|" + route.Hostname + "|" + strconv.Itoa(int(route.TlsPassthrough.Value.HostPort))
	case apigen.IngressKind_INGRESS_KIND_HTTPS:
		return "https|" + route.Hostname + "|" + route.Https.Value.PathPrefix
	}
	return ""
}

// ingressHostKey names the hostname on the host port netproxy accepts it on.
func ingressHostKey(route *apigen.NetIngress) string {
	port := 443
	if route.Kind == apigen.IngressKind_INGRESS_KIND_TLS_PASSTHROUGH {
		port = int(route.TlsPassthrough.Value.HostPort)
	}
	return strconv.Itoa(port) + "|" + route.Hostname
}

func mergeIngressBackends(dst, src *apigen.NetIngress) {
	switch dst.Kind {
	case apigen.IngressKind_INGRESS_KIND_TLS_PASSTHROUGH:
		dst.TlsPassthrough.Value.Backends = appendNewBackends(dst.TlsPassthrough.Value.Backends, src.TlsPassthrough.Value.Backends)
	case apigen.IngressKind_INGRESS_KIND_HTTPS:
		dst.Https.Value.Backends = appendNewBackends(dst.Https.Value.Backends, src.Https.Value.Backends)
	}
}

func appendNewBackends(dst, src []apigen.IngressBackend) []apigen.IngressBackend {
	for _, backend := range src {
		duplicate := false
		for _, have := range dst {
			if have.Address == backend.Address && have.Port == backend.Port {
				duplicate = true
				break
			}
		}
		if !duplicate {
			dst = append(dst, backend)
		}
	}
	return dst
}

func appendNewEndpoints(dst, src []apigen.Endpoint) []apigen.Endpoint {
	for _, endpoint := range src {
		duplicate := false
		for _, have := range dst {
			if have.Ordinal == endpoint.Ordinal && have.Address == endpoint.Address {
				duplicate = true
				break
			}
		}
		if !duplicate {
			dst = append(dst, endpoint)
		}
	}
	return dst
}

func ingressBackends(endpoints []apigen.Endpoint, containerPort uint32) []apigen.IngressBackend {
	backends := make([]apigen.IngressBackend, 0, len(endpoints))
	for _, endpoint := range endpoints {
		backends = append(backends, apigen.IngressBackend{
			Address: endpoint.Address,
			Port:    containerPort,
		})
	}
	return backends
}

func HTTPSCertID(cfg *apigen.HttpsConfig, hostname string) string {
	if cfg != nil && cfg.CertSource.Present && cfg.CertSource.Value.Value.Secret != nil {
		return "secret:" + cfg.CertSource.Value.Value.Secret.Secret.String()
	}
	return "acme:" + hostname
}

const CertBundleFileName = "certbundle.pb"

// CertRefs gives the secret of each certificate the routes of a node's
// instances serve, by the id opendeploy-net knows it under. A route whose
// hostname has no issued attempt has an id and no reference.
func CertRefs(items []apigen.InstanceState, acmeBindings map[string]apigen.ValueRef) map[string]apigen.Maybe[apigen.ValueRef] {
	return IngressCertRefs(assignedIngress(items), acmeBindings)
}

// IngressCertRefs resolves certificates from the current published routes,
// regardless of whether the deployment currently has any serving instances.
func IngressCertRefs(publications []netmapstate.Ingress, acmeBindings map[string]apigen.ValueRef) map[string]apigen.Maybe[apigen.ValueRef] {
	wanted := map[string]apigen.Maybe[apigen.ValueRef]{}
	for _, publication := range publications {
		for _, route := range publication.Routes {
			https := route.Config.Value.Https
			if https == nil {
				continue
			}
			id := HTTPSCertID(https, route.Hostname)
			if _, ok := wanted[id]; ok {
				continue
			}
			if https.CertSource.Present && https.CertSource.Value.Value.Secret != nil {
				wanted[id] = apigen.Some(https.CertSource.Value.Value.Secret.Secret.Ref())
				continue
			}
			wanted[id] = apigen.Maybe[apigen.ValueRef]{}
			if ref, ok := acmeBindings[route.Hostname]; ok {
				wanted[id] = apigen.Some(ref)
			}
		}
	}
	return wanted
}

// RenderCertBundle gives the bundle that follows held. The entry of a
// certificate is replaced when the node holds its secret. Until then the
// entry stays as it is, so a certificate is served until its successor can
// be. An entry no route serves is removed.
func RenderCertBundle(ctx context.Context, held *apigen.CertBundle, items []apigen.InstanceState, certs CertSecretResolver, acmeBindings map[string]apigen.ValueRef) *apigen.CertBundle {
	return renderCertBundle(ctx, held, assignedIngress(items), certs, acmeBindings)
}

func renderCertBundle(ctx context.Context, held *apigen.CertBundle, publications []netmapstate.Ingress, certs CertSecretResolver, acmeBindings map[string]apigen.ValueRef) *apigen.CertBundle {
	wanted := IngressCertRefs(publications, acmeBindings)
	kept := make(map[string][]byte)
	if held != nil {
		for _, entry := range held.Certs {
			kept[entry.CertID] = entry.Pem
		}
	}
	bundle := &apigen.CertBundle{}
	for _, id := range slices.Sorted(maps.Keys(wanted)) {
		if ref := wanted[id]; ref.Present && certs != nil {
			if value, ok := certs.ResolveSecret(ref.Value); ok {
				bundle.Certs = append(bundle.Certs, apigen.CertBundleEntry{CertID: id, Pem: []byte(value)})
				continue
			}
			slog.DebugContext(ctx, fmt.Sprintf("netproxy cert secret %s is not held yet", id))
		}
		if pem, ok := kept[id]; ok {
			bundle.Certs = append(bundle.Certs, apigen.CertBundleEntry{CertID: id, Pem: pem})
		}
	}
	return bundle
}

func WriteCertBundle(path string, bundle *apigen.CertBundle) error {
	tmp := fmt.Sprintf("%s.tmp.%d", path, time.Now().UnixNano())
	if err := os.WriteFile(tmp, bundle.Encode(), 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

func WriteNetState(path string, state *apigen.WorkerLocalNetState) error {
	tmp := fmt.Sprintf("%s.tmp.%d", path, time.Now().UnixNano())
	if err := os.WriteFile(tmp, state.Encode(), 0o640); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

func hostResolvers() []string {
	return hostResolversFromFiles(
		"/etc/resolv.conf",
		"/run/systemd/resolve/resolv.conf",
		"/run/NetworkManager/resolv.conf",
	)
}

func hostResolversFromFiles(paths ...string) []string {
	for _, path := range paths {
		b, err := os.ReadFile(path)
		if err != nil {
			continue
		}
		var resolvers []string
		for _, line := range strings.Split(string(b), "\n") {
			fields := strings.Fields(line)
			if len(fields) != 2 || fields[0] != "nameserver" {
				continue
			}
			addr, err := netip.ParseAddr(fields[1])
			if err != nil || addr.IsLoopback() || addr.IsUnspecified() {
				continue
			}
			resolvers = append(resolvers, addr.String())
		}
		if len(resolvers) > 0 {
			return resolvers
		}
	}
	return nil
}

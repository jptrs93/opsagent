package netproxy

import (
	"context"
	"os"
	"path/filepath"
	"slices"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netmapstate"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"github.com/jptrs93/opsagent/rust/reconciler/storage"
)

type netStateWriterStore struct {
	initial []apigen.InstanceState
	mu      sync.Mutex
	current []apigen.InstanceState
	updates chan []apigen.InstanceState
}

func (s *netStateWriterStore) FetchScheduledSnapshot() []apigen.InstanceState {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.current
}

func (s *netStateWriterStore) setCurrent(items []apigen.InstanceState) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.current = items
}

func (s *netStateWriterStore) MustFetchScheduledSnapshotAndSubscribe(storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func()) {
	return s.initial, s.updates, func() {}
}

func netStateSeq(b []byte) (int64, error) {
	state, err := apigen.DecodeWorkerLocalNetState(b)
	if err != nil {
		return 0, err
	}
	return state.Seq, nil
}

func TestInitialArtifactSequenceContinuesPersistedSequenceAhead(t *testing.T) {
	path := filepath.Join(t.TempDir(), "netstate.pb")
	future := time.Now().Add(time.Hour).UnixMilli()
	if err := WriteNetState(path, &apigen.WorkerLocalNetState{Seq: future}); err != nil {
		t.Fatalf("writing netstate: %v", err)
	}
	if got := initialArtifactSequence(context.Background(), path, netStateSeq); got != future {
		t.Fatalf("initial sequence = %d, want persisted %d", got, future)
	}
}

func TestInitialArtifactSequenceFloorsAtWallClock(t *testing.T) {
	path := filepath.Join(t.TempDir(), "netstate.pb")
	before := time.Now().UnixMilli()
	if got := initialArtifactSequence(context.Background(), path, netStateSeq); got < before {
		t.Fatalf("initial sequence without snapshot = %d, want >= %d", got, before)
	}
	// A persisted sequence behind the clock is floored too: netproxy's own seq
	// gates survive an agent state-dir wipe, so resuming a stale count would
	// have it silently dropping every update.
	if err := WriteNetState(path, &apigen.WorkerLocalNetState{Seq: 41}); err != nil {
		t.Fatalf("writing netstate: %v", err)
	}
	if got := initialArtifactSequence(context.Background(), path, netStateSeq); got < before {
		t.Fatalf("initial sequence with stale snapshot = %d, want >= %d", got, before)
	}
}

func TestRunNetStateWriterProcessesUpdateQueuedWithInitialSnapshot(t *testing.T) {
	previousNetwork := network.Default
	network.SetDefault(network.New(network.GeneratePrefix(), 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	route := apigen.InstanceState{Config: apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{tlsIngress("queued.example.com", 8443, 443)}}}}}}
	updates := make(chan []apigen.InstanceState, 1)
	updates <- []apigen.InstanceState{route}
	store := &netStateWriterStore{current: []apigen.InstanceState{route}, updates: updates}
	path := filepath.Join(t.TempDir(), "netstate.pb")
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() {
		NetStateWriter{Store: store, NodeIdentifier: "node-a", Path: path}.Run(ctx)
		close(done)
	}()

	deadline := time.Now().Add(2 * time.Second)
	for {
		data, err := os.ReadFile(path)
		if err == nil {
			state, decodeErr := apigen.DecodeWorkerLocalNetState(data)
			if decodeErr == nil && state.Seq >= 2 && len(state.Ingress) == 1 && state.Ingress[0].Hostname == "queued.example.com" {
				break
			}
		}
		if time.Now().After(deadline) {
			t.Fatal("queued update was not rendered")
		}
		time.Sleep(10 * time.Millisecond)
	}
	cancel()
	select {
	case <-done:
	case <-time.After(2 * time.Second):
		t.Fatal("netstate writer did not stop")
	}
}

func waitForNetState(t *testing.T, path string, ready func(*apigen.WorkerLocalNetState) bool) int64 {
	t.Helper()
	deadline := time.Now().Add(2 * time.Second)
	for {
		if b, err := os.ReadFile(path); err == nil {
			if state, err := apigen.DecodeWorkerLocalNetState(b); err == nil && ready(state) {
				return state.Seq
			}
		}
		if time.Now().After(deadline) {
			t.Fatal("netstate did not reach the expected content")
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func TestRunNetStateWriterSkipsRewriteWhenContentUnchanged(t *testing.T) {
	previousNetwork := network.Default
	network.SetDefault(network.New(network.GeneratePrefix(), 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	route := func(hostname string) apigen.InstanceState {
		return apigen.InstanceState{Config: apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{tlsIngress(hostname, 8443, 443)}}}}}}
	}
	first := route("first.example.com")
	updates := make(chan []apigen.InstanceState, 2)
	store := &netStateWriterStore{initial: []apigen.InstanceState{first}, updates: updates}
	store.setCurrent([]apigen.InstanceState{first})
	path := filepath.Join(t.TempDir(), "netstate.pb")
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() {
		NetStateWriter{Store: store, NodeIdentifier: "node-a", Path: path}.Run(ctx)
		close(done)
	}()

	initialSeq := waitForNetState(t, path, func(s *apigen.WorkerLocalNetState) bool {
		return len(s.Ingress) == 1 && s.Ingress[0].Hostname == "first.example.com"
	})

	// Whichever order the writer interleaves these with setCurrent, exactly one
	// of the two updates changes the rendered content, so the sequence must
	// advance by exactly one.
	updates <- []apigen.InstanceState{first}
	store.setCurrent([]apigen.InstanceState{first, route("second.example.com")})
	updates <- []apigen.InstanceState{first}

	finalSeq := waitForNetState(t, path, func(s *apigen.WorkerLocalNetState) bool { return len(s.Ingress) == 2 })
	if finalSeq != initialSeq+1 {
		t.Fatalf("seq went %d -> %d; unchanged renders must not rewrite the file", initialSeq, finalSeq)
	}
	cancel()
	select {
	case <-done:
	case <-time.After(2 * time.Second):
		t.Fatal("netstate writer did not stop")
	}
}

// catalogFor builds the DNS catalog the primary would render for these
// placements: every virtual deployment, with the ordinals held by a serving
// placement or by a standby+draining pair.
func catalogFor(items ...apigen.InstanceState) []apigen.ProjectionDnsService {
	type key struct {
		deploymentID uint64
		ordinal      uint32
	}
	type states struct{ serving, standby, draining bool }
	byOrdinal := make(map[key]*states)
	services := make(map[uint64]*apigen.ProjectionDnsService)
	var order []uint64
	for _, item := range items {
		dep := item.Config.Deployment
		if dep.Spec.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL || dep.ID == 0 {
			continue
		}
		if services[dep.ID] == nil {
			services[dep.ID] = &apigen.ProjectionDnsService{Name: network.DNSLabel(dep.Name), SpaceID: dep.SpaceID, DeploymentID: dep.ID}
			order = append(order, dep.ID)
		}
		k := key{dep.ID, item.Instance.InstanceOrdinal}
		if byOrdinal[k] == nil {
			byOrdinal[k] = &states{}
		}
		switch item.Instance.State {
		case apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING:
			byOrdinal[k].serving = true
		case apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY:
			byOrdinal[k].standby = true
		case apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING:
			byOrdinal[k].draining = true
		}
	}
	for k, st := range byOrdinal {
		if st.serving || (st.standby && st.draining) {
			services[k.deploymentID].Ordinals = append(services[k.deploymentID].Ordinals, apigen.ProjectionDnsOrdinal{Ordinal: k.ordinal})
		}
	}
	var out []apigen.ProjectionDnsService
	for _, id := range order {
		out = append(out, *services[id])
	}
	return out
}

func TestRenderNetStateRendersTlsPassthroughIngress(t *testing.T) {
	prefix := network.GeneratePrefix()
	network.SetDefault(network.New(prefix, 99))
	database := apigen.InstanceState{
		Config:   apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: 42, SpaceID: 1, Name: "database", Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{tlsIngress("db.example.com", 0, 5432)}}}}},
		Instance: apigen.Instance{ID: 5, NodeID: 1, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, Deployment: apigen.DeploymentRef{DeploymentID: 42}},
		Status:   runnerStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING),
	}
	state := RenderNetState(7, "node-a", []apigen.InstanceState{database}, nil, catalogFor(database))

	backendAddr, err := prefix.InboundAddr(1, 42, 0)
	if err != nil {
		t.Fatal(err)
	}
	if state.NodeIdentifier != "node-a" {
		t.Fatalf("node identifier = %q, want node-a", state.NodeIdentifier)
	}
	if got := len(state.Ingress); got != 1 {
		t.Fatalf("ingress count = %d, want 1", got)
	}
	route := state.Ingress[0]
	if route.Kind != apigen.IngressKind_INGRESS_KIND_TLS_PASSTHROUGH || route.Hostname != "db.example.com" {
		t.Fatalf("route = %+v, want normalized TLS passthrough route", route)
	}
	if !route.TlsPassthrough.Present || route.TlsPassthrough.Value.HostPort != 443 {
		t.Fatalf("TLS passthrough config = %+v, want default host port 443", route.TlsPassthrough)
	}
	if got := route.TlsPassthrough.Value.Backends; len(got) != 1 || got[0].Address != backendAddr.String() || got[0].Port != 5432 {
		t.Fatalf("backends = %+v, want %s:5432", got, backendAddr)
	}
}

// TestRenderNetStateDerivesEndpointsFromPlacement covers the target-state-only
// endpoint rule. A placement's address is a pure function of its space,
// deployment, and ordinal, and it is published exactly when the placement is
// target-serving — runner status is not an input, so a crashed workload keeps
// its record.
func TestRenderNetStateDerivesEndpointsFromPlacement(t *testing.T) {
	prefix := network.GeneratePrefix()
	previousNetwork := network.Default
	network.SetDefault(network.New(prefix, 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	item := func(state apigen.InstanceTarget, running apigen.RunningStatus) apigen.InstanceState {
		return apigen.InstanceState{
			Instance: apigen.Instance{ID: 5, NodeID: 1, State: state, Deployment: apigen.DeploymentRef{DeploymentID: 42}},
			Config:   apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: 42, SpaceID: 1, Name: "database", Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL}}}},
			Status:   runnerStatus(running),
		}
	}
	want, err := prefix.InboundAddr(1, 42, 0)
	if err != nil {
		t.Fatal(err)
	}

	servingItem := item(apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, apigen.RunningStatus_RUNNING_STATUS_RUNNING)
	serving := RenderNetState(1, "node-a", []apigen.InstanceState{servingItem}, nil, catalogFor(servingItem))
	if len(serving.DnsServices) != 1 || len(serving.DnsServices[0].Endpoints) != 1 {
		t.Fatalf("dns services = %+v, want one endpoint", serving.DnsServices)
	}
	if got := serving.DnsServices[0].Endpoints[0].Address; got != want.String() {
		t.Fatalf("endpoint address = %s, want derived %s", got, want)
	}

	// A serving placement publishes its endpoint regardless of runner status;
	// crashing does not change the record.
	for name, up := range map[string]apigen.InstanceState{
		"crashed":  item(apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, apigen.RunningStatus_RUNNING_STATUS_CRASHED),
		"starting": item(apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, apigen.RunningStatus_RUNNING_STATUS_STARTING),
	} {
		got := RenderNetState(1, "node-a", []apigen.InstanceState{up}, nil, catalogFor(up))
		if len(got.DnsServices) != 1 || len(got.DnsServices[0].Endpoints) != 1 {
			t.Errorf("%s: dns services = %+v, want the service with one endpoint", name, got.DnsServices)
		}
	}

	// A placement that is not target-serving keeps its DNS name — the DNS
	// server answers authoritatively for a service that exists but has no
	// established ordinal instead of leaking the lookup upstream — but
	// publishes no endpoint, since its address does not route yet.
	for name, down := range map[string]apigen.InstanceState{
		"standby":  item(apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY, apigen.RunningStatus_RUNNING_STATUS_RUNNING),
		"draining": item(apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING, apigen.RunningStatus_RUNNING_STATUS_RUNNING),
	} {
		got := RenderNetState(1, "node-a", []apigen.InstanceState{down}, nil, catalogFor(down))
		if len(got.DnsServices) != 1 || len(got.DnsServices[0].Endpoints) != 0 {
			t.Errorf("%s: dns services = %+v, want the service with no endpoints", name, got.DnsServices)
		}
	}
}

func TestRenderNetStateEndpointFollowsServingPlacement(t *testing.T) {
	prefix := network.GeneratePrefix()
	previousNetwork := network.Default
	network.SetDefault(network.New(prefix, 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	item := func(id uint64, state apigen.InstanceTarget, running apigen.RunningStatus) apigen.InstanceState {
		return apigen.InstanceState{
			Instance: apigen.Instance{ID: id, NodeID: 1, State: state, Deployment: apigen.DeploymentRef{DeploymentID: 42}},
			Config:   apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: 42, SpaceID: 1, Name: "webapp", Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{httpsIngress("app.example.com", 8080)}}}}},
			Status:   runnerStatus(running),
		}
	}
	want, err := prefix.InboundAddr(1, 42, 0)
	if err != nil {
		t.Fatal(err)
	}
	serving := apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
	draining := apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING
	standby := apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY

	for name, tc := range map[string]struct {
		items         []apigen.InstanceState
		wantEndpoints int
	}{
		"serving with ready standby": {
			items:         []apigen.InstanceState{item(6, standby, apigen.RunningStatus_RUNNING_STATUS_RUNNING), item(5, serving, apigen.RunningStatus_RUNNING_STATUS_RUNNING)},
			wantEndpoints: 1,
		},
		"serving with warming standby": {
			items:         []apigen.InstanceState{item(6, standby, apigen.RunningStatus_RUNNING_STATUS_STARTING), item(5, serving, apigen.RunningStatus_RUNNING_STATUS_RUNNING)},
			wantEndpoints: 1,
		},
		"crashed serving": {
			items:         []apigen.InstanceState{item(5, serving, apigen.RunningStatus_RUNNING_STATUS_CRASHED)},
			wantEndpoints: 1,
		},
		"lone ready standby": {
			items:         []apigen.InstanceState{item(6, standby, apigen.RunningStatus_RUNNING_STATUS_RUNNING)},
			wantEndpoints: 0,
		},
		"lone draining": {
			items:         []apigen.InstanceState{item(5, draining, apigen.RunningStatus_RUNNING_STATUS_RUNNING)},
			wantEndpoints: 0,
		},
		"draining with ready standby": {
			items:         []apigen.InstanceState{item(5, draining, apigen.RunningStatus_RUNNING_STATUS_RUNNING), item(6, standby, apigen.RunningStatus_RUNNING_STATUS_RUNNING)},
			wantEndpoints: 1,
		},
		"draining with warming standby": {
			items:         []apigen.InstanceState{item(5, draining, apigen.RunningStatus_RUNNING_STATUS_RUNNING), item(6, standby, apigen.RunningStatus_RUNNING_STATUS_STARTING)},
			wantEndpoints: 1,
		},
	} {
		state := RenderNetState(1, "node-a", tc.items, nil, catalogFor(tc.items...))
		if len(state.DnsServices) != 1 {
			t.Fatalf("%s: dns services = %+v, want exactly one merged service", name, state.DnsServices)
		}
		endpoints := state.DnsServices[0].Endpoints
		if len(endpoints) != tc.wantEndpoints {
			t.Errorf("%s: endpoints = %+v, want %d", name, endpoints, tc.wantEndpoints)
			continue
		}
		if tc.wantEndpoints == 1 && endpoints[0].Address != want.String() {
			t.Errorf("%s: endpoint address = %s, want %s", name, endpoints[0].Address, want)
		}
		if len(state.Ingress) != 1 {
			t.Fatalf("%s: ingress = %+v, want exactly one merged route", name, state.Ingress)
		}
		backends := state.Ingress[0].Https.Value.Backends
		if len(backends) != tc.wantEndpoints {
			t.Errorf("%s: backends = %+v, want %d", name, backends, tc.wantEndpoints)
			continue
		}
		if tc.wantEndpoints == 1 && (backends[0].Address != want.String() || backends[0].Port != 8080) {
			t.Errorf("%s: backend = %+v, want %s:8080", name, backends[0], want)
		}
	}
}

func TestRenderNetStateUsesClusterMapCatalog(t *testing.T) {
	prefix := network.GeneratePrefix()
	previousNetwork := network.Default
	network.SetDefault(network.New(prefix, 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	local := apigen.InstanceState{
		Instance: apigen.Instance{ID: 6, NodeID: 1, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY, Deployment: apigen.DeploymentRef{DeploymentID: 43}},
		Config:   apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: 43, SpaceID: 1, Name: "webapp", Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{httpsIngress("app.example.com", 8080)}}}}},
	}
	catalog := []apigen.ProjectionDnsService{
		{Name: "database", SpaceID: 1, DeploymentID: 42, Ordinals: []apigen.ProjectionDnsOrdinal{{Ordinal: 0}}},
		{Name: "webapp", SpaceID: 1, DeploymentID: 43, Ordinals: []apigen.ProjectionDnsOrdinal{{Ordinal: 0}}},
	}
	state := RenderNetState(1, "node-a", []apigen.InstanceState{local}, nil, catalog)

	databaseAddr, err := prefix.InboundAddr(1, 42, 0)
	if err != nil {
		t.Fatal(err)
	}
	webappAddr, err := prefix.InboundAddr(1, 43, 0)
	if err != nil {
		t.Fatal(err)
	}
	if len(state.DnsServices) != 2 {
		t.Fatalf("dns services = %+v, want the full cluster catalog", state.DnsServices)
	}
	byName := map[string]*apigen.DnsService{}
	for i := range state.DnsServices {
		byName[state.DnsServices[i].Name] = &state.DnsServices[i]
	}
	remote := byName["database"]
	if remote == nil || len(remote.Endpoints) != 1 || remote.Endpoints[0].Address != databaseAddr.String() {
		t.Fatalf("remote service = %+v, want endpoint %s", remote, databaseAddr)
	}
	if len(state.Ingress) != 1 {
		t.Fatalf("ingress = %+v, want the locally configured route", state.Ingress)
	}
	backends := state.Ingress[0].Https.Value.Backends
	if len(backends) != 1 || backends[0].Address != webappAddr.String() || backends[0].Port != 8080 {
		t.Fatalf("backends = %+v, want catalog-derived %s:8080", backends, webappAddr)
	}
}

func TestRenderNetStateEmptyCatalogPublishesNoService(t *testing.T) {
	prefix := network.GeneratePrefix()
	previousNetwork := network.Default
	network.SetDefault(network.New(prefix, 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	local := apigen.InstanceState{
		Instance: apigen.Instance{ID: 5, NodeID: 1, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, Deployment: apigen.DeploymentRef{DeploymentID: 42}},
		Config:   apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: 42, SpaceID: 1, Name: "database", Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL}}}},
	}
	state := RenderNetState(1, "node-a", []apigen.InstanceState{local}, nil, nil)
	if len(state.DnsServices) != 0 {
		t.Fatalf("dns services = %+v, want none: the catalog is the only source of DNS records", state.DnsServices)
	}
}

func TestRenderNetStateIsDeterministicAcrossItemOrder(t *testing.T) {
	prefix := network.GeneratePrefix()
	previousNetwork := network.Default
	network.SetDefault(network.New(prefix, 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	item := func(id, deploymentID uint64, name string, state apigen.InstanceTarget) apigen.InstanceState {
		return apigen.InstanceState{
			Instance: apigen.Instance{ID: id, NodeID: 1, State: state, Deployment: apigen.DeploymentRef{DeploymentID: deploymentID}},
			Config:   apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: deploymentID, SpaceID: 1, Name: name, Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{tlsIngress(name+".example.com", 8443, 5432)}}}}},
			Status:   runnerStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING),
		}
	}
	serving := apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
	standby := apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY
	a := item(5, 42, "alpha", serving)
	b := item(6, 42, "alpha", standby)
	c := item(7, 43, "beta", serving)

	first := RenderNetState(1, "node-a", []apigen.InstanceState{a, b, c}, nil, catalogFor(a, b, c)).Encode()
	second := RenderNetState(1, "node-a", []apigen.InstanceState{c, b, a}, nil, catalogFor(a, b, c)).Encode()
	if !slices.Equal(first, second) {
		t.Fatal("rendered netstate bytes depend on snapshot item order")
	}
}

// A route claimed by two deployments keeps the backends of the lower id alone:
// pooling them would hand the newer deployment a share of the older one's
// traffic. A passthrough claim on an HTTPS hostname is dropped the same way.
func TestRenderNetStateNeverMergesAcrossDeployments(t *testing.T) {
	prefix := network.GeneratePrefix()
	previousNetwork := network.Default
	network.SetDefault(network.New(prefix, 99))
	t.Cleanup(func() { network.SetDefault(previousNetwork) })

	item := func(id, deploymentID uint64, spaceID uint64, routes ...apigen.Ingress) apigen.InstanceState {
		return apigen.InstanceState{
			Instance: apigen.Instance{ID: id, NodeID: 1, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, Deployment: apigen.DeploymentRef{DeploymentID: deploymentID}},
			Config:   apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: deploymentID, SpaceID: spaceID, Name: "app", Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: routes}}}},
			Status:   runnerStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING),
		}
	}
	// The newer deployment has the older instance, so instance
	// order would favour it.
	owner := item(9, 42, 2, httpsIngress("app.example.com", 8080))
	sameRoute := item(5, 43, 3, httpsIngress("app.example.com", 9090))
	shadow := item(6, 44, 3, tlsIngress("app.example.com", 0, 8443))
	items := []apigen.InstanceState{sameRoute, shadow, owner}

	state := RenderNetState(1, "node-a", items, nil, catalogFor(items...))

	ownerAddr, err := prefix.InboundAddr(2, 42, 0)
	if err != nil {
		t.Fatal(err)
	}
	if len(state.Ingress) != 1 || state.Ingress[0].Kind != apigen.IngressKind_INGRESS_KIND_HTTPS {
		t.Fatalf("ingress = %+v, want the owner's HTTPS route alone", state.Ingress)
	}
	if got := state.Ingress[0].Https.Value.Backends; len(got) != 1 || got[0].Address != ownerAddr.String() || got[0].Port != 8080 {
		t.Fatalf("backends = %+v, want %s:8080 alone", got, ownerAddr)
	}
}

func TestRenderNetStateKeepsIngressWithoutReadyBackend(t *testing.T) {
	state := RenderNetState(1, "node-a", []apigen.InstanceState{{
		Config: apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: apigen.DeploymentSpec{Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{tlsIngress("db.example.com", 8443, 5432)}}}}},
	}}, nil, nil)

	if got := len(state.Ingress); got != 1 {
		t.Fatalf("ingress count = %d, want 1", got)
	}
	if got := state.Ingress[0].TlsPassthrough.Value.Backends; len(got) != 0 {
		t.Fatalf("backends = %+v, want none", got)
	}
}

func TestHostResolversFallsBackFromLoopbackStub(t *testing.T) {
	dir := t.TempDir()
	stubPath := filepath.Join(dir, "stub.conf")
	upstreamPath := filepath.Join(dir, "upstream.conf")
	if err := os.WriteFile(stubPath, []byte("nameserver 127.0.0.53\nnameserver ::1\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(upstreamPath, []byte("nameserver 192.0.2.53\nnameserver 2001:db8::53\n"), 0o600); err != nil {
		t.Fatal(err)
	}

	want := []string{"192.0.2.53", "2001:db8::53"}
	if got := hostResolversFromFiles(stubPath, upstreamPath); !slices.Equal(got, want) {
		t.Fatalf("resolvers = %v, want %v", got, want)
	}
}

func TestHostResolversPrefersUsableSystemConfig(t *testing.T) {
	dir := t.TempDir()
	primaryPath := filepath.Join(dir, "primary.conf")
	fallbackPath := filepath.Join(dir, "fallback.conf")
	if err := os.WriteFile(primaryPath, []byte("nameserver 198.51.100.53\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(fallbackPath, []byte("nameserver 192.0.2.53\n"), 0o600); err != nil {
		t.Fatal(err)
	}

	want := []string{"198.51.100.53"}
	if got := hostResolversFromFiles(primaryPath, fallbackPath); !slices.Equal(got, want) {
		t.Fatalf("resolvers = %v, want %v", got, want)
	}
}

func tlsIngress(hostname string, hostPort, containerPort uint32) apigen.Ingress {
	cfg := apigen.TlsPassthroughConfig{ContainerPort: containerPort}
	if hostPort != 0 {
		cfg.HostPort = apigen.Some(hostPort)
	}
	return apigen.Ingress{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{TlsPassthrough: &cfg}}}
}

func httpsIngress(hostname string, containerPort uint32) apigen.Ingress {
	return apigen.Ingress{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: containerPort}}}}
}

func runnerStatus(status apigen.RunningStatus) apigen.Maybe[apigen.InstanceStatus] {
	return apigen.Some(apigen.InstanceStatus{Runner: apigen.Some(apigen.RunnerStatus{Status: status})})
}

func TestPublicationUpdatesIgnorePinnedAssignments(t *testing.T) {
	previous := network.Default
	network.SetDefault(network.New(network.GeneratePrefix(), 99))
	t.Cleanup(func() { network.SetDefault(previous) })
	old := acmeRouteInstance(httpsIngress("stale.test", 8000))
	store := &netStateWriterStore{initial: []apigen.InstanceState{old}, current: []apigen.InstanceState{old}}
	nets := netmapstate.NewHolder()
	publish := func(port uint32, serving bool) {
		net := &apigen.NodeNet{}
		if serving {
			net.Services = []apigen.ProjectionDnsService{{
				DeploymentID: 42, SpaceID: 1, Name: "api", Ordinals: []apigen.ProjectionDnsOrdinal{{Ordinal: 0}},
			}}
		}
		nets.Set(&netmapstate.Snapshot{NodeNet: net, Ingress: []netmapstate.Ingress{{
			DeploymentID: 42, Routes: []apigen.Ingress{tlsIngress("api.test", 443, port)},
		}}})
	}
	path := filepath.Join(t.TempDir(), "netstate.pb")
	publish(8080, true)
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan struct{})
	go func() {
		defer close(done)
		NetStateWriter{Store: store, NodeIdentifier: "node-a", Path: path, Nets: nets}.Run(ctx)
	}()
	defer func() { cancel(); <-done }()
	wait := func(port uint32) {
		t.Helper()
		waitForNetState(t, path, func(s *apigen.WorkerLocalNetState) bool {
			if len(s.Ingress) != 1 || s.Ingress[0].Hostname != "api.test" {
				return false
			}
			backends := s.Ingress[0].TlsPassthrough.Value.Backends
			if port == 0 {
				return len(backends) == 0
			}
			return len(backends) == 1 && backends[0].Port == port
		})
	}
	wait(8080)
	publish(9000, true)
	wait(9000)
	publish(9000, false)
	wait(0)
	nets.Set(&netmapstate.Snapshot{NodeNet: &apigen.NodeNet{}, Ingress: []netmapstate.Ingress{}})
	waitForNetState(t, path, func(s *apigen.WorkerLocalNetState) bool { return len(s.Ingress) == 0 })
}

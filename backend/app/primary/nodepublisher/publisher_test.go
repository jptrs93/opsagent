package nodepublisher

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"math/rand"
	"net/netip"
	"path/filepath"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const testWGKeyC = "Q0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0NDQ0M="

type testCluster struct {
	t      *testing.T
	store  *state.Engine
	prefix network.Prefix
	nodes  []*state.Node
}

func newTestCluster(t *testing.T, dbPath string) *testCluster {
	t.Helper()
	store := statetest.Open(dbPath)
	store.HoldScheduler(true)
	t.Cleanup(func() { store.Close() })
	c := &testCluster{t: t, store: store, prefix: network.GeneratePrefix()}
	config := systemconfig.Default(systemconfig.Initial{})
	config.NetworkUlaPrefix = c.prefix.Bytes()
	if _, err := systemconfig.InitializeService(store, *config); err != nil {
		t.Fatal(err)
	}
	c.nodes = append(c.nodes, c.addPrimaryNode("primary", "primary", "192.0.2.10", testWGKeyA, "192.0.2.10", "2001:db8::10"))
	c.nodes = append(c.nodes, c.addPrimaryNode("second", "second-id", "192.0.2.20", testWGKeyB, "192.0.2.20"))
	return c
}

func (c *testCluster) addPrimaryNode(name, identifier, underlay, wgKey string, hostAddresses ...string) *state.Node {
	node := nodestest.EnsureNode(c.store, name, identifier, netip.MustParseAddr(underlay), wgKey)
	return c.report(node, underlay, wgKey, hostAddresses...)
}

func (c *testCluster) report(node *state.Node, underlay, wgKey string, hostAddresses ...string) *state.Node {
	addresses := make([]apigen.IpAddress, 0, len(hostAddresses))
	for _, a := range hostAddresses {
		addresses = append(addresses, mustAddr(a))
	}
	_, err := statetest.ReportNode(c.store, node.ID, func(r *apigen.NodeReported) {
		r.UnderlayAddress, r.WgPublicKey, r.HostAddresses = mustAddr(underlay), wgKey, apigen.CanonicalAddresses(addresses)
	})
	if err != nil && !errors.Is(err, state.ErrUnchanged) {
		c.t.Fatalf("report of node %d: %v", node.ID, err)
	}
	for _, n := range nodes.ListNodes(c.store.Queries()) {
		if n.ID == node.ID {
			return n
		}
	}
	c.t.Fatalf("node %d not listed", node.ID)
	return nil
}

func (c *testCluster) enroll(name, identifier, underlay, wgKey string) *state.Node {
	c.t.Helper()
	return nodestest.Enroll(c.store, name, apigen.NodeReported{Identifier: identifier, UnderlayAddress: mustAddr(underlay), WgPublicKey: wgKey, HostAddresses: []apigen.IpAddress{mustAddr(underlay)}})
}

func (c *testCluster) blockSeq() int64 {
	return erru.Must(c.store.Queries().LastBlockSeq(context.Background()))
}

func virtualSpec(hostname string) *apigen.DeploymentSpec {
	spec := statetest.NonEmptySpec()
	spec.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
	if hostname != "" {
		spec.Networking.Ingress = []apigen.Ingress{{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: 8080, PathPrefix: "/", BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1}}}}}
	}
	return spec
}

// assertCacheMatchesTables is the fold oracle: the tree and the scopes that
// the mutations edited must equal the ones built from the tables now.
func assertCacheMatchesTables(t *testing.T, p *Publisher, stage string) {
	t.Helper()
	last := erru.Must(p.store.Queries().LastBlockSeq(context.Background()))
	if applied := p.AppliedBlockSeq(); applied != last {
		t.Fatalf("%s: applied block %d, tables at %d", stage, applied, last)
	}
	if err := p.store.CheckProjection(context.Background()); err != nil {
		t.Fatalf("%s: projection tree differs from one built from the tables: %v", stage, err)
	}
}

func encodeInputs(in renderInputs) []byte {
	var buf bytes.Buffer
	for _, node := range in.nodes {
		buf.Write(node.Encode())
	}
	for i := range in.instances {
		buf.Write(in.instances[i].Encode())
	}
	for _, record := range in.deployments {
		buf.Write(record.Encode())
	}
	for _, policy := range in.policies {
		buf.Write(policy.Encode())
	}
	fmt.Fprintf(&buf, "%v", in.deploymentSpaces)
	return buf.Bytes()
}

func describeInputs(in renderInputs) string {
	var ids []string
	for _, node := range in.nodes {
		ids = append(ids, fmt.Sprintf("node %d %s", node.ID, node.Reported.WgPublicKey))
	}
	for i := range in.instances {
		ids = append(ids, fmt.Sprintf("instance %d@%d dep %d v%d %v", in.instances[i].Instance.ID, in.instances[i].Instance.NodeID, in.instances[i].Instance.Deployment.DeploymentID, in.instances[i].Instance.Deployment.Version, in.instances[i].Instance.State))
	}
	for _, record := range in.deployments {
		ids = append(ids, fmt.Sprintf("deployment %d v%d %s space %d", record.Deployment.ID, record.Version(), record.Deployment.Name, record.Deployment.SpaceID))
	}
	for _, policy := range in.policies {
		ids = append(ids, fmt.Sprintf("policy %d", policy.ID))
	}
	return fmt.Sprint(ids)
}

func withoutPeerPublish(m *oracleMap, nodeID uint64) *oracleMap {
	out := *m
	out.Nodes = slices.Clone(m.Nodes)
	for i := range out.Nodes {
		if out.Nodes[i].NodeID != nodeID {
			out.Nodes[i].IngressPublish = nil
		}
	}
	return &out
}

// assertMapsMatchFullRender is the assembly oracle: the map assembled for
// every node from its pruned tree equals the map the per-node render over the
// tables produces, and is stamped with the applied block.
func assertMapsMatchFullRender(t *testing.T, p *Publisher, stage string) map[uint64]*oracleMap {
	t.Helper()
	tables, _, err := seedCache(context.Background(), p.store.Queries())
	if err != nil {
		t.Fatal(err)
	}
	prefix, err := projection.ClusterPrefix(p.store.Projection().Tree())
	if err != nil {
		t.Fatal(err)
	}
	inputs := tables.inputs()
	rc := prepareRender(prefix, inputs, renderIngressPlan(inputs))
	applied := p.AppliedBlockSeq()
	contents := make(map[uint64]*oracleMap)
	for _, nodeID := range rc.nodeIDs {
		want := withoutPeerPublish(rc.renderNode(nodeID), nodeID)
		snapshot, err := p.SnapshotForNode(nodeID)
		if err != nil {
			t.Fatalf("%s: node %d has no projection; full render has a map: %v", stage, nodeID, err)
		}
		got := *derivedOf(t, snapshot, nodeID).Map
		if !bytes.Equal(canonicalContent(&got), canonicalContent(want)) {
			t.Fatalf("%s: node %d map differs from a full render\n got: %+v\nwant: %+v", stage, nodeID, got, want)
		}
		held, err := projection.Receive(nil, nodeID, &snapshot.Tree.Value)
		if err != nil {
			t.Fatalf("%s: node %d snapshot tree refused: %v", stage, nodeID, err)
		}
		if diff := netsAgree(held.Tree, held.Scope, nodeID, want); diff != "" {
			t.Fatalf("%s: node %d: the network read from the tree differs from the old pipeline over the full render: %s", stage, nodeID, diff)
		}
		if got.NodeChangedSeq != applied {
			t.Fatalf("%s: node %d snapshot map stamped %d, the applied block is %d", stage, nodeID, got.NodeChangedSeq, applied)
		}
		contents[nodeID] = want
	}
	routeChanged := p.store.RouteChanged()
	for nodeID := range routeChanged {
		if _, ok := contents[nodeID]; !ok {
			t.Fatalf("%s: node %d holds a route-changed block but is outside the full render", stage, nodeID)
		}
	}
	for nodeID := range contents {
		if at, ok := routeChanged[nodeID]; !ok || at > applied {
			t.Fatalf("%s: node %d route-changed block %d (held=%v), the applied block is %d", stage, nodeID, at, ok, applied)
		}
	}
	return contents
}

func routeChangedOf(p *Publisher, nodeID uint64) int64 {
	return p.store.RouteChanged()[nodeID]
}

func routesOf(m *oracleMap) []byte {
	routes := oracleMap{UlaPrefix: m.UlaPrefix, Routes: m.Routes}
	return routes.encode()
}

type followed struct {
	nodeID   uint64
	follower *projection.Follower
	updates  <-chan *apigen.NodeProjection
}

func (f *followed) derive(t testing.TB, update *apigen.NodeProjection) *derivedMap {
	t.Helper()
	if !update.Tree.Present {
		return &derivedMap{Derived: &projection.Derived{BlockSeq: update.BlockSeq}}
	}
	decoded, err := apigen.DecodeProjectionFrame(update.Tree.Value.Encode())
	if err != nil {
		t.Fatal(err)
	}
	derived, err := f.follower.Apply(decoded)
	if err != nil {
		t.Fatalf("node %d refused a frame at block %d (snapshot=%v): %v", f.nodeID, decoded.BlockSeq, decoded.Snapshot, err)
	}
	out, err := derivedWithMap(f.follower, f.nodeID, derived)
	if err != nil {
		t.Fatalf("node %d: the map of the frame at block %d does not assemble: %v", f.nodeID, decoded.BlockSeq, err)
	}
	return out
}

func follow(t *testing.T, p *Publisher, nodeID uint64) (*followed, apigen.NodeProjection, *derivedMap, func()) {
	t.Helper()
	snapshot, updates, unsubscribe := mustSubscribe(t, p, nodeID)
	f := &followed{nodeID: nodeID, follower: projection.NewFollower(nodeID), updates: updates}
	return f, snapshot, f.derive(t, &snapshot), unsubscribe
}

func (f *followed) next(t *testing.T, stage string) (*apigen.NodeProjection, *derivedMap) {
	t.Helper()
	update := drainOne(t, f.updates, f.nodeID, stage)
	if update == nil {
		return nil, nil
	}
	return update, f.derive(t, update)
}

type shadow struct {
	*followed
	instances   map[uint64]apigen.NodeInstance
	netMap      *oracleMap
	acme        []apigen.NodeAcmeAttempt
	deployments [][2]uint64
}

func encodeAttempts(attempts []apigen.NodeAcmeAttempt) []byte {
	var out []byte
	for i := range attempts {
		out = append(out, attempts[i].Encode()...)
	}
	return out
}

func writeAttempt(t *testing.T, store *state.Engine, id uint64, hostname string, issuanceState apigen.AcmeIssuanceState) uint64 {
	t.Helper()
	ctx := context.Background()
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		kind := pq.Update
		if id == 0 {
			kind = pq.Create
			id = erru.Must(q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT))
		}
		attempt := apigen.AcmeIssuanceAttempt{ID: id, Hostname: hostname, Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: issuanceState}
		b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(kind, id, attempt))
		return nil
	})
	if err != nil {
		t.Fatalf("writing attempt for %s: %v", hostname, err)
	}
	return id
}

func deleteAttempt(t *testing.T, store *state.Engine, id uint64) {
	t.Helper()
	ctx := context.Background()
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, id))
		return nil
	})
	if err != nil {
		t.Fatalf("deleting attempt %d: %v", id, err)
	}
}

func livePairs(live *apigen.NodeDeployments) [][2]uint64 {
	if live == nil {
		return nil
	}
	pairs := make([][2]uint64, 0, len(live.Live))
	for _, pair := range live.Live {
		pairs = append(pairs, [2]uint64{pair.DeploymentID, pair.VolumeID})
	}
	return pairs
}

func ownVolumes(ids ...uint64) [][2]uint64 {
	pairs := make([][2]uint64, 0, len(ids))
	for _, id := range ids {
		pairs = append(pairs, [2]uint64{id, id})
	}
	return pairs
}

func (s *shadow) fold(derived *derivedMap, update *apigen.NodeProjection) {
	if derived.Snapshot {
		s.instances = make(map[uint64]apigen.NodeInstance)
	}
	for _, row := range derived.Instances {
		if row.Instance.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			delete(s.instances, row.Instance.ID)
			continue
		}
		s.instances[row.Instance.ID] = row
	}
	if derived.Map != nil {
		s.netMap = derived.Map
	}
	if derived.Live != nil {
		s.deployments = livePairs(derived.Live)
	}
	if derived.AcmeChanged {
		s.acme = derived.Acme
	}
}

func (s *shadow) assertEquals(t *testing.T, snapshot apigen.NodeProjection, nodeID uint64) {
	t.Helper()
	derived := derivedOf(t, snapshot, nodeID)
	if len(s.instances) != len(derived.Instances) {
		t.Fatalf("node %d: folded %d instances, snapshot has %d", nodeID, len(s.instances), len(derived.Instances))
	}
	for _, row := range derived.Instances {
		got, ok := s.instances[row.Instance.ID]
		got.StatusVersion, row.StatusVersion = 0, 0
		if !ok || !bytes.Equal(got.Encode(), row.Encode()) {
			t.Fatalf("node %d: folded instance %d = %+v, snapshot %+v", nodeID, row.Instance.ID, got, row)
		}
	}
	if !bytes.Equal(canonicalContent(s.netMap), canonicalContent(derived.Map)) {
		t.Fatalf("node %d: folded map %+v, snapshot %+v", nodeID, s.netMap, derived.Map)
	}
	if s.netMap.NodeChangedSeq > derived.Map.NodeChangedSeq {
		t.Fatalf("node %d: folded map stamped %d, past the snapshot at %d", nodeID, s.netMap.NodeChangedSeq, derived.Map.NodeChangedSeq)
	}
	if derived.Live == nil || !slices.Equal(s.deployments, livePairs(derived.Live)) {
		t.Fatalf("node %d: folded live deployments %v, snapshot %+v", nodeID, s.deployments, derived.Live)
	}
	if !bytes.Equal(encodeAttempts(s.acme), encodeAttempts(derived.Acme)) {
		t.Fatalf("node %d: folded attempts %+v, snapshot %+v", nodeID, s.acme, derived.Acme)
	}
	held := s.follower.Held()
	fresh, err := projection.Receive(nil, nodeID, &snapshot.Tree.Value)
	if err != nil {
		t.Fatalf("node %d: snapshot tree refused: %v", nodeID, err)
	}
	if !slices.EqualFunc(held.Scope, fresh.Scope, func(a, b projection.Path) bool { return projection.ComparePaths(a, b) == 0 }) {
		t.Fatalf("node %d: merged tree has scope %v, a snapshot has %v", nodeID, held.Scope, fresh.Scope)
	}
	for _, p := range fresh.Scope {
		merged, has := held.Tree.HashAt(p)
		want, exists := fresh.Tree.HashAt(p)
		if has != exists || merged != want {
			t.Fatalf("node %d: merged tree has %x at %v (held=%v), a snapshot has %x (held=%v)", nodeID, merged[:8], p, has, want[:8], exists)
		}
	}
}

func mustSnapshot(t *testing.T, p *Publisher, nodeID uint64) apigen.NodeProjection {
	t.Helper()
	snapshot, err := p.SnapshotForNode(nodeID)
	if err != nil {
		t.Fatalf("snapshot of node %d: %v", nodeID, err)
	}
	return snapshot
}

func derivedOf(t *testing.T, snapshot apigen.NodeProjection, nodeID uint64) *derivedMap {
	t.Helper()
	follower := projection.NewFollower(nodeID)
	derived, err := follower.Apply(&snapshot.Tree.Value)
	if err != nil {
		t.Fatalf("the snapshot of node %d does not read back: %v", nodeID, err)
	}
	out, err := derivedWithMap(follower, nodeID, derived)
	if err != nil || out.Map == nil || out.Live == nil {
		t.Fatalf("the snapshot of node %d does not read back: %v", nodeID, err)
	}
	return out
}

func mustDerived(t *testing.T, p *Publisher, nodeID uint64) *derivedMap {
	t.Helper()
	return derivedOf(t, mustSnapshot(t, p, nodeID), nodeID)
}

func mustSubscribe(t *testing.T, p *Publisher, nodeID uint64) (apigen.NodeProjection, <-chan *apigen.NodeProjection, func()) {
	t.Helper()
	snapshot, updates, unsubscribe, err := p.Subscribe(nodeID)
	if err != nil {
		t.Fatalf("subscribe node %d: %v", nodeID, err)
	}
	return snapshot, updates, unsubscribe
}

func drainOne(t *testing.T, updates <-chan *apigen.NodeProjection, nodeID uint64, stage string) *apigen.NodeProjection {
	t.Helper()
	var got *apigen.NodeProjection
	for {
		select {
		case update, ok := <-updates:
			if !ok {
				t.Fatalf("%s: node %d queue closed", stage, nodeID)
			}
			if got != nil {
				t.Fatalf("%s: node %d received two updates for one commit: %d and %d", stage, nodeID, got.BlockSeq, update.BlockSeq)
			}
			got = update
		default:
			return got
		}
	}
}

func TestPublisherFoldMatchesTablesAndFullRender(t *testing.T) {
	for _, seed := range []int64{1, 7, 23, 101} {
		t.Run(fmt.Sprintf("seed%d", seed), func(t *testing.T) {
			testPublisherFoldMatchesTablesAndFullRender(t, seed)
		})
	}
}

func testPublisherFoldMatchesTablesAndFullRender(t *testing.T, seed int64) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	third := c.enroll("third", "third-id", "192.0.2.30", testWGKeyC)
	c.nodes = append(c.nodes, third)
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	assertCacheMatchesTables(t, p, "seed")
	previous := assertMapsMatchFullRender(t, p, "seed")

	subs := make(map[uint64]*shadow)
	for _, node := range c.nodes {
		f, snapshot, derived, unsubscribe := follow(t, p, node.ID)
		defer unsubscribe()
		if snapshot.BlockSeq != c.blockSeq() {
			t.Fatalf("node %d snapshot block %d, store at %d", node.ID, snapshot.BlockSeq, c.blockSeq())
		}
		subs[node.ID] = &shadow{followed: f}
		subs[node.ID].fold(derived, &snapshot)
	}

	rng := rand.New(rand.NewSource(seed))
	type instance struct {
		id    uint64
		node  uint64
		state apigen.InstanceTarget
	}
	var deployments []uint64
	var hostnames []string
	var attempts []uint64
	nextOrdinal := make(map[uint64]uint32)
	var created []*instance
	var policies []uint64
	ctx := apigen.Context{}
	spaces := []uint64{nodes.DefaultSpaceID, 2, 3}
	pickNode := func() *state.Node { return c.nodes[rng.Intn(len(c.nodes))] }
	step := 0
	run := func(what string, op func()) {
		step++
		before := c.blockSeq()
		op()
		stage := fmt.Sprintf("step %d (%s)", step, what)
		assertCacheMatchesTables(t, p, stage)
		contents := assertMapsMatchFullRender(t, p, stage)
		after := c.blockSeq()
		for nodeID, s := range subs {
			update, derived := s.next(t, stage)
			if update == nil {
				continue
			}
			if update.BlockSeq != after {
				t.Fatalf("%s: node %d update block %d, commit was %d", stage, nodeID, update.BlockSeq, after)
			}
			s.fold(derived, update)
		}
		for nodeID, want := range contents {
			held := subs[nodeID].netMap
			if !bytes.Equal(canonicalContent(held), canonicalContent(want)) {
				t.Fatalf("%s: the frames node %d received do not add up to its map\n got: %+v\nwant: %+v", stage, nodeID, held, want)
			}
			prev, ok := previous[nodeID]
			if !ok || bytes.Equal(canonicalContent(prev), canonicalContent(want)) {
				continue
			}
			if after == before {
				t.Fatalf("%s: node %d map changed without a commit", stage, nodeID)
			}
			if held.NodeChangedSeq != after {
				t.Fatalf("%s: node %d map changed and the node holds one stamped %d, commit was %d", stage, nodeID, held.NodeChangedSeq, after)
			}
			if !bytes.Equal(routesOf(prev), routesOf(want)) && routeChangedOf(p, nodeID) != after {
				t.Fatalf("%s: node %d routes changed and its route-changed block is %d, commit was %d", stage, nodeID, routeChangedOf(p, nodeID), after)
			}
		}
		previous = contents
	}

	for i := 0; i < 160; i++ {
		switch choice := rng.Intn(16); {
		case choice == 14 && len(hostnames) > 0:
			run("write attempt", func() {
				states := []apigen.AcmeIssuanceState{apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED, apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED}
				attempts = append(attempts, writeAttempt(t, c.store, 0, hostnames[rng.Intn(len(hostnames))], states[rng.Intn(len(states))]))
			})
		case choice == 15 && len(attempts) > 0:
			run("delete attempt", func() {
				index := rng.Intn(len(attempts))
				deleteAttempt(t, c.store, attempts[index])
				attempts = slices.Delete(attempts, index, index+1)
			})
		case choice <= 1 || len(deployments) == 0:
			run("create deployment", func() {
				hostname := ""
				if rng.Intn(3) == 0 {
					hostname = fmt.Sprintf("app%d.example.test", step)
					hostnames = append(hostnames, hostname)
				}
				record := statetest.MustCreateDeploymentForNode(c.store, ctx, spaces[rng.Intn(len(spaces))], fmt.Sprintf("d%d", step), pickNode().ID, virtualSpec(hostname))
				deployments = append(deployments, record.Deployment.ID)
			})
		case choice == 2:
			run("update spec", func() {
				id := deployments[rng.Intn(len(deployments))]
				hostnames = append(hostnames, fmt.Sprintf("v%d.example.test", step))
				statetest.UpdateDeploymentSpec(c.store, ctx, id, virtualSpec(fmt.Sprintf("v%d.example.test", step)))
			})
		case choice == 3:
			run("rename", func() {
				id := deployments[rng.Intn(len(deployments))]
				statetest.RenameDeployment(c.store, ctx, id, fmt.Sprintf("renamed%d", step))
			})
		case choice == 5 && len(deployments) > 1:
			run("delete deployment", func() {
				index := rng.Intn(len(deployments))
				statetest.DeleteDeployment(c.store, ctx, deployments[index])
				deployments = slices.Delete(deployments, index, index+1)
			})
		case choice <= 8:
			run("create instance", func() {
				id := deployments[rng.Intn(len(deployments))]
				record := erru.Must(c.store.Queries().GetLatestDeployment(context.Background(), id))
				ordinal := nextOrdinal[id]
				nextOrdinal[id]++
				target := apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
				if rng.Intn(4) == 0 {
					target = apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY
				}
				inst := statetest.CreateInstance(c.store, id, record.Version(), pickNode().ID, ordinal, target)
				created = append(created, &instance{id: inst.ID, node: inst.NodeID, state: target})
			})
		case choice <= 10 && len(created) > 0:
			run("transition instance", func() {
				index := rng.Intn(len(created))
				inst := created[index]
				var next apigen.InstanceTarget
				switch inst.state {
				case apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING:
					next = apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING
				case apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY:
					next = apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE
				case apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING:
					next = apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE
				default:
					next = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
				}
				statetest.SetInstanceState(c.store, inst.id, next)
				inst.state = next
				if next == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
					created = slices.Delete(created, index, index+1)
				}
			})
		case choice == 11 && len(created) > 0:
			run("replicated status", func() {
				inst := created[rng.Intn(len(created))]
				held := erru.Must(c.store.Queries().StatusVersion(context.Background(), apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, inst.id))
				if err := statetest.StateStatuses(c.store, inst.node, apigen.StatusVersion{Version: held + 1, Status: apigen.InstanceStatus{InstanceID: inst.id, UpdatedAt: apigen.Some(time.Now())}}); err != nil {
					t.Fatal(err)
				}
			})
		case choice == 12:
			run("policy", func() {
				policy := &apigen.NetworkPolicy{
					Action:      apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW,
					Source:      apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Space: &apigen.SpacePeer{SpaceID: spaces[rng.Intn(len(spaces))]}}}},
					Destination: apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Deployment: &apigen.DeploymentPeer{DeploymentID: deployments[rng.Intn(len(deployments))]}}}},
					Ports:       []apigen.NetPortMatch{{Protocol: apigen.NetProtocol_NET_PROTOCOL_TCP, Range: apigen.PortRange{Start: 8080, End: 8080}}},
				}
				switch {
				case len(policies) == 0 || rng.Intn(3) == 0:
					policies = append(policies, applyNetworkPolicy(c.store, pq.Create, 0, policy))
				case rng.Intn(2) == 0:
					id := policies[rng.Intn(len(policies))]
					applyNetworkPolicy(c.store, pq.Update, id, policy)
				default:
					index := rng.Intn(len(policies))
					applyNetworkPolicy(c.store, pq.Delete, policies[index], policy)
					policies = slices.Delete(policies, index, index+1)
				}
			})
		default:
			run("report node", func() {
				node := pickNode()
				underlay := fmt.Sprintf("192.0.2.%d", 10*int(node.ID)+rng.Intn(3))
				c.report(node, underlay, node.WGPublicKey, underlay, fmt.Sprintf("2001:db8::%d", node.ID))
			})
		}
	}

	for nodeID, s := range subs {
		s.assertEquals(t, mustSnapshot(t, p, nodeID), nodeID)
	}

	for _, id := range deployments {
		if erru.Must(c.store.Queries().GetLatestDeployment(context.Background(), id)).Deployment.PlacementNodeID() == third.ID {
			run("delete deployment", func() { statetest.DeleteDeployment(c.store, ctx, id) })
		}
	}
	run("evict", func() {
		if _, err := statetest.EvictNode(c.store, c.store.Self(), third.ID); err != nil {
			t.Fatal(err)
		}
	})
	for nodeID, s := range subs {
		if nodeID == third.ID {
			continue
		}
		s.assertEquals(t, mustSnapshot(t, p, nodeID), nodeID)
	}
	if _, err := p.SnapshotForNode(third.ID); err == nil {
		t.Fatal("evicted node still has a projection")
	}
}

func TestPublisherStatusWritesProduceNoUpdate(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	node := c.nodes[0]
	record := statetest.MustCreateDeploymentForNode(c.store, apigen.Context{}, nodes.DefaultSpaceID, "api", node.ID, virtualSpec(""))
	inst := statetest.CreateInstance(c.store, record.Deployment.ID, record.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	_, updates, unsubscribe := mustSubscribe(t, p, node.ID)
	defer unsubscribe()
	if snapshot := mustDerived(t, p, node.ID); len(snapshot.Instances) != 1 || snapshot.Instances[0].StatusVersion != 0 {
		t.Fatalf("instances before any status = %+v", snapshot.Instances)
	}
	for version := uint32(1); version <= 2; version++ {
		if err := statetest.StateStatuses(c.store, node.ID, apigen.StatusVersion{Version: version, Status: apigen.InstanceStatus{InstanceID: inst.ID, UpdatedAt: apigen.Some(time.Now())}}); err != nil {
			t.Fatal(err)
		}
	}
	for range 2 {
		if update := drainOne(t, updates, node.ID, "status"); update != nil {
			t.Fatalf("status write produced update %+v", update)
		}
	}
	if p.AppliedBlockSeq() != c.blockSeq() {
		t.Fatalf("applied block %d after the status write, store at %d", p.AppliedBlockSeq(), c.blockSeq())
	}
	fresh := mustDerived(t, p, node.ID)
	if len(fresh.Instances) != 1 || fresh.Instances[0].StatusVersion != 2 {
		t.Fatalf("instances after the status = %+v", fresh.Instances)
	}
}

func TestPublisherSnapshotThenUpdatesAreContiguous(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	node := c.nodes[0]
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	f, snapshot, first, unsubscribe := follow(t, p, node.ID)
	defer unsubscribe()
	if snapshot.BlockSeq != c.blockSeq() || first.Map == nil || first.Map.TargetNodeID != node.ID || first.Map.NodeChangedSeq != snapshot.BlockSeq {
		t.Fatalf("snapshot = %+v, store at %d", snapshot, c.blockSeq())
	}
	record := statetest.MustCreateDeploymentForNode(c.store, apigen.Context{}, nodes.DefaultSpaceID, "api", node.ID, virtualSpec(""))
	created, derived := f.next(t, "deployment create")
	if created == nil || len(derived.Instances) != 0 || derived.Map != nil || derived.Live == nil || !slices.Equal(livePairs(derived.Live), ownVolumes(record.Deployment.ID)) {
		t.Fatalf("a deployment without placements changed more than the node's live deployments: %+v", derived)
	}
	statetest.CreateInstance(c.store, record.Deployment.ID, record.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	update, derived := f.next(t, "instance create")
	if update == nil || update.BlockSeq != snapshot.BlockSeq+2 || update.BlockSeq != c.blockSeq() {
		t.Fatalf("update after snapshot %d = %+v (store at %d)", snapshot.BlockSeq, update, c.blockSeq())
	}
	if len(derived.Instances) != 1 || derived.Map == nil || derived.Map.NodeChangedSeq != update.BlockSeq {
		t.Fatalf("instance commit update = %+v, want the row and the map in one update", derived)
	}
	if len(derived.Map.Routes) == 0 {
		t.Fatalf("map after scheduling carries no routes: %+v", derived.Map)
	}
}

func TestPublisherQueueOverflowDropsTheSession(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	node := c.nodes[0]
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	_, updates, unsubscribe := mustSubscribe(t, p, node.ID)
	defer unsubscribe()
	for i := 0; i <= queueSize; i++ {
		c.report(node, fmt.Sprintf("192.0.3.%d", i%250+1), node.WGPublicKey)
	}
	received := 0
	for range updates {
		received++
	}
	if received != queueSize {
		t.Fatalf("received %d updates before the close, want the full queue of %d", received, queueSize)
	}
	fresh, again, unsubscribeAgain := mustSubscribe(t, p, node.ID)
	defer unsubscribeAgain()
	if fresh.BlockSeq != c.blockSeq() {
		t.Fatalf("resubscribed snapshot block %d, store at %d", fresh.BlockSeq, c.blockSeq())
	}
	c.report(node, "192.0.4.1", node.WGPublicKey)
	if update := <-again; update == nil || update.BlockSeq != c.blockSeq() {
		t.Fatalf("update after resubscribe = %+v", update)
	}
}

func TestPublisherRestartCountsEveryRouteAsChangedAtTheCurrentBlock(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	c := newTestCluster(t, dbPath)
	node := c.nodes[0]
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	c.report(node, "192.0.2.11", node.WGPublicKey)
	c.report(node, "192.0.2.12", node.WGPublicKey)
	latest := *mustDerived(t, p, node.ID).Map
	if latest.NodeChangedSeq != c.blockSeq() {
		t.Fatalf("stamp after two reports = %d, store at %d", latest.NodeChangedSeq, c.blockSeq())
	}
	if at := routeChangedOf(p, node.ID); at >= c.blockSeq() {
		t.Fatalf("a report that changed no route moved the route-changed block to %d", at)
	}
	last := c.blockSeq()
	p.Close()
	if err := c.store.Close(); err != nil {
		t.Fatal(err)
	}

	store := statetest.Open(dbPath)
	defer store.Close()
	restarted, err := New(store)
	if err != nil {
		t.Fatal(err)
	}
	defer restarted.Close()
	for _, member := range c.nodes {
		if at := routeChangedOf(restarted, member.ID); at != last {
			t.Fatalf("node %d restarted with route-changed block %d, want the current block %d", member.ID, at, last)
		}
	}
	got := *mustDerived(t, restarted, node.ID).Map
	if got.NodeChangedSeq != last || !bytes.Equal(canonicalContent(&got), canonicalContent(&latest)) {
		t.Fatalf("restarted map %+v, want %+v", got, latest)
	}
	store.RecordApplied(node.ID, last-1)
	if store.DecisionInForce(last) {
		t.Fatal("a node that reported a map from before the restart does not hold the barrier")
	}
	store.RecordApplied(node.ID, last)
	if !store.DecisionInForce(last) {
		t.Fatal("a node that applied its snapshot after the restart holds the barrier")
	}
}

func TestPublisherScopesAcmeByNode(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	hosting, other := c.nodes[0], c.nodes[1]
	record := statetest.MustCreateDeploymentForNode(c.store, apigen.Context{}, nodes.DefaultSpaceID, "web", hosting.ID, virtualSpec("app.example.test"))
	inst := statetest.CreateInstance(c.store, record.Deployment.ID, record.Version(), hosting.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	hostingNode, _, initial, unsubscribeHosting := follow(t, p, hosting.ID)
	defer unsubscribeHosting()
	otherNode, _, _, unsubscribeOther := follow(t, p, other.ID)
	defer unsubscribeOther()
	if !initial.AcmeChanged || len(initial.Acme) != 0 {
		t.Fatalf("snapshot attempts = %+v, want none", initial.Acme)
	}

	app := writeAttempt(t, c.store, 0, "app.example.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED)
	update, derived := hostingNode.next(t, "attempt")
	if update == nil || derived.Snapshot || !derived.AcmeChanged || derived.NetChanged || len(derived.Instances) != 0 {
		t.Fatalf("attempt update = %+v, want the attempt and nothing else", derived)
	}
	if len(derived.Acme) != 1 || derived.Acme[0].Attempt.ID != app || derived.Acme[0].Attempt.Hostname != "app.example.test" || derived.Acme[0].Version != 1 {
		t.Fatalf("hosting node attempts = %+v", derived.Acme)
	}
	if got, _ := otherNode.next(t, "attempt"); got != nil {
		t.Fatalf("a node that does not publish the hostname received %+v", got)
	}

	writeAttempt(t, c.store, 0, "unrelated.example.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED)
	if got, _ := hostingNode.next(t, "unrelated attempt"); got != nil {
		t.Fatalf("the attempt of a hostname no node publishes reached the hosting node: %+v", got)
	}
	if got, _ := otherNode.next(t, "unrelated attempt"); got != nil {
		t.Fatalf("the attempt of a hostname no node publishes reached the other node: %+v", got)
	}

	writeAttempt(t, c.store, app, "app.example.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED)
	if _, derived := hostingNode.next(t, "attempt state"); derived == nil || len(derived.Acme) != 1 || derived.Acme[0].Attempt.State != apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED {
		t.Fatalf("attempt state update = %+v", derived)
	}
	if snapshot := mustDerived(t, p, hosting.ID); len(snapshot.Acme) != 1 || snapshot.Acme[0].Attempt.ID != app || snapshot.Acme[0].Version != 2 {
		t.Fatalf("hosting node snapshot attempts = %+v", snapshot.Acme)
	}
	if snapshot := mustDerived(t, p, other.ID); len(snapshot.Acme) != 0 {
		t.Fatalf("other node snapshot attempts = %+v", snapshot.Acme)
	}
	assertCacheMatchesTables(t, p, "attempts")

	statetest.SetInstanceState(c.store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	if _, derived := hostingNode.next(t, "finalize"); derived == nil || len(derived.Instances) != 0 {
		t.Fatalf("finalize update = %+v", derived)
	}
	if snapshot := mustDerived(t, p, hosting.ID); len(snapshot.Acme) != 1 {
		t.Fatalf("attempts after the instance left = %+v, want the attempt while the deployment still publishes on the node", snapshot.Acme)
	}
	statetest.DeleteDeployment(c.store, apigen.Context{}, record.Deployment.ID)
	hostingNode.next(t, "delete")
	if snapshot := mustDerived(t, p, hosting.ID); len(snapshot.Acme) != 0 {
		t.Fatalf("attempts after the deployment was deleted = %+v, want none", snapshot.Acme)
	}
	assertCacheMatchesTables(t, p, "deleted")
}

func TestPublisherListsLiveDeploymentsByNode(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	node, other := c.nodes[0], c.nodes[1]
	ctx := apigen.Context{}
	running := statetest.MustCreateDeploymentForNode(c.store, ctx, nodes.DefaultSpaceID, "running", node.ID, virtualSpec(""))
	stopped := statetest.MustCreateStoppedDeploymentForNode(c.store, ctx, nodes.DefaultSpaceID, "stopped", node.ID, virtualSpec(""))
	elsewhere := statetest.MustCreateStoppedDeploymentForNode(c.store, ctx, nodes.DefaultSpaceID, "elsewhere", other.ID, virtualSpec(""))
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()

	own, _, snapshot, unsubscribe := follow(t, p, node.ID)
	defer unsubscribe()
	otherNode, _, _, unsubscribeOther := follow(t, p, other.ID)
	defer unsubscribeOther()
	want := ownVolumes(running.Deployment.ID, stopped.Deployment.ID)
	if snapshot.Live == nil || !slices.Equal(livePairs(snapshot.Live), want) {
		t.Fatalf("snapshot live deployments = %+v, want %v", snapshot.Live, want)
	}
	if got := livePairs(mustDerived(t, p, other.ID).Live); !slices.Equal(got, ownVolumes(elsewhere.Deployment.ID)) {
		t.Fatalf("other node live deployments = %v, want [%d]", got, elsewhere.Deployment.ID)
	}

	statetest.SetDeploymentWorkloadState(c.store, ctx, stopped.Deployment.ID, "", false)
	if _, derived := own.next(t, "stopped deployment update"); derived != nil && derived.Live != nil {
		t.Fatalf("an update to a live deployment resent the live deployments: %+v", derived)
	}
	otherNode.next(t, "stopped deployment update")

	statetest.DeleteDeployment(c.store, ctx, stopped.Deployment.ID)
	_, deleted := own.next(t, "deployment delete")
	if deleted == nil || deleted.Live == nil || !slices.Equal(livePairs(deleted.Live), ownVolumes(running.Deployment.ID)) {
		t.Fatalf("update after the delete = %+v, want live deployments [%d]", deleted, running.Deployment.ID)
	}
	if update, derived := otherNode.next(t, "deployment delete"); update != nil {
		t.Fatalf("a delete on another node sent this node an update: %+v", derived)
	}

	statetest.DeleteDeployment(c.store, ctx, elsewhere.Deployment.ID)
	_, emptied := otherNode.next(t, "last deployment delete")
	if emptied == nil || emptied.Live == nil || emptied.Live.Live == nil || len(emptied.Live.Live) != 0 {
		t.Fatalf("update after the node's last deployment was deleted = %+v, want a present empty list", emptied)
	}
}

func TestLiveDeploymentsCarryTheResolvedVolume(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	node := c.nodes[0]
	ctx := apigen.Context{}
	plain := statetest.MustCreateStoppedDeploymentForNode(c.store, ctx, nodes.DefaultSpaceID, "plain", node.ID, virtualSpec(""))
	const volume uint64 = 900
	moved := statetest.MustCreateStoppedDeploymentHoldingVolume(c.store, ctx, nodes.DefaultSpaceID, "moved", node.ID, volume, virtualSpec(""))
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	own, _, snapshot, unsubscribe := follow(t, p, node.ID)
	defer unsubscribe()
	want := [][2]uint64{{plain.Deployment.ID, plain.Deployment.ID}, {moved.Deployment.ID, volume}}
	if !slices.Equal(livePairs(snapshot.Live), want) {
		t.Fatalf("snapshot live deployments = %v, want %v", livePairs(snapshot.Live), want)
	}

	statetest.RenameDeployment(c.store, ctx, moved.Deployment.ID, "renamed")
	if _, derived := own.next(t, "rename"); derived != nil && derived.Live != nil {
		t.Fatalf("an update to a deployment with a volume id resent the live deployments: %+v", derived.Live)
	}

	var clone *apigen.DeploymentRecord
	if err := state.Write(c.store, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		source, err := q.GetLatestDeployment(ctx, moved.Deployment.ID)
		if err != nil {
			return err
		}
		id, err := q.NextDeploymentID(ctx)
		if err != nil {
			return err
		}
		def := source.Deployment
		def.ID = id
		def.Name = "clone"
		def.VolumeID = apigen.Some(source.Deployment.ResolvedVolumeID())
		applied := b.Apply(ctx, pq.DeploymentMutation(pq.Create, &def), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, source.Deployment.ID))
		clone = applied[0].DeploymentRecord()
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	_, handed := own.next(t, "clone and delete in one commit")
	want = [][2]uint64{{plain.Deployment.ID, plain.Deployment.ID}, {clone.Deployment.ID, volume}}
	if handed == nil || !slices.Equal(livePairs(handed.Live), want) {
		t.Fatalf("live deployments after the volume passed to the clone = %+v, want %v in one frame", handed, want)
	}
	if err := c.store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}

	statetest.DeleteDeployment(c.store, ctx, clone.Deployment.ID)
	_, gone := own.next(t, "clone delete")
	if gone == nil || !slices.Equal(livePairs(gone.Live), ownVolumes(plain.Deployment.ID)) {
		t.Fatalf("live deployments after the clone's delete = %+v, want [%d]", gone, plain.Deployment.ID)
	}
}

func promote(t *testing.T, s *state.Engine, old, next uint64) {
	t.Helper()
	ctx := context.Background()
	set := func(q *pq.Queries, id uint64, target apigen.InstanceTarget) (pq.Mutation, error) {
		current, err := q.GetInstance(ctx, id)
		if err != nil {
			return pq.Mutation{}, err
		}
		inst := current.Value
		inst.State = target
		return pq.InstanceMutation(pq.Update, &inst), nil
	}
	err := state.Write(s, s.Self(), func(q *pq.Queries, b *state.Block) error {
		drain, err := set(q, old, apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING)
		if err != nil {
			return err
		}
		serve, err := set(q, next, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
		if err != nil {
			return err
		}
		b.Apply(ctx, drain, serve)
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
}

func TestPromotionOnOneNodeChangesNoRoute(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	first, second := c.nodes[0], c.nodes[1]
	record := statetest.MustCreateDeploymentForNode(c.store, apigen.Context{}, nodes.DefaultSpaceID, "app", first.ID, virtualSpec(""))
	peer := statetest.MustCreateDeploymentForNode(c.store, apigen.Context{}, nodes.DefaultSpaceID, "peer", second.ID, virtualSpec(""))
	statetest.CreateInstance(c.store, peer.Deployment.ID, peer.Version(), second.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	serving := statetest.CreateInstance(c.store, record.Deployment.ID, record.Version(), first.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	standby := statetest.CreateInstance(c.store, record.Deployment.ID, record.Version(), first.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY)
	assertMapsMatchFullRender(t, p, "standby placed")
	before := map[uint64]int64{first.ID: routeChangedOf(p, first.ID), second.ID: routeChangedOf(p, second.ID)}
	for nodeID, at := range before {
		c.store.RecordApplied(nodeID, at)
	}
	other, _, _, unsubscribe := follow(t, p, second.ID)
	defer unsubscribe()

	promote(t, c.store, serving.ID, standby.ID)
	assertCacheMatchesTables(t, p, "promoted on one node")
	assertMapsMatchFullRender(t, p, "promoted on one node")
	for nodeID, at := range before {
		if got := routeChangedOf(p, nodeID); got != at {
			t.Fatalf("a promotion on one node moved the route-changed block of node %d from %d to %d", nodeID, at, got)
		}
	}
	if update, _ := other.next(t, "promoted on one node"); update != nil {
		t.Fatalf("a promotion on one node sent node %d an update: %+v", second.ID, update)
	}
	if !c.store.DecisionInForce(c.blockSeq()) {
		t.Fatal("a promotion that changed no route is held by the barrier")
	}

	moved := statetest.CreateInstance(c.store, record.Deployment.ID, record.Version(), second.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY)
	other.next(t, "standby placed on another node")
	for _, nodeID := range []uint64{first.ID, second.ID} {
		c.store.RecordApplied(nodeID, c.blockSeq())
	}
	promote(t, c.store, standby.ID, moved.ID)
	assertCacheMatchesTables(t, p, "promoted to another node")
	assertMapsMatchFullRender(t, p, "promoted to another node")
	for _, nodeID := range []uint64{first.ID, second.ID} {
		if got := routeChangedOf(p, nodeID); got != c.blockSeq() {
			t.Fatalf("a promotion to another node left the route-changed block of node %d at %d, the commit was %d", nodeID, got, c.blockSeq())
		}
	}
	update, derived := other.next(t, "promoted to another node")
	if update == nil || derived.Map == nil || derived.Map.NodeChangedSeq != c.blockSeq() {
		t.Fatalf("the update for a promotion to another node carries no map at the commit: %+v", derived)
	}
	if c.store.DecisionInForce(c.blockSeq()) {
		t.Fatal("a promotion to another node is in force before either node applied it")
	}
	c.store.RecordApplied(first.ID, c.blockSeq())
	if c.store.DecisionInForce(c.blockSeq()) {
		t.Fatal("a promotion to another node is in force with one node behind")
	}
	c.store.RecordApplied(second.ID, derived.Map.NodeChangedSeq)
	if !c.store.DecisionInForce(c.blockSeq()) {
		t.Fatal("a promotion that both nodes applied is still held by the barrier")
	}

}

// applyNetworkPolicy writes a network policy with no check of its content,
// which the publisher must take as it finds it.
func applyNetworkPolicy(store *state.Engine, kind apigen.MutationKind, id uint64, policy *apigen.NetworkPolicy) uint64 {
	ctx := context.Background()
	err := state.Write(store, apigen.UserAuthor(1), func(q *pq.Queries, b *state.Block) error {
		if kind == pq.Create {
			id = erru.Must(q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY))
		}
		value := *policy
		value.ID = id
		b.Apply(ctx, (&pq.NetworkPolicyEvent{NetworkPolicyID: id, Value: value}).Mutation(kind))
		return nil
	})
	if err != nil {
		panic(err)
	}
	return id
}

// A node reads its first projection as soon as it is a member. The block
// that makes it one states its software, so no projection of a member is
// without the release of the proxy the node starts from, and the route to its
// proxy.
func TestTheFirstProjectionOfAnAcceptedNodeHoldsItsSoftwareAndTheRouteOfItsProxy(t *testing.T) {
	c := newTestCluster(t, filepath.Join(t.TempDir(), "primary.db"))
	c.store.HoldScheduler(false)
	p, err := New(c.store)
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	id, _, err := statetest.RequestEnrollment(c.store, apigen.NodeReported{Identifier: "third-id", UnderlayAddress: mustAddr("192.0.2.30"), WgPublicKey: testWGKeyC})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := p.SnapshotForNode(id); err == nil {
		t.Fatal("a node whose request is open has a projection")
	}
	receipt, err := statetest.AcceptEnrollment(c.store, c.store.Self(), id, "third")
	if err != nil {
		t.Fatal(err)
	}
	if receipt.BlockSeq != c.blockSeq() {
		t.Fatalf("the accept is block %d and the store is at %d: the accept is not one block", receipt.BlockSeq, c.blockSeq())
	}
	if err := p.WaitForBlock(context.Background(), receipt.BlockSeq); err != nil {
		t.Fatal(err)
	}
	snapshot := mustSnapshot(t, p, id)
	if snapshot.BlockSeq != receipt.BlockSeq {
		t.Fatalf("the projection is of block %d, want the block %d of the accept", snapshot.BlockSeq, receipt.BlockSeq)
	}
	follower := projection.NewFollower(id)
	derived, err := follower.Apply(&snapshot.Tree.Value)
	if err != nil {
		t.Fatal(err)
	}
	if len(derived.Instances) != 0 {
		t.Fatalf("the first projection holds the instances %+v, want none", derived.Instances)
	}
	node, err := projection.NodeOf(follower.Held().Tree, id)
	if err != nil || node == nil || !node.Node.Software.Present {
		t.Fatalf("the first projection holds the node %+v (%v), want it with its software", node, err)
	}
	if _, ok := follower.Held().Tree.Leaf(projection.ProxyRoutePath(id)); !ok {
		t.Fatal("the first projection holds no route to the proxy of the node")
	}
}

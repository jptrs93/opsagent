package projection

import (
	"cmp"
	"errors"
	"fmt"
	"maps"
	"reflect"
	"slices"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
)

const (
	systemSpaceID = uint64(network.SystemSpaceID)
	globalSpaceID = uint64(network.GlobalSpaceID)
)

var ErrInconsistent = errors.New("projection fold does not match the mutation it was given")

type versionKey struct {
	id      uint64
	version uint32
}

type versionEntry struct {
	record *apigen.DeploymentRecord
	pins   int
}

type routeRef struct {
	path    Path
	node    uint64
	ordinal uint32
}

type ruleRef struct {
	sourceSpace, sourceDeployment, destSpace, destDeployment uint64
}

type Plan struct {
	Publish     map[uint64][]apigen.IngressPublish
	Published   map[uint64][]uint64
	Diagnostics *apigen.IngressDiagnosticList
}

type Inputs struct {
	Prefix []byte
	Nodes  []*apigen.Node
	// NodeVersions is the version the state holds each node at.
	NodeVersions map[uint64]uint32
	Deployments  []*apigen.DeploymentRecord
	Instances    []apigen.InstanceState
	// StatusVersions is the version of the latest status of each instance
	// that has one.
	StatusVersions map[uint64]uint32
	// NodeStatusVersions is the version of the latest status each node
	// stated of its reconciliation, for each that stated one.
	NodeStatusVersions map[uint64]uint32
	Policies           []*apigen.NetworkPolicy
	Attempts           []*apigen.NodeAcmeAttempt
	// Profiles is every node profile with the version the state holds it at.
	Profiles []*apigen.DesiredProfile
}

// A removed path is the highest one that ceased to exist.
type Change struct {
	Path    Path
	Removed bool
}

type NodeDelta struct {
	Snapshot bool
	Changes  []Change
}

type Changes struct {
	BlockSeq int64
	Nodes    []uint64
	Deltas   map[uint64]*NodeDelta
}

func NodeRouteChanged(delta *NodeDelta) bool {
	if delta.Snapshot {
		return true
	}
	for _, change := range delta.Changes {
		if change.Path[0] == BranchRoutes {
			return true
		}
	}
	return false
}

type before struct {
	existed bool
	leaf    bool
	hash    Hash
}

type Fold struct {
	tree     *Tree
	blockSeq int64

	nodes      map[uint64]*apigen.Node
	instances  map[uint64]*apigen.Instance
	versions   map[versionKey]*versionEntry
	current    map[uint64]*apigen.DeploymentRecord
	policies   map[uint64]*apigen.NetworkPolicy
	watermarks map[uint64]uint32
	// nodeStatuses is the version of the latest status each node stated of
	// its reconciliation.
	nodeStatuses map[uint64]uint32
	profiles     map[uint64]*apigen.DesiredProfile

	byDeployment map[uint64]map[uint64]struct{}
	byNode       map[uint64]map[uint64]struct{}
	attempts     map[uint64]string
	routes       map[uint64]routeRef
	routesByNode map[uint64]map[uint64]struct{}
	routeSpaces  map[uint64]int
	depRoutes    map[uint64]int
	dns          map[uint64]struct{}
	rules        map[uint64]ruleRef
	edges        map[[2]uint64]int

	plan       Plan
	publishers map[uint64]map[uint64]struct{}

	spaceHosts   map[[2]uint64]int
	ingressPeers map[uint64]map[uint64]struct{}
	peerPaths    map[uint64]map[string]struct{}

	scopes map[uint64][]Path
	takers map[string]map[uint64]struct{}

	touched      map[string]before
	rebuilt      bool
	dirty        map[uint64]struct{}
	ingressDirty map[uint64]struct{}
	scopeAll     bool
	scopeNodes   map[uint64]struct{}
	planDirty    bool
	rulesDirty   bool
}

func NewFold() *Fold {
	f := &Fold{}
	f.reset()
	return f
}

func (f *Fold) reset() {
	*f = Fold{
		tree:         NewTree(),
		nodes:        make(map[uint64]*apigen.Node),
		instances:    make(map[uint64]*apigen.Instance),
		versions:     make(map[versionKey]*versionEntry),
		current:      make(map[uint64]*apigen.DeploymentRecord),
		policies:     make(map[uint64]*apigen.NetworkPolicy),
		watermarks:   make(map[uint64]uint32),
		nodeStatuses: make(map[uint64]uint32),
		profiles:     make(map[uint64]*apigen.DesiredProfile),
		byDeployment: make(map[uint64]map[uint64]struct{}),
		byNode:       make(map[uint64]map[uint64]struct{}),
		attempts:     make(map[uint64]string),
		routes:       make(map[uint64]routeRef),
		routesByNode: make(map[uint64]map[uint64]struct{}),
		routeSpaces:  make(map[uint64]int),
		depRoutes:    make(map[uint64]int),
		dns:          make(map[uint64]struct{}),
		rules:        make(map[uint64]ruleRef),
		edges:        make(map[[2]uint64]int),
		plan:         Plan{Diagnostics: &apigen.IngressDiagnosticList{Items: []apigen.IngressDiagnostic{}}},
		publishers:   make(map[uint64]map[uint64]struct{}),
		spaceHosts:   make(map[[2]uint64]int),
		ingressPeers: make(map[uint64]map[uint64]struct{}),
		peerPaths:    make(map[uint64]map[string]struct{}),
		scopes:       make(map[uint64][]Path),
		takers:       make(map[string]map[uint64]struct{}),
		touched:      make(map[string]before),
		dirty:        make(map[uint64]struct{}),
		ingressDirty: make(map[uint64]struct{}),
		scopeNodes:   make(map[uint64]struct{}),
	}
}

func (f *Fold) Tree() *Tree { return f.tree }

func (f *Fold) BlockSeq() int64 { return f.blockSeq }

func (f *Fold) IsMember(nodeID uint64) bool {
	_, ok := f.nodes[nodeID]
	return ok
}

func (f *Fold) Members() []uint64 {
	return slices.Sorted(maps.Keys(f.nodes))
}

func (f *Fold) Scope(nodeID uint64) []Path { return f.scopes[nodeID] }

func (f *Fold) Diagnostics() *apigen.IngressDiagnosticList { return f.plan.Diagnostics }

func (f *Fold) Published() map[uint64][]uint64 { return f.plan.Published }

func (f *Fold) CurrentDeployment(id uint64) *apigen.DeploymentRecord { return f.current[id] }

// An entry is the state of a path now against its state at the last Take, so
// a path written back to the same bytes is not an entry.
func (f *Fold) Take() Changes {
	out := Changes{BlockSeq: f.blockSeq, Deltas: make(map[uint64]*NodeDelta)}
	delta := func(nodeID uint64) *NodeDelta {
		d := out.Deltas[nodeID]
		if d == nil {
			d = &NodeDelta{}
			out.Deltas[nodeID] = d
		}
		return d
	}
	if f.rebuilt {
		for id := range f.nodes {
			delta(id).Snapshot = true
		}
	} else {
		for _, change := range f.resolve() {
			for i := 1; i <= len(change.Path); i++ {
				for nodeID := range f.takers[change.Path[:i].Key()] {
					d := delta(nodeID)
					d.Changes = append(d.Changes, change)
				}
			}
			if at := change.Path; len(at) == 3 && at[0] == BranchNodeExclusive && at[2] == NodeScope {
				if _, member := f.nodes[at[1]]; member {
					delta(at[1]).Snapshot = true
				}
			}
		}
	}
	for id := range out.Deltas {
		f.dirty[id] = struct{}{}
	}
	out.Nodes = slices.Sorted(maps.Keys(f.dirty))
	f.dirty = make(map[uint64]struct{})
	f.touched = make(map[string]before)
	f.rebuilt = false
	return out
}

func (f *Fold) resolve() []Change {
	var out []Change
	removed := make(map[string]struct{})
	for key, was := range f.touched {
		p := PathOf(key)
		exists, leaf, hash := f.tree.probe(p)
		switch {
		case !exists && was.existed:
			top := p
			for len(top) > 1 && !f.tree.Has(top[:len(top)-1]) {
				top = top[:len(top)-1]
			}
			if _, seen := removed[top.Key()]; !seen {
				removed[top.Key()] = struct{}{}
				out = append(out, Change{Path: top, Removed: true})
			}
		case exists && (!was.existed || was.leaf != leaf || (leaf && was.hash != hash)):
			out = append(out, Change{Path: p})
		}
	}
	slices.SortFunc(out, func(a, b Change) int { return ComparePaths(a.Path, b.Path) })
	kept := out[:0]
	var whole []Path
	for _, change := range out {
		covered := false
		for _, branch := range whole {
			if len(change.Path) > len(branch) && change.Path.HasPrefix(branch) {
				covered = true
				break
			}
		}
		if covered {
			continue
		}
		if !change.Removed {
			if _, isLeaf := f.tree.Leaf(change.Path); !isLeaf {
				whole = append(whole, change.Path)
			}
		}
		kept = append(kept, change)
	}
	return kept
}

func (f *Fold) touch(p Path) {
	key := p.Key()
	if _, seen := f.touched[key]; seen {
		return
	}
	exists, leaf, hash := f.tree.probe(p)
	f.touched[key] = before{existed: exists, leaf: leaf, hash: hash}
}

func addTo[K comparable](index map[K]map[uint64]struct{}, key K, id uint64) {
	set := index[key]
	if set == nil {
		set = make(map[uint64]struct{})
		index[key] = set
	}
	set[id] = struct{}{}
}

func removeFrom[K comparable](index map[K]map[uint64]struct{}, key K, id uint64) {
	set := index[key]
	delete(set, id)
	if len(set) == 0 {
		delete(index, key)
	}
}

func (f *Fold) put(p Path, leaf []byte) {
	f.touch(p)
	f.tree.Put(p, leaf)
}

func (f *Fold) del(p Path) {
	f.touch(p)
	f.tree.Delete(p)
}

func (f *Fold) hold(p Path) {
	f.touch(p)
	f.tree.Hold(p)
}

func (f *Fold) release(p Path) {
	f.touch(p)
	f.tree.Release(p)
}

func isMember(status apigen.NodeLifecycleStatus) bool {
	switch status {
	case apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
		apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_UNHEALTHY,
		apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING,
		apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_MISSING:
		return true
	}
	return false
}

func (f *Fold) Seed(blockSeq int64, in Inputs) {
	f.reset()
	f.blockSeq = blockSeq
	maps.Copy(f.nodeStatuses, in.NodeStatusVersions)
	if len(in.Prefix) > 0 {
		f.put(Path{BranchCluster}, in.Prefix)
	}
	for _, profile := range in.Profiles {
		f.profiles[profile.Profile.ID] = profile
	}
	for _, node := range in.Nodes {
		f.nodes[node.ID] = node
		f.putNode(node, in.NodeVersions[node.ID])
		f.refreshProfile(node.ID)
	}
	for _, record := range in.Deployments {
		f.current[record.Deployment.ID] = record
		f.versions[versionKey{record.Deployment.ID, record.Version()}] = &versionEntry{record: record}
	}
	for i := range in.Instances {
		st := &in.Instances[i]
		inst := st.Instance
		if !inst.State.OnNode() {
			continue
		}
		key := versionKey{inst.Deployment.DeploymentID, inst.Deployment.Version}
		entry := f.versions[key]
		if entry == nil {
			record := st.Config
			entry = &versionEntry{record: &record}
			f.versions[key] = entry
		}
		entry.pins++
		f.instances[inst.ID] = &inst
		if version := in.StatusVersions[inst.ID]; version != 0 {
			f.watermarks[inst.ID] = version
		}
		addTo(f.byDeployment, inst.Deployment.DeploymentID, inst.ID)
		addTo(f.byNode, inst.NodeID, inst.ID)
		f.put(Path{BranchNodeExclusive, inst.NodeID, NodeAssigned, inst.ID}, assignmentLeaf(&inst, entry.record))
		f.refreshRoute(inst.ID)
	}
	for _, attempt := range in.Attempts {
		f.putAttempt(attempt)
	}
	for deploymentID := range f.byDeployment {
		if space, ok := f.spaceOf(deploymentID); ok {
			f.refreshDns(deploymentID, space)
		}
	}
	for _, policy := range in.Policies {
		f.policies[policy.ID] = policy
		f.refreshRule(policy.ID)
	}
	for id := range f.nodes {
		f.refreshLive(id)
		f.refreshProxy(id)
	}
	f.planDirty, f.scopeAll, f.rulesDirty = true, true, false
	f.finish()
	f.touched = make(map[string]before)
	f.rebuilt = true
	for id := range f.nodes {
		f.dirty[id] = struct{}{}
	}
}

var mutationOrder = map[apigen.CoreEntityType]int{
	apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:   1,
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:      2,
	apigen.CoreEntityType_CORE_ENTITY_NODE:            3,
	apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:  4,
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE:        5,
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS: 6,

	apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT: 7,
	apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:          8,
	apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:  9,
}

// Apply folds mutations a block applied into the tree, at the number of the
// block. On ErrInconsistent the fold is no longer a function of the entities
// and must be seeded again.
func (f *Fold) Apply(blockSeq int64, applied []apigen.Applied) error {
	var ordered []*apigen.Applied
	for i := range applied {
		if _, ok := mutationOrder[applied[i].Mutation.Type()]; ok {
			ordered = append(ordered, &applied[i])
		}
	}
	if len(ordered) == 0 {
		return nil
	}
	f.blockSeq = blockSeq
	slices.SortStableFunc(ordered, func(a, b *apigen.Applied) int {
		return cmp.Compare(mutationOrder[a.Mutation.Type()], mutationOrder[b.Mutation.Type()])
	})
	for _, a := range ordered {
		m := &a.Mutation
		switch m.Type() {
		case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
			if e := m.Entity(); e != nil && e.Value.SystemConfig != nil && len(e.Value.SystemConfig.NetworkUlaPrefix) > 0 {
				f.put(Path{BranchCluster}, e.Value.SystemConfig.NetworkUlaPrefix)
			}
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			f.applyDeployment(a)
		case apigen.CoreEntityType_CORE_ENTITY_NODE:
			f.applyNode(a)
		case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
			f.applyPolicy(m)
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			if err := f.applyInstance(m); err != nil {
				return err
			}
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			f.applyStatus(m)
		case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:
			f.applyAttempt(a)
		case apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:
			f.applyProfile(a)
		case apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
			f.nodeStatuses[m.EntityID()] = m.Header.Version
		}
	}
	f.finish()
	return nil
}

func (f *Fold) finish() {
	if f.rulesDirty {
		for id := range f.policies {
			f.refreshRule(id)
		}
	}
	if f.planDirty {
		f.refreshPlan()
	}
	for deploymentID := range f.ingressDirty {
		f.refreshIngressPeers(deploymentID)
	}
	clear(f.ingressDirty)
	if f.scopeAll {
		for id := range f.nodes {
			f.refreshScope(id)
		}
	} else {
		for id := range f.scopeNodes {
			f.refreshScope(id)
		}
	}
	f.scopeAll, f.planDirty, f.rulesDirty = false, false, false
	clear(f.scopeNodes)
}

func ingressInput(record *apigen.DeploymentRecord) ingressplan.Deployment {
	return ingressplan.DeploymentFromSpec(record.Deployment.ID, record.Deployment.PlacementNodeID(), record.Deployment.Name, &record.Deployment.Spec)
}

func (f *Fold) applyDeployment(a *apigen.Applied) {
	m := &a.Mutation
	id := m.EntityID()
	prev := f.current[id]
	var next *apigen.DeploymentRecord
	if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
		delete(f.current, id)
		for key, entry := range f.versions {
			if key.id == id && entry.pins <= 0 {
				delete(f.versions, key)
			}
		}
	} else {
		next = a.DeploymentRecord()
		f.versions[versionKey{id, next.Version()}] = &versionEntry{record: next}
		f.current[id] = next
		if prev != nil && prev.Version() != next.Version() {
			if entry := f.versions[versionKey{id, prev.Version()}]; entry != nil && entry.pins <= 0 {
				delete(f.versions, versionKey{id, prev.Version()})
			}
		}
	}
	switch {
	case prev == nil && next == nil:
		return
	case prev == nil || next == nil:
		f.planDirty, f.rulesDirty = true, true
	case !reflect.DeepEqual(ingressInput(prev), ingressInput(next)):
		f.planDirty = true
	}
	for publisher := range f.publishers[id] {
		f.dirty[publisher] = struct{}{}
		f.scopeNodes[publisher] = struct{}{}
	}
	var from, to uint64
	if prev != nil {
		from = prev.Deployment.PlacementNodeID()
	}
	if next != nil {
		to = next.Deployment.PlacementNodeID()
	}
	if from != to {
		f.refreshLive(from)
		f.refreshLive(to)
	}
}

// putNode writes the leaf of a member's own entity, with the version the
// state holds it at.
func (f *Fold) putNode(node *apigen.Node, version uint32) {
	leaf := apigen.NodeEntityLeaf{Node: *node, Version: version}
	f.put(Path{BranchNodeExclusive, node.ID, NodeEntity}, leaf.EncodeUnchecked())
}

// refreshProfile writes the leaf of the profile a member references, with
// the version the state holds it at, and removes it when the member
// references none.
func (f *Fold) refreshProfile(nodeID uint64) {
	at := Path{BranchNodeExclusive, nodeID, NodeProfile}
	node := f.nodes[nodeID]
	if node == nil || !node.Profile.Present || f.profiles[node.Profile.Value] == nil {
		if _, held := f.tree.Leaf(at); held {
			f.del(at)
		}
		return
	}
	f.put(at, f.profiles[node.Profile.Value].Encode())
}

func (f *Fold) applyProfile(a *apigen.Applied) {
	m := &a.Mutation
	id := m.EntityID()
	if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
		delete(f.profiles, id)
	} else {
		value := *m.Entity().Value.NodeProfile
		value.ID = id
		f.profiles[id] = &apigen.DesiredProfile{Profile: value, Version: uint64(a.Metadata.Authorship.Version)}
	}
	for nodeID, node := range f.nodes {
		if node.Profile.Present && node.Profile.Value == id {
			f.refreshProfile(nodeID)
		}
	}
}

func (f *Fold) applyNode(a *apigen.Applied) {
	m := &a.Mutation
	id := m.EntityID()
	prev := f.nodes[id]
	var next *apigen.Node
	if m.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE {
		value := *m.Entity().Value.Node
		value.ID = id
		if isMember(value.Status) {
			next = &value
		}
	}
	if prev == nil && next == nil {
		return
	}
	if next == nil {
		delete(f.nodes, id)
		f.dirty[id] = struct{}{}
		f.refreshPeer(id)
		f.del(Path{BranchNodeExclusive, id, NodeLive})
		f.del(Path{BranchNodeExclusive, id, NodeEntity})
		f.del(Path{BranchNodeExclusive, id, NodeProfile})
		f.dropScope(id)
		f.refreshProxy(id)
		f.planDirty = true
		return
	}
	f.nodes[id] = next
	f.putNode(next, a.Metadata.Authorship.Version)
	f.refreshProfile(id)
	if prev == nil {
		f.refreshLive(id)
		f.refreshProxy(id)
		f.scopeNodes[id] = struct{}{}
		f.planDirty = true
	} else if !slices.Equal(ingressplan.HostAddresses(prev.Reported.HostAddresses), ingressplan.HostAddresses(next.Reported.HostAddresses)) {
		f.planDirty = true
	}
	f.refreshPeer(id)
}

// ProxyRoutePath is the route of the proxy of a node. The proxy is no
// instance of the state: its addresses are those of deployment <node id> in
// space 0, which holds no deployment, at ordinal 0 and instance 1. The fold
// writes the route of each member.
func ProxyRoutePath(nodeID uint64) Path {
	return Path{BranchRoutes, systemSpaceID, nodeID, RoutePlacement, nodesoftware.NetproxyInstanceID}
}

func (f *Fold) refreshProxy(nodeID uint64) {
	path := ProxyRoutePath(nodeID)
	_, held := f.tree.Leaf(path)
	if _, member := f.nodes[nodeID]; member {
		if !held {
			route := apigen.ProjectionRoute{HostingNodeID: nodeID}
			f.put(path, route.Encode())
			f.scopeAll = true
		}
		return
	}
	if held {
		f.del(path)
		f.scopeAll = true
	}
}

func (f *Fold) applyPolicy(m *apigen.Mutation) {
	id := m.EntityID()
	if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
		delete(f.policies, id)
	} else {
		value := *m.Entity().Value.NetworkPolicy
		value.ID = id
		f.policies[id] = &value
	}
	f.refreshRule(id)
}

func (f *Fold) applyStatus(m *apigen.Mutation) {
	id := m.EntityID()
	if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
		delete(f.watermarks, id)
		return
	}
	if _, live := f.instances[id]; !live {
		return
	}
	f.watermarks[id] = m.Header.Version
}

func (f *Fold) unpin(key versionKey) {
	entry := f.versions[key]
	if entry == nil {
		return
	}
	entry.pins--
	if entry.pins <= 0 && f.current[key.id] != entry.record {
		delete(f.versions, key)
	}
}

func assignmentLeaf(inst *apigen.Instance, record *apigen.DeploymentRecord) []byte {
	row := apigen.NodeInstance{Instance: *inst, Config: *record}
	return row.Encode()
}

func (f *Fold) applyInstance(m *apigen.Mutation) error {
	id := m.EntityID()
	prev := f.instances[id]
	var inst apigen.Instance
	final := m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE
	if !final {
		inst = *m.Entity().Value.Instance
		inst.ID = id
		final = !inst.State.OnNode()
	}
	key := versionKey{inst.Deployment.DeploymentID, inst.Deployment.Version}
	var prevKey versionKey
	if prev != nil {
		prevKey = versionKey{prev.Deployment.DeploymentID, prev.Deployment.Version}
	}
	if final {
		if prev == nil {
			return nil
		}
		delete(f.instances, id)
		delete(f.watermarks, id)
		removeFrom(f.byDeployment, prevKey.id, id)
		removeFrom(f.byNode, prev.NodeID, id)
		f.scopeNodes[prev.NodeID] = struct{}{}
		f.del(Path{BranchNodeExclusive, prev.NodeID, NodeAssigned, id})
		f.refreshRoute(id)
		f.refreshDns(prevKey.id, f.configOf(prev).Deployment.SpaceID)
		f.unpin(prevKey)
		return nil
	}
	entry := f.versions[key]
	if entry == nil {
		return fmt.Errorf("%w: instance %d pins deployment %d version %d, which is not held", ErrInconsistent, id, key.id, key.version)
	}
	entry.pins++
	f.instances[id] = &inst
	if prev != nil {
		removeFrom(f.byDeployment, prevKey.id, id)
		if prev.NodeID != inst.NodeID {
			removeFrom(f.byNode, prev.NodeID, id)
			f.scopeNodes[prev.NodeID] = struct{}{}
			f.del(Path{BranchNodeExclusive, prev.NodeID, NodeAssigned, id})
		}
	}
	if prev == nil || prev.NodeID != inst.NodeID || prevKey != key {
		f.scopeNodes[inst.NodeID] = struct{}{}
	}
	addTo(f.byDeployment, key.id, id)
	addTo(f.byNode, inst.NodeID, id)
	f.put(Path{BranchNodeExclusive, inst.NodeID, NodeAssigned, id}, assignmentLeaf(&inst, entry.record))
	f.refreshRoute(id)
	if prev != nil && prevKey.id != key.id {
		f.refreshDns(prevKey.id, f.configOf(prev).Deployment.SpaceID)
	}
	f.refreshDns(key.id, entry.record.Deployment.SpaceID)
	if prev != nil {
		f.unpin(prevKey)
	}
	return nil
}

func (f *Fold) configOf(inst *apigen.Instance) *apigen.DeploymentRecord {
	return f.versions[versionKey{inst.Deployment.DeploymentID, inst.Deployment.Version}].record
}

func isVirtual(record *apigen.DeploymentRecord) bool {
	return record.Deployment.Spec.Networking.Mode == apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
}

func (f *Fold) refreshRoute(instanceID uint64) {
	old, had := f.routes[instanceID]
	var next routeRef
	var leaf []byte
	has := false
	if inst := f.instances[instanceID]; inst != nil {
		record := f.configOf(inst)
		if isVirtual(record) && inst.State.WantsRunning() {
			has = true
			next = routeRef{
				path:    Path{BranchRoutes, record.Deployment.SpaceID, record.Deployment.ID, RoutePlacement, instanceID},
				node:    inst.NodeID,
				ordinal: inst.InstanceOrdinal,
			}
			route := apigen.ProjectionRoute{HostingNodeID: inst.NodeID, Ordinal: inst.InstanceOrdinal}
			leaf = route.Encode()
		}
	}
	if had && (!has || ComparePaths(old.path, next.path) != 0 || old.node != next.node) {
		f.dropRoute(instanceID, old)
	}
	if !has {
		return
	}
	if _, indexed := f.routes[instanceID]; !indexed {
		space, deployment := next.path[1], next.path[2]
		f.routes[instanceID] = next
		addTo(f.routesByNode, next.node, instanceID)
		f.scopeNodes[next.node] = struct{}{}
		f.ingressDirty[deployment] = struct{}{}
		if host := [2]uint64{space, next.node}; space != systemSpaceID {
			if f.spaceHosts[host]++; f.spaceHosts[host] == 1 {
				f.setPeer(Path{BranchPeers, PeersBySpace, space, next.node}, true)
			}
		}
		if f.routeSpaces[space]++; f.routeSpaces[space] == 1 {
			f.scopeAll = true
		}
		if f.depRoutes[deployment]++; f.depRoutes[deployment] == 1 {
			for publisher := range f.publishers[deployment] {
				f.scopeNodes[publisher] = struct{}{}
			}
		}
	}
	f.put(next.path, leaf)
	f.refreshServing(next.path[1], next.path[2], next.ordinal)
}

// refreshServing writes one leaf for each node that serves an ordinal. A
// promotion is two writes in one commit, the old placement to draining and
// then the new one to serving. Between them the leaf stays on the draining
// node, so a promotion on one node changes no leaf under routes.
func (f *Fold) refreshServing(space, deployment uint64, ordinal uint32) {
	serving := make(map[uint64]struct{})
	draining := make(map[uint64]struct{})
	standby := false
	for id := range f.byDeployment[deployment] {
		ref, routed := f.routes[id]
		inst := f.instances[id]
		if !routed || inst == nil || ref.ordinal != ordinal {
			continue
		}
		switch inst.State {
		case apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY:
			standby = true
		case apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING:
			draining[ref.node] = struct{}{}
		default:
			serving[ref.node] = struct{}{}
		}
	}
	if len(serving) == 0 && standby {
		serving = draining
	}
	var written []uint64
	f.tree.Walk(Path{BranchRoutes, space, deployment, RouteServing, uint64(ordinal)}, func(at Path, _ []byte) {
		written = append(written, at[5])
	})
	for _, node := range written {
		if _, keep := serving[node]; !keep {
			f.del(Path{BranchRoutes, space, deployment, RouteServing, uint64(ordinal), node})
		}
	}
	for node := range serving {
		route := apigen.ProjectionRoute{HostingNodeID: node, Ordinal: ordinal, Serving: true}
		f.put(Path{BranchRoutes, space, deployment, RouteServing, uint64(ordinal), node}, route.Encode())
	}
}

func (f *Fold) dropRoute(instanceID uint64, old routeRef) {
	space, deployment := old.path[1], old.path[2]
	f.del(old.path)
	delete(f.routes, instanceID)
	removeFrom(f.routesByNode, old.node, instanceID)
	f.scopeNodes[old.node] = struct{}{}
	f.ingressDirty[deployment] = struct{}{}
	if host := [2]uint64{space, old.node}; space != systemSpaceID {
		if f.spaceHosts[host]--; f.spaceHosts[host] == 0 {
			delete(f.spaceHosts, host)
			f.setPeer(Path{BranchPeers, PeersBySpace, space, old.node}, false)
		}
	}
	if f.routeSpaces[space]--; f.routeSpaces[space] == 0 {
		delete(f.routeSpaces, space)
		f.scopeAll = true
	}
	if f.depRoutes[deployment]--; f.depRoutes[deployment] == 0 {
		delete(f.depRoutes, deployment)
		for publisher := range f.publishers[deployment] {
			f.scopeNodes[publisher] = struct{}{}
		}
	}
	f.refreshServing(space, deployment, old.ordinal)
}

// An ordinal stays established while a standby and a draining placement
// exist together. The promotion commits atomically, so no state shows that
// pair without a serving placement; this keeps the leaf correct against a
// writer that is not routed through the atomic flip.
//
// space is the space of the deployment, which is the same for every version
// of it, so the leaf of a deployment has one path for life.
func (f *Fold) refreshDns(deploymentID, space uint64) {
	ids := slices.Sorted(maps.Keys(f.byDeployment[deploymentID]))
	type ordinalStates struct{ serving, standby, draining bool }
	states := make(map[uint32]*ordinalStates)
	var service *apigen.ProjectionDnsService
	for _, id := range ids {
		inst := f.instances[id]
		record := f.configOf(inst)
		if !isVirtual(record) {
			continue
		}
		if service == nil {
			service = &apigen.ProjectionDnsService{Name: network.DNSLabel(record.Deployment.Name), SpaceID: space, DeploymentID: deploymentID}
		}
		if !inst.State.WantsRunning() {
			continue
		}
		st := states[inst.InstanceOrdinal]
		if st == nil {
			st = &ordinalStates{}
			states[inst.InstanceOrdinal] = st
		}
		switch inst.State {
		case apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY:
			st.standby = true
		case apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING:
			st.draining = true
		default:
			st.serving = true
		}
	}
	_, had := f.dns[deploymentID]
	if had && service == nil {
		f.del(Path{BranchDns, space, deploymentID})
		delete(f.dns, deploymentID)
	}
	if service == nil || !had {
		for id := range f.byDeployment[deploymentID] {
			if route, ok := f.routes[id]; ok {
				f.scopeNodes[route.node] = struct{}{}
			}
		}
		for publisher := range f.publishers[deploymentID] {
			f.scopeNodes[publisher] = struct{}{}
		}
		if had {
			for _, nodeID := range f.hostsOf(deploymentID) {
				f.scopeNodes[nodeID] = struct{}{}
			}
		}
	}
	if service == nil {
		return
	}
	for ordinal, st := range states {
		if st.serving || (st.standby && st.draining) {
			service.Ordinals = append(service.Ordinals, apigen.ProjectionDnsOrdinal{Ordinal: ordinal})
		}
	}
	slices.SortFunc(service.Ordinals, func(a, b apigen.ProjectionDnsOrdinal) int { return cmp.Compare(a.Ordinal, b.Ordinal) })
	f.dns[deploymentID] = struct{}{}
	f.put(Path{BranchDns, space, deploymentID}, service.Encode())
}

func (f *Fold) spaceOf(deploymentID uint64) (uint64, bool) {
	for id := range f.byDeployment[deploymentID] {
		return f.configOf(f.instances[id]).Deployment.SpaceID, true
	}
	return 0, false
}

func (f *Fold) hostsOf(deploymentID uint64) []uint64 {
	seen := make(map[uint64]struct{})
	var out []uint64
	for id := range f.byDeployment[deploymentID] {
		route, routed := f.routes[id]
		if !routed {
			continue
		}
		if _, dup := seen[route.node]; !dup {
			seen[route.node] = struct{}{}
			out = append(out, route.node)
		}
	}
	return out
}

func (f *Fold) resolvePeer(peer apigen.NetworkPolicyPeer) (apigen.NetPolicyPeer, bool) {
	target := peer.Target.Value
	if target.Space != nil {
		return apigen.NetPolicyPeer{SpaceID: target.Space.SpaceID}, true
	}
	if target.Deployment == nil {
		return apigen.NetPolicyPeer{}, false
	}
	record := f.current[target.Deployment.DeploymentID]
	if record == nil {
		return apigen.NetPolicyPeer{}, false
	}
	return apigen.NetPolicyPeer{SpaceID: record.Deployment.SpaceID, DeploymentID: target.Deployment.DeploymentID}, true
}

func rulePaths(policyID uint64, ref ruleRef) (Path, Path) {
	return Path{BranchRules, RulesBySource, ref.sourceSpace, ref.sourceDeployment, policyID},
		Path{BranchRules, RulesByDest, ref.destSpace, ref.destDeployment, policyID}
}

func (f *Fold) refreshRule(policyID uint64) {
	old, had := f.rules[policyID]
	var next ruleRef
	var leaf []byte
	has := false
	if policy := f.policies[policyID]; policy != nil && policy.Action == apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW {
		source, okSource := f.resolvePeer(policy.Source)
		destination, okDestination := f.resolvePeer(policy.Destination)
		if okSource && okDestination {
			has = true
			next = ruleRef{source.SpaceID, source.DeploymentID, destination.SpaceID, destination.DeploymentID}
			ports := make([]apigen.NetPortMatch, 0, len(policy.Ports))
			for _, port := range policy.Ports {
				ports = append(ports, apigen.NetPortMatch{Protocol: port.Protocol, Range: port.Range})
			}
			rule := apigen.NetPolicyRule{Source: source, Destination: destination, Ports: ports}
			leaf = rule.Encode()
		}
	}
	if had && (!has || old != next) {
		bySource, byDest := rulePaths(policyID, old)
		f.del(bySource)
		f.del(byDest)
		delete(f.rules, policyID)
		edge := [2]uint64{old.sourceSpace, old.destSpace}
		if f.edges[edge]--; f.edges[edge] == 0 {
			delete(f.edges, edge)
			f.scopeAll = true
		}
	}
	if !has {
		return
	}
	if _, indexed := f.rules[policyID]; !indexed {
		f.rules[policyID] = next
		edge := [2]uint64{next.sourceSpace, next.destSpace}
		if f.edges[edge]++; f.edges[edge] == 1 {
			f.scopeAll = true
		}
	}
	bySource, byDest := rulePaths(policyID, next)
	f.put(bySource, leaf)
	f.put(byDest, leaf)
}

func (f *Fold) refreshLive(nodeID uint64) {
	if _, member := f.nodes[nodeID]; !member {
		return
	}
	live := apigen.NodeDeployments{Live: []apigen.LiveDeployment{}}
	for id, record := range f.current {
		if record.Deployment.PlacementNodeID() == nodeID {
			live.Live = append(live.Live, apigen.LiveDeployment{DeploymentID: id, VolumeID: record.Deployment.ResolvedVolumeID()})
		}
	}
	slices.SortFunc(live.Live, func(a, b apigen.LiveDeployment) int { return cmp.Compare(a.DeploymentID, b.DeploymentID) })
	f.put(Path{BranchNodeExclusive, nodeID, NodeLive}, live.Encode())
}

func (f *Fold) peerEntry(nodeID uint64) (apigen.ProjectionPeer, bool) {
	node := f.nodes[nodeID]
	if node == nil {
		return apigen.ProjectionPeer{}, false
	}
	underlay := ""
	if addr := node.Reported.UnderlayAddress.Addr(); addr.IsValid() {
		underlay = addr.Unmap().String()
	}
	return apigen.ProjectionPeer{NodeID: nodeID, UnderlayAddress: underlay, WgPublicKey: node.Reported.WgPublicKey, WgListenPort: uint32(network.DefaultWGListenPort)}, true
}

func (f *Fold) refreshPeer(nodeID uint64) {
	entry, member := f.peerEntry(nodeID)
	self := Path{BranchNodeExclusive, nodeID, NodeSelf}
	if !member {
		f.del(self)
	} else {
		own := entry
		own.IngressPublish = f.plan.Publish[nodeID]
		f.put(self, own.Encode())
	}
	for key := range f.peerPaths[nodeID] {
		if member {
			f.put(PathOf(key), entry.Encode())
		} else {
			f.del(PathOf(key))
		}
	}
}

func (f *Fold) setPeer(p Path, in bool) {
	nodeID := p[len(p)-1]
	if !in {
		delete(f.peerPaths[nodeID], p.Key())
		if len(f.peerPaths[nodeID]) == 0 {
			delete(f.peerPaths, nodeID)
		}
		f.del(p)
		return
	}
	if f.peerPaths[nodeID] == nil {
		f.peerPaths[nodeID] = make(map[string]struct{})
	}
	f.peerPaths[nodeID][p.Key()] = struct{}{}
	if entry, member := f.peerEntry(nodeID); member {
		f.put(p, entry.Encode())
	}
}

func (f *Fold) refreshIngressPeers(deploymentID uint64) {
	want := make(map[uint64]struct{})
	if len(f.publishers[deploymentID]) > 0 {
		for publisher := range f.publishers[deploymentID] {
			want[publisher] = struct{}{}
		}
		for _, host := range f.hostsOf(deploymentID) {
			want[host] = struct{}{}
		}
	}
	have := f.ingressPeers[deploymentID]
	for nodeID := range have {
		if _, keep := want[nodeID]; !keep {
			f.setPeer(Path{BranchPeers, PeersByIngress, deploymentID, nodeID}, false)
			f.scopeNodes[nodeID] = struct{}{}
		}
	}
	for nodeID := range want {
		if _, had := have[nodeID]; !had {
			f.setPeer(Path{BranchPeers, PeersByIngress, deploymentID, nodeID}, true)
			f.scopeNodes[nodeID] = struct{}{}
		}
	}
	if len(want) == 0 {
		delete(f.ingressPeers, deploymentID)
	} else {
		f.ingressPeers[deploymentID] = want
	}
}

// refreshPlan expands every deployment's listen selectors over the node
// inventory. Collisions were refused at write time, so what remains is
// expansion plus the legacy fallback for claims stored before set semantics,
// reported as diagnostics.
func (f *Fold) refreshPlan() {
	in := ingressplan.Inputs{}
	for _, id := range slices.Sorted(maps.Keys(f.nodes)) {
		in.Nodes = append(in.Nodes, ingressplan.Node{ID: id, HostAddresses: ingressplan.HostAddresses(f.nodes[id].Reported.HostAddresses)})
	}
	for _, id := range slices.Sorted(maps.Keys(f.current)) {
		in.Deployments = append(in.Deployments, ingressInput(f.current[id]))
	}
	result := ingressplan.Evaluate(in)
	next := Plan{Publish: make(map[uint64][]apigen.IngressPublish, len(result.Publish)), Published: result.PublishedDeployments, Diagnostics: &apigen.IngressDiagnosticList{Items: []apigen.IngressDiagnostic{}}}
	for nodeID, entries := range result.Publish {
		for _, entry := range entries {
			address := ""
			if entry.Address.IsValid() {
				address = entry.Address.String()
			}
			next.Publish[nodeID] = append(next.Publish[nodeID], apigen.IngressPublish{Address: address, Port: entry.Port})
		}
	}
	diagnostics := append(result.Diagnostics(), result.Errors...)
	slices.SortStableFunc(diagnostics, func(a, b ingressplan.Diagnostic) int {
		if c := cmp.Compare(a.DeploymentID, b.DeploymentID); c != 0 {
			return c
		}
		return strings.Compare(a.Message, b.Message)
	})
	for _, diag := range diagnostics {
		next.Diagnostics.Items = append(next.Diagnostics.Items, apigen.IngressDiagnostic{DeploymentID: diag.DeploymentID, Message: diag.Message})
	}
	if !maps.EqualFunc(f.plan.Published, next.Published, func(a, b []uint64) bool { return slices.Equal(a, b) }) {
		f.scopeAll = true
		for nodeID := range f.nodes {
			f.dirty[nodeID] = struct{}{}
		}
	}
	f.plan = next
	for deploymentID := range f.publishers {
		f.ingressDirty[deploymentID] = struct{}{}
	}
	f.publishers = make(map[uint64]map[uint64]struct{})
	for nodeID, deployments := range next.Published {
		for _, deploymentID := range deployments {
			addTo(f.publishers, deploymentID, nodeID)
			f.ingressDirty[deploymentID] = struct{}{}
		}
	}
	for id := range f.nodes {
		f.refreshPeer(id)
	}
}

func (f *Fold) computeScope(nodeID uint64) []Path {
	paths := []Path{{BranchCluster}, {BranchNodeExclusive, nodeID}, ProxyRoutePath(nodeID)}
	own := make(map[uint64]struct{})
	hosted := make(map[uint64]struct{})
	for instanceID := range f.routesByNode[nodeID] {
		route := f.routes[instanceID]
		space, deployment := route.path[1], route.path[2]
		hosted[deployment] = struct{}{}
		own[space] = struct{}{}
		if _, ok := f.dns[deployment]; ok {
			paths = append(paths, Path{BranchDns, space, deployment})
		}
	}
	forward := make(map[uint64]struct{}, len(own))
	spaces := make(map[uint64]struct{}, len(own))
	for space := range own {
		forward[space] = struct{}{}
		spaces[space] = struct{}{}
	}
	for edge := range f.edges {
		if _, ok := own[edge[0]]; ok {
			forward[edge[1]] = struct{}{}
			spaces[edge[1]] = struct{}{}
		}
		if _, ok := own[edge[1]]; ok {
			spaces[edge[0]] = struct{}{}
		}
	}
	if len(own) > 0 {
		forward[globalSpaceID] = struct{}{}
		spaces[globalSpaceID] = struct{}{}
	}
	delete(forward, systemSpaceID)
	delete(spaces, systemSpaceID)
	for space := range spaces {
		paths = append(paths, Path{BranchRoutes, space}, Path{BranchPeers, PeersBySpace, space}, Path{BranchRules, RulesBySource, space}, Path{BranchRules, RulesByDest, space})
	}
	for space := range forward {
		paths = append(paths, Path{BranchDns, space})
	}
	if _, hostsGlobal := own[globalSpaceID]; hostsGlobal {
		for space := range f.routeSpaces {
			if space != systemSpaceID {
				paths = append(paths, Path{BranchRoutes, space}, Path{BranchPeers, PeersBySpace, space})
			}
		}
	}
	for _, hostname := range f.AcmeHostnames(nodeID) {
		paths = append(paths, AcmeHostnamePath(hostname))
	}
	for _, deployment := range f.plan.Published[nodeID] {
		paths = append(paths, Path{BranchPeers, PeersByIngress, deployment})
		space, ok := f.spaceOf(deployment)
		if !ok {
			continue
		}
		if _, ok := f.dns[deployment]; ok {
			paths = append(paths, Path{BranchDns, space, deployment})
		}
		if f.depRoutes[deployment] > 0 {
			paths = append(paths, Path{BranchRoutes, space, deployment})
		}
	}
	for deployment := range hosted {
		if len(f.publishers[deployment]) > 0 {
			paths = append(paths, Path{BranchPeers, PeersByIngress, deployment})
		}
		for publisher := range f.publishers[deployment] {
			if publisher != nodeID {
				paths = append(paths, ProxyRoutePath(publisher))
			}
		}
	}
	return NormalizeScope(paths)
}

func NormalizeScope(paths []Path) []Path {
	slices.SortFunc(paths, ComparePaths)
	out := paths[:0]
	for _, p := range paths {
		if len(out) == 0 || !p.HasPrefix(out[len(out)-1]) {
			out = append(out, p)
		}
	}
	return out
}

func EncodeScope(paths []Path) []byte {
	scope := apigen.ProjectionScope{Paths: make([]apigen.ProjectionPath, 0, len(paths))}
	for _, p := range paths {
		scope.Paths = append(scope.Paths, apigen.ProjectionPath{Elements: p})
	}
	return scope.Encode()
}

func DecodeScope(leaf []byte) ([]Path, error) {
	scope, err := apigen.DecodeProjectionScope(leaf)
	if err != nil {
		return nil, err
	}
	paths := make([]Path, 0, len(scope.Paths))
	for i := range scope.Paths {
		paths = append(paths, Path(scope.Paths[i].Elements))
	}
	return paths, nil
}

func (f *Fold) refreshScope(nodeID uint64) {
	if _, member := f.nodes[nodeID]; !member {
		return
	}
	f.setScope(nodeID, f.computeScope(nodeID))
}

func (f *Fold) setScope(nodeID uint64, next []Path) {
	old := f.scopes[nodeID]
	keep := make(map[string]struct{}, len(next))
	for _, p := range next {
		keep[p.Key()] = struct{}{}
	}
	had := make(map[string]struct{}, len(old))
	for _, p := range old {
		had[p.Key()] = struct{}{}
	}
	for _, p := range next {
		key := p.Key()
		if _, ok := had[key]; ok {
			continue
		}
		addTo(f.takers, key, nodeID)
		f.hold(p)
	}
	for _, p := range old {
		key := p.Key()
		if _, ok := keep[key]; ok {
			continue
		}
		f.leave(key, p, nodeID)
	}
	f.scopes[nodeID] = next
	f.put(Path{BranchNodeExclusive, nodeID, NodeScope}, EncodeScope(next))
}

func (f *Fold) leave(key string, p Path, nodeID uint64) {
	removeFrom(f.takers, key, nodeID)
	if len(f.takers[key]) == 0 {
		f.release(p)
	}
}

func (f *Fold) dropScope(nodeID uint64) {
	f.del(Path{BranchNodeExclusive, nodeID, NodeScope})
	for _, p := range f.scopes[nodeID] {
		f.leave(p.Key(), p, nodeID)
	}
	delete(f.scopes, nodeID)
}

// NodeStatusVersion is the version of the latest status a node stated of its
// reconciliation, and 0 when it stated none.
func (f *Fold) NodeStatusVersion(nodeID uint64) uint32 { return f.nodeStatuses[nodeID] }

func (f *Fold) Watermarks(nodeID uint64) []apigen.ProjectionWatermark {
	var out []apigen.ProjectionWatermark
	for id, inst := range f.instances {
		if version, ok := f.watermarks[id]; ok && inst.NodeID == nodeID {
			out = append(out, apigen.ProjectionWatermark{InstanceID: id, Version: version})
		}
	}
	slices.SortFunc(out, func(a, b apigen.ProjectionWatermark) int { return cmp.Compare(a.InstanceID, b.InstanceID) })
	return out
}

// AcmeHostnames lists the hostnames a node publishes with a certificate
// obtained by ACME: the ACME routes of the deployment versions assigned to
// the node, and of the deployments whose ingress the node publishes.
func (f *Fold) AcmeHostnames(nodeID uint64) []string {
	seen := make(map[string]struct{})
	add := func(record *apigen.DeploymentRecord) {
		for hostname := range ingressplan.AcmeRoutes(&record.Deployment.Spec) {
			seen[hostname] = struct{}{}
		}
	}
	for instanceID := range f.byNode[nodeID] {
		add(f.configOf(f.instances[instanceID]))
	}
	for _, deploymentID := range f.plan.Published[nodeID] {
		if record := f.current[deploymentID]; record != nil {
			add(record)
		}
	}
	return slices.Sorted(maps.Keys(seen))
}

// AcmeClaim is a hostname that a route claims with a certificate obtained by
// ACME: the method its routes state and the nodes that publish it, in order
// of id.
type AcmeClaim struct {
	Method     apigen.AcmeChallenge
	Publishers []uint64
}

// AcmeClaims lists the claimed hostnames. The method is the one of the
// current version of a deployment, and of a version an instance still pins
// when no current version claims the hostname.
func (f *Fold) AcmeClaims() map[string]AcmeClaim {
	out := make(map[string]AcmeClaim)
	for _, inst := range f.instances {
		for hostname, method := range ingressplan.AcmeRoutes(&f.configOf(inst).Deployment.Spec) {
			out[hostname] = AcmeClaim{Method: method}
		}
	}
	for _, record := range f.current {
		for hostname, method := range ingressplan.AcmeRoutes(&record.Deployment.Spec) {
			out[hostname] = AcmeClaim{Method: method}
		}
	}
	for _, nodeID := range slices.Sorted(maps.Keys(f.nodes)) {
		for _, hostname := range f.AcmeHostnames(nodeID) {
			claim := out[hostname]
			claim.Publishers = append(claim.Publishers, nodeID)
			out[hostname] = claim
		}
	}
	return out
}

func Diff(a, b *Fold) error {
	pa, pb := a.tree.Paths(), b.tree.Paths()
	for key, value := range pa {
		other, ok := pb[key]
		if !ok {
			return fmt.Errorf("path %v is in the first tree only", PathOf(key))
		}
		if string(value) != string(other) {
			return fmt.Errorf("path %v differs", PathOf(key))
		}
	}
	for key := range pb {
		if _, ok := pa[key]; !ok {
			return fmt.Errorf("path %v is in the second tree only", PathOf(key))
		}
	}
	if len(a.scopes) != len(b.scopes) {
		return fmt.Errorf("scopes held for %d nodes against %d", len(a.scopes), len(b.scopes))
	}
	for nodeID, scope := range a.scopes {
		if !slices.EqualFunc(scope, b.scopes[nodeID], func(x, y Path) bool { return ComparePaths(x, y) == 0 }) {
			return fmt.Errorf("scope of node %d differs: %v against %v", nodeID, scope, b.scopes[nodeID])
		}
	}
	for key, nodes := range a.takers {
		if !maps.Equal(nodes, b.takers[key]) {
			return fmt.Errorf("takers of %v differ", PathOf(key))
		}
	}
	if len(a.takers) != len(b.takers) {
		return fmt.Errorf("takers held for %d paths against %d", len(a.takers), len(b.takers))
	}
	if ra, rb := a.tree.Root(), b.tree.Root(); ra != rb {
		return fmt.Errorf("the roots differ, %x against %x, with the same leaves", ra[:8], rb[:8])
	}
	return nil
}

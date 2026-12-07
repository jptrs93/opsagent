package state

import (
	"cmp"
	"maps"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// The sums over every deployment that the counts of the deployments, the
// instances and their statuses are stated from.
const (
	sumDeployments = iota
	sumDeleted
	sumVersions
	sumVersionsReconciling
	sumVersionsDeleted
	sumInstances
	sumInstancesReconciling
	sumInstancesFinalised
	sumInstancesDeleted
	sumStatuses
	sumStatusesLatest
	sumStatusesFinalised
	sumStatusesDeleted
	sumCount
)

type deploymentSums [sumCount]uint64

func (c *deploymentSums) move(o deploymentSums, back bool) {
	for i, n := range o {
		if back {
			c[i] -= n
		} else {
			c[i] += n
		}
	}
}

// sumsOf puts what a deployment holds in its classes. What is not
// reconciling is deleted with a deleted deployment. A version that is
// neither is history, and a status that is none of them is history: the
// counts leave both to the reader.
func sumsOf(t pq.DeploymentTally) deploymentSums {
	var c deploymentSums
	if t.Versions == 0 {
		return c
	}
	c[sumDeployments], c[sumVersions], c[sumInstances], c[sumStatuses] = 1, t.Versions, t.Instances, t.Statuses
	c[sumVersionsReconciling] = t.CurrentVersions
	c[sumInstancesReconciling] = t.RunningInstances
	c[sumStatusesLatest] = t.RunningReported
	if t.Deleted {
		c[sumDeleted] = 1
		c[sumVersionsDeleted] = t.Versions - t.CurrentVersions
		c[sumInstancesDeleted] = t.Instances - t.RunningInstances
		c[sumStatusesDeleted] = t.Statuses - t.RunningStatuses
	} else {
		c[sumInstancesFinalised] = t.Instances - t.RunningInstances
		c[sumStatusesFinalised] = t.Statuses - t.RunningStatuses
	}
	return c
}

// pin is one version of a secret, a plain value or an asset that a
// deployment version or the cluster settings names.
type pin struct {
	id      uint64
	t       apigen.CoreEntityType
	version uint32
}

func comparePins(a, b pin) int {
	return cmp.Or(cmp.Compare(a.t, b.t), cmp.Compare(a.id, b.id), cmp.Compare(a.version, b.version))
}

func sortedPins(set map[pin]struct{}) []pin {
	if len(set) == 0 {
		return nil
	}
	return slices.SortedFunc(maps.Keys(set), comparePins)
}

func pinsOfDeployment(into map[pin]struct{}, d *apigen.Deployment) {
	record := &apigen.DeploymentRecord{Deployment: *d}
	for _, ref := range runtimeinputs.SecretRefs(record) {
		into[pin{ref.ID, apigen.CoreEntityType_CORE_ENTITY_SECRET, ref.Version}] = struct{}{}
	}
	for _, ref := range runtimeinputs.PlainValueRefs(record) {
		into[pin{ref.ID, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref.Version}] = struct{}{}
	}
	for _, ref := range runtimeinputs.RequiredAssetRefs(record) {
		into[pin{ref.Ref.ID, apigen.CoreEntityType_CORE_ENTITY_ASSET, ref.Ref.Version}] = struct{}{}
	}
}

// reconcilingPins is what the versions of a deployment that the cluster is
// reconciled against pin: the current version of a deployment that is not
// deleted, and each version an instance that is not final runs.
func reconcilingPins(rows []*apigen.EntityRow, deleted bool) []pin {
	versions := map[uint32]struct{}{}
	var newest uint32
	for _, e := range rows {
		switch e.Type {
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			newest = max(newest, e.Metadata.Authorship.Version)
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			if i := e.Entity.Value.Instance; i.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
				versions[i.Deployment.Version] = struct{}{}
			}
		}
	}
	if !deleted {
		versions[newest] = struct{}{}
	}
	set := map[pin]struct{}{}
	for _, e := range rows {
		if e.Type != apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT || e.Deleted {
			continue
		}
		if _, reconciling := versions[e.Metadata.Authorship.Version]; reconciling {
			pinsOfDeployment(set, e.Entity.Value.Deployment)
		}
	}
	return sortedPins(set)
}

func settingsPins(settings *apigen.ClusterSettings) []pin {
	set := map[pin]struct{}{}
	for _, ref := range settings.SecretRefs() {
		if ref.Ref.Present && ref.Ref.Value.Valid() {
			set[pin{ref.Ref.Value.SecretID, apigen.CoreEntityType_CORE_ENTITY_SECRET, ref.Ref.Value.Version}] = struct{}{}
		}
	}
	for _, ref := range settings.PlainValueRefs() {
		if ref.Ref != nil && ref.Ref.Valid() {
			set[pin{ref.Ref.PlainValueID, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref.Ref.Version}] = struct{}{}
		}
	}
	return sortedPins(set)
}

// valueCount is the versions of one secret, plain value or asset: how many
// the tree holds, and how many of them are pinned.
type valueCount struct {
	versions, pinned uint64
}

// counts is what the count leaves of the trees are written from.
type counts struct {
	// held is the entities of each type that are one leaf or one element of
	// the tree: every type but a deployment, an instance and a status.
	held map[apigen.CoreEntityType]uint64
	// pruned is what the prune rules removed, as the table of the reducer
	// states it.
	pruned map[apigen.CoreEntityType]pq.Pruned
	// values is the versions of each secret, plain value and asset. For
	// each type, versions and pinnedVersions are their sums and referenced
	// is the values a version of which is pinned.
	values         map[entityKey]valueCount
	versions       map[apigen.CoreEntityType]uint64
	pinnedVersions map[apigen.CoreEntityType]uint64
	referenced     map[apigen.CoreEntityType]uint64
	// pins is how many holders pin each version of a value, and pinsOf what
	// each holder pins, in order: a deployment, by its versions the cluster
	// is reconciled against, and the system config.
	pins    map[pin]uint32
	pinsOf  map[entityKey][]pin
	evicted map[uint64]struct{}
	// disabledGrants is the grants that are disabled, and templateUse how
	// many grants that are not disabled apply each grant template.
	disabledGrants uint64
	templateUse    map[uint64]uint32
	// nodeStatuses is the version of the latest status of each node, for
	// each of the two types of node status, and nodeStatusSum their sum.
	nodeStatuses  map[entityKey]uint32
	nodeStatusSum map[apigen.CoreEntityType]uint64
	nodeStatusOf  map[apigen.CoreEntityType]uint64
	deployments   map[uint64]pq.DeploymentTally
	sums          deploymentSums
}

func newCounts() counts {
	return counts{
		held:           map[apigen.CoreEntityType]uint64{},
		pruned:         map[apigen.CoreEntityType]pq.Pruned{},
		values:         map[entityKey]valueCount{},
		versions:       map[apigen.CoreEntityType]uint64{},
		pinnedVersions: map[apigen.CoreEntityType]uint64{},
		referenced:     map[apigen.CoreEntityType]uint64{},
		pins:           map[pin]uint32{},
		pinsOf:         map[entityKey][]pin{},
		evicted:        map[uint64]struct{}{},
		templateUse:    map[uint64]uint32{},
		nodeStatuses:   map[entityKey]uint32{},
		nodeStatusSum:  map[apigen.CoreEntityType]uint64{},
		nodeStatusOf:   map[apigen.CoreEntityType]uint64{},
		deployments:    map[uint64]pq.DeploymentTally{},
	}
}

// setTally makes the tally of a deployment the given one. A tally with no
// version removes it.
func (c *counts) setTally(id uint64, tally pq.DeploymentTally) {
	c.sums.move(sumsOf(c.deployments[id]), true)
	c.sums.move(sumsOf(tally), false)
	if tally.Versions == 0 {
		delete(c.deployments, id)
		return
	}
	c.deployments[id] = tally
}

func (c *counts) moveValue(key entityKey, old, next valueCount) {
	c.versions[key.t] += next.versions - old.versions
	c.pinnedVersions[key.t] += next.pinned - old.pinned
	switch {
	case old.pinned == 0 && next.pinned > 0:
		c.referenced[key.t]++
	case old.pinned > 0 && next.pinned == 0:
		c.referenced[key.t]--
	}
	if next.versions == 0 {
		delete(c.values, key)
		return
	}
	c.values[key] = next
}

// setValue counts the versions of a value from its rows. No row removes
// the value.
func (c *counts) setValue(key entityKey, rows []*apigen.EntityRow) {
	var next valueCount
	for _, e := range rows {
		next.versions++
		if c.pins[pin{key.id, key.t, e.ValueVersion}] > 0 {
			next.pinned++
		}
	}
	c.moveValue(key, c.values[key], next)
}

func (c *counts) setNodeStatus(key entityKey, version uint32) {
	old, had := c.nodeStatuses[key]
	c.nodeStatusSum[key.t] += uint64(version) - uint64(old)
	if version == 0 {
		if had {
			c.nodeStatusOf[key.t]--
		}
		delete(c.nodeStatuses, key)
		return
	}
	if !had {
		c.nodeStatusOf[key.t]++
	}
	c.nodeStatuses[key] = version
}

// setGrant counts a grant as it is now, in place of how it was. Either is
// nil for none.
func (c *counts) setGrant(old, next *apigen.AuthzGrant) {
	for _, step := range []struct {
		grant *apigen.AuthzGrant
		back  bool
	}{{old, true}, {next, false}} {
		g := step.grant
		if g == nil {
			continue
		}
		if g.Disabled {
			if step.back {
				c.disabledGrants--
			} else {
				c.disabledGrants++
			}
			continue
		}
		template := g.Grant.Value.Template
		if template == nil {
			continue
		}
		if !step.back {
			c.templateUse[template.TemplateID]++
		} else if c.templateUse[template.TemplateID]--; c.templateUse[template.TemplateID] == 0 {
			delete(c.templateUse, template.TemplateID)
		}
	}
}

// reconcilingWhole is the entity types that are reconciled against whole
// while the tree holds them.
var reconcilingWhole = map[apigen.CoreEntityType]struct{}{
	apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:       {},
	apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:      {},
	apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY: {},
	apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:  {},
	apigen.CoreEntityType_CORE_ENTITY_SPACE:               {},
	apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET:     {},
}

// countsOf is the count leaf of an entity type. A total is what the tree
// holds and what was pruned.
func (t *Trees) countsOf(typ apigen.CoreEntityType) apigen.StateLeafValueOneof {
	c := &t.counts
	pruned, held, sums := c.pruned[typ], c.held[typ], &c.sums
	switch typ {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		return apigen.StateLeafValueOneof{DeploymentCounts: &apigen.DeploymentCounts{
			Total:               sums[sumDeployments] + pruned.Entities,
			Reconciling:         sums[sumDeployments] - sums[sumDeleted],
			Deleted:             sums[sumDeleted],
			Pruned:              pruned.Entities,
			VersionsTotal:       sums[sumVersions] + pruned.Versions,
			VersionsReconciling: sums[sumVersionsReconciling],
			VersionsDeleted:     sums[sumVersionsDeleted],
			VersionsPruned:      pruned.Versions,
		}}
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		return apigen.StateLeafValueOneof{InstanceCounts: &apigen.InstanceCounts{
			Total:       sums[sumInstances] + pruned.Entities,
			Reconciling: sums[sumInstancesReconciling],
			Finalised:   sums[sumInstancesFinalised],
			Deleted:     sums[sumInstancesDeleted],
			Pruned:      pruned.Entities,
		}}
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
		return apigen.StateLeafValueOneof{InstanceStatusCounts: &apigen.InstanceStatusCounts{
			Total:     sums[sumStatuses] + pruned.Versions,
			Latest:    sums[sumStatusesLatest],
			Finalised: sums[sumStatusesFinalised],
			Deleted:   sums[sumStatusesDeleted],
			Pruned:    pruned.Versions,
		}}
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		evicted := uint64(len(c.evicted))
		return apigen.StateLeafValueOneof{NodeCounts: &apigen.NodeCounts{
			Total: held + pruned.Entities, Reconciling: held - evicted, Evicted: evicted, Pruned: pruned.Entities,
		}}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
		return apigen.StateLeafValueOneof{NodeStatusCounts: &apigen.NodeStatusCounts{
			Total: c.nodeStatusSum[typ] + pruned.Versions, Latest: c.nodeStatusOf[typ], Pruned: pruned.Versions,
		}}
	case apigen.CoreEntityType_CORE_ENTITY_SECRET, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, apigen.CoreEntityType_CORE_ENTITY_ASSET:
		return apigen.StateLeafValueOneof{ValueCounts: &apigen.ValueCounts{
			Total:               held + pruned.Entities,
			Reconciling:         c.referenced[typ],
			Pruned:              pruned.Entities,
			VersionsTotal:       c.versions[typ] + pruned.Versions,
			VersionsReconciling: c.pinnedVersions[typ],
			VersionsPruned:      pruned.Versions,
		}}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		return reconcilingCounts(held, held-c.disabledGrants, pruned)
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		var used uint64
		for template := range c.templateUse {
			if _, ok := t.Templates[template]; ok {
				used++
			}
		}
		return reconcilingCounts(held, used, pruned)
	}
	if _, whole := reconcilingWhole[typ]; whole {
		return reconcilingCounts(held, held, pruned)
	}
	return apigen.StateLeafValueOneof{Counts: &apigen.EntityCounts{Total: held + pruned.Entities, Pruned: pruned.Entities}}
}

func reconcilingCounts(held, reconciling uint64, pruned pq.Pruned) apigen.StateLeafValueOneof {
	return apigen.StateLeafValueOneof{ReconcilingCounts: &apigen.ReconcilingEntityCounts{
		Total: held + pruned.Entities, Reconciling: reconciling, Pruned: pruned.Entities,
	}}
}

func treeOf(typ apigen.CoreEntityType) apigen.StateTree {
	if pq.StreamOf(typ) == pq.StreamReported {
		return statetree.Reported
	}
	return statetree.Core
}

// putCounts writes the count leaf of every entity type. A leaf that states
// what it stated is no change of the tree.
func (t *Trees) putCounts() {
	for _, typ := range pq.ReducedTypes() {
		t.Forest.Put(statetree.Counts(treeOf(typ), typ), statetree.Encode(t.countsOf(typ)))
	}
}

// countStatus counts one more status of an instance of the view state.
func (t *Trees) countStatus(instance uint64, version uint32) {
	deployment := t.instances[instance]
	tally := t.counts.deployments[deployment]
	tally.Statuses++
	if _, running := t.running[instance]; running {
		tally.RunningStatuses++
		if version == 1 {
			tally.RunningReported++
		}
	}
	t.counts.setTally(deployment, tally)
}

// setPins makes next what a holder pins, and moves the class of each version
// that gains its first pin or loses its last.
func (t *Trees) setPins(holder entityKey, next []pin) {
	old := t.counts.pinsOf[holder]
	for _, p := range old {
		if _, kept := slices.BinarySearchFunc(next, p, comparePins); !kept {
			t.movePin(p, false)
		}
	}
	for _, p := range next {
		if _, had := slices.BinarySearchFunc(old, p, comparePins); !had {
			t.movePin(p, true)
		}
	}
	if len(next) == 0 {
		delete(t.counts.pinsOf, holder)
		return
	}
	t.counts.pinsOf[holder] = next
}

// movePin adds or removes one pin of a version. A version the tree holds
// is pinned while it has a pin. A pin of a version the tree does not hold
// counts nothing.
func (t *Trees) movePin(p pin, add bool) {
	n := t.counts.pins[p]
	if add {
		n++
	} else {
		n--
	}
	if n == 0 {
		delete(t.counts.pins, p)
	} else {
		t.counts.pins[p] = n
	}
	if first := add && n == 1; !first && n != 0 {
		return
	}
	key := entityKey{p.t, p.id}
	element, held := t.at[key]
	if !held || !t.Forest.Has(statetree.VersionOfValue(element, p.version)) {
		return
	}
	old := t.counts.values[key]
	next := old
	if add {
		next.pinned++
	} else {
		next.pinned--
	}
	t.counts.moveValue(key, old, next)
}

package state

import (
	"bytes"
	"context"
	"fmt"
	"maps"
	"reflect"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type entityKey struct {
	t  apigen.CoreEntityType
	id uint64
}

// DeploymentFacts is what a scope reads of a deployment: its space, whether
// it has a current version, and the hostnames its current version asks an
// ACME certificate for.
type DeploymentFacts struct {
	Space         uint64
	Live          bool
	AcmeHostnames []string
}

// Index is the decoded state a viewer's scope is computed from. AccessGen
// changes with every write to a grant or a grant template.
type Index struct {
	Spaces             map[uint64]struct{}
	Nodes              map[uint64]struct{}
	Templates          map[uint64]*apigen.AuthzGrantTemplate
	Grants             map[uint64]*apigen.AuthzGrant
	AccessGen          uint64
	NodeAccessPolicies map[uint64]*apigen.NodeAccessPolicy
	NetworkPolicies    map[uint64]*apigen.NetworkPolicy
	Deployments        map[uint64]DeploymentFacts
	// LockedUsers is the users that are not active: those who followed an
	// invite or a recovery and wait for an approval, and those who were
	// rejected.
	LockedUsers map[uint64]struct{}
	// Approved is the users a grant applies to: the active ones and those
	// in recovery. AccessGen moves when a user enters it.
	Approved map[uint64]struct{}
}

// approved reports whether a user of the status holds grants: one who is
// active or in recovery.
func approved(s apigen.UserStatus) bool {
	return s == apigen.UserStatus_USER_STATUS_ACTIVE || s == apigen.UserStatus_USER_STATUS_RECOVERING_LOCKED
}

// Trees is the core and reported state trees with the index beside
// them. The mutations of a block edit it as each operation returns, so it is
// read only under the write lock: inside a subscription callback, or inside
// View.
type Trees struct {
	Forest *statetree.Forest
	Index
	// Laws is the indexes the laws of the state are checked against, built
	// from the current version of every entity.
	Laws *laws.Index

	at        map[entityKey]statetree.Ref
	instances map[uint64]uint64
	members   map[uint64][]uint64
	// running is the instances of the view state that are not final.
	running map[uint64]struct{}
	counts  counts
}

func newTrees() *Trees {
	return &Trees{
		Forest: statetree.NewForest(),
		Laws:   laws.NewIndex(),
		Index: Index{
			Spaces: map[uint64]struct{}{}, Nodes: map[uint64]struct{}{},
			Templates: map[uint64]*apigen.AuthzGrantTemplate{}, Grants: map[uint64]*apigen.AuthzGrant{},
			NodeAccessPolicies: map[uint64]*apigen.NodeAccessPolicy{}, NetworkPolicies: map[uint64]*apigen.NetworkPolicy{},
			Deployments: map[uint64]DeploymentFacts{}, LockedUsers: map[uint64]struct{}{}, Approved: map[uint64]struct{}{},
		},
		at:        map[entityKey]statetree.Ref{},
		instances: map[uint64]uint64{},
		members:   map[uint64][]uint64{},
		running:   map[uint64]struct{}{},
		counts:    newCounts(),
	}
}

func valueKind(typ apigen.CoreEntityType) (statetree.ValueKind, bool) {
	switch typ {
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		return statetree.Secrets, true
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		return statetree.PlainValues, true
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		return statetree.Assets, true
	}
	return 0, false
}

func valueSpaceOf(e *apigen.CoreEntity) uint64 {
	switch v := &e.Value; {
	case v.Secret != nil:
		return v.Secret.SpaceID
	case v.PlainValue != nil:
		return v.PlainValue.SpaceID
	case v.Asset != nil:
		return v.Asset.SpaceID
	}
	return 0
}

// singleRef is the leaf of an entity that is one leaf.
func singleRef(e *apigen.EntityRow) (statetree.Ref, bool) {
	id := e.ID
	v := &e.Entity.Value
	switch e.Type {
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		return statetree.Node(id), true
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		return statetree.NetworkPolicy(id), true
	case apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:
		return statetree.SpaceDomainPolicy(id), true
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		return statetree.NodeAccessPolicy(id), true
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		return statetree.GrantTemplate(id), true
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		return statetree.Grant(id), true
	case apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET:
		return statetree.NixStoreReset(id), true
	case apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT:
		return statetree.Keyslot(id), true
	case apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY:
		return statetree.RootKey(id), true
	case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
		return statetree.SystemConfig(), true
	case apigen.CoreEntityType_CORE_ENTITY_SPACE:
		return statetree.Space(id), true
	case apigen.CoreEntityType_CORE_ENTITY_USER:
		return statetree.User(id), true
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		if v.VaultDirectory != nil {
			return statetree.VaultDirectory(v.VaultDirectory.SpaceID, id), true
		}
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		if v.AssetDirectory != nil {
			return statetree.AssetDirectory(v.AssetDirectory.SpaceID, id), true
		}
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:
		if v.AcmeIssuanceAttempt != nil {
			return statetree.AcmeAttempt(v.AcmeIssuanceAttempt.Hostname, id), true
		}
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:
		if v.AgentSession != nil {
			return statetree.AgentSession(v.AgentSession.UserID, id), true
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
		if v.UserSession != nil {
			return statetree.UserSession(v.UserSession.UserID, id), true
		}
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:
		if v.AgentSessionInvite != nil {
			return statetree.AgentSessionInvite(v.AgentSessionInvite.UserID, id), true
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:
		return statetree.UserInvite(id), true
	case apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY:
		return statetree.UserRecovery(id), true
	case apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE:
		return statetree.NodeInvite(id), true
	case apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:
		return statetree.NodeProfile(id), true
	case apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT:
		return statetree.ServiceAccount(id), true
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION:
		return statetree.InstanceSession(id), true
	case apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK:
		return statetree.LogChunk(id), true
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK:
		return statetree.DeploymentMetricsChunk(id), true
	case apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK:
		return statetree.NodeMetricsChunk(id), true
	}
	return statetree.Ref{}, false
}

// keyed writes the leaf that states the key of an element while the element
// holds anything else, and removes it with the last of it.
func (t *Trees) keyed(leaf statetree.Ref, value []byte, lists ...statetree.Ref) {
	for _, list := range lists {
		if t.Forest.Has(list) {
			t.Forest.Put(leaf, value)
			return
		}
	}
	t.Forest.Delete(leaf)
}

func (t *Trees) reindexSingle(typ apigen.CoreEntityType, id uint64, e *apigen.CoreEntity) {
	switch typ {
	case apigen.CoreEntityType_CORE_ENTITY_SPACE:
		if e == nil {
			delete(t.Spaces, id)
		} else {
			t.Spaces[id] = struct{}{}
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		delete(t.counts.evicted, id)
		if e == nil {
			delete(t.Nodes, id)
		} else {
			t.Nodes[id] = struct{}{}
			if e.Value.Node.Status == apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED {
				t.counts.evicted[id] = struct{}{}
			}
		}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		t.AccessGen++
		if e == nil {
			delete(t.Templates, id)
		} else {
			value := *e.Value.AuthzGrantTemplate
			t.Templates[id] = &value
		}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		t.AccessGen++
		old := t.Grants[id]
		if e == nil {
			delete(t.Grants, id)
			t.counts.setGrant(old, nil)
		} else {
			value := *e.Value.AuthzGrant
			t.Grants[id] = &value
			t.counts.setGrant(old, &value)
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		if e == nil {
			delete(t.NodeAccessPolicies, id)
		} else {
			value := *e.Value.NodeAccessPolicy
			t.NodeAccessPolicies[id] = &value
		}
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		if e == nil {
			delete(t.NetworkPolicies, id)
		} else {
			value := *e.Value.NetworkPolicy
			t.NetworkPolicies[id] = &value
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER:
		delete(t.LockedUsers, id)
		if e != nil && e.Value.User.Status != apigen.UserStatus_USER_STATUS_ACTIVE {
			t.LockedUsers[id] = struct{}{}
		}
		_, was := t.Approved[id]
		if now := e != nil && approved(e.Value.User.Status); now != was {
			t.AccessGen++
			if delete(t.Approved, id); now {
				t.Approved[id] = struct{}{}
			}
		}
	}
}

func (t *Trees) keyLeaves(typ apigen.CoreEntityType, e *apigen.CoreEntity) {
	if e == nil {
		return
	}
	switch v := &e.Value; typ {
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:
		hostname := v.AcmeIssuanceAttempt.Hostname
		t.keyed(statetree.AcmeHostname(hostname), statetree.HostnameLeaf(hostname), statetree.AcmeAttempts(hostname))
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:
		t.sessionUser(v.AgentSession.UserID)
	case apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
		t.sessionUser(v.UserSession.UserID)
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:
		t.sessionUser(v.AgentSessionInvite.UserID)
	}
}

func (t *Trees) sessionUser(user uint64) {
	t.keyed(statetree.SessionUserID(user), statetree.IDLeaf(user), statetree.AgentSessions(user), statetree.UserSessions(user), statetree.AgentSessionInvites(user))
}

func (t *Trees) putSingle(e *apigen.EntityRow) error {
	ref, ok := singleRef(e)
	if !ok {
		return fmt.Errorf("state trees: %v %d has no place", e.Type, e.ID)
	}
	leaf, ok := statetree.LeafOf(e)
	if !ok {
		return fmt.Errorf("state trees: %v %d has no payload", e.Type, e.ID)
	}
	key := entityKey{e.Type, e.ID}
	if old, had := t.at[key]; had && !slices.Equal(old.Path, ref.Path) {
		if err := t.dropSingle(e.Type, e.ID); err != nil {
			return err
		}
	}
	if _, had := t.at[key]; !had {
		t.counts.held[e.Type]++
	}
	t.at[key] = ref
	t.Forest.Put(ref, statetree.Encode(leaf))
	t.reindexSingle(e.Type, e.ID, &e.Entity)
	if e.Type == apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG {
		t.setPins(key, settingsPins(&e.Entity.Value.SystemConfig.Settings))
	}
	t.keyLeaves(e.Type, &e.Entity)
	return nil
}

func (t *Trees) dropSingle(typ apigen.CoreEntityType, id uint64) error {
	key := entityKey{typ, id}
	ref, had := t.at[key]
	if !had {
		return nil
	}
	var held *apigen.CoreEntity
	switch typ {
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION,
		apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:
		raw, _ := t.Forest.Leaf(ref)
		leaf, err := apigen.DecodeStateLeaf(raw)
		if err != nil {
			return err
		}
		switch v := leaf.Value; {
		case v.AcmeAttempt != nil:
			held = &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AcmeIssuanceAttempt: &v.AcmeAttempt.Attempt}}
		case v.AgentSession != nil:
			held = &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSession: &v.AgentSession.Session}}
		case v.UserSession != nil:
			held = &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{UserSession: &v.UserSession.Session}}
		case v.AgentSessionInvite != nil:
			held = &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSessionInvite: &v.AgentSessionInvite.Invite}}
		}
	}
	delete(t.at, key)
	t.counts.held[typ]--
	t.Forest.Delete(ref)
	t.reindexSingle(typ, id, nil)
	if typ == apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG {
		t.setPins(key, nil)
	}
	t.keyLeaves(typ, held)
	return nil
}

// statusLeaves adds the element of the statuses of an instance or a node:
// its id, the latest status as the version it is, and the descriptor of the
// versions, which number from 1 with no gap.
func statusLeaves(into statetree.Leaves, element statetree.Ref, id uint64, version uint32, status apigen.StateLeafValueOneof) {
	into.Set(statetree.StatusID(element), statetree.IDLeaf(id))
	into.Set(statetree.StatusVersionsDescriptor(element), statetree.ListLeaf(uint64(version)))
	into.Set(statetree.StatusVersion(element, version), statetree.Encode(status))
}

// setDeployment makes the element of a deployment what its rows are: the
// versions and the instances of the view state with the latest status of
// each instance, and a descriptor of each list they are part of. The tally
// is what the deployment holds in the tables.
func (t *Trees) setDeployment(id uint64, rows []*apigen.EntityRow, tally pq.DeploymentTally) error {
	t.counts.setTally(id, tally)
	t.setPins(entityKey{apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, id}, reconcilingPins(rows, tally.Deleted))
	old, had := t.Deployments[id]
	for _, instance := range t.members[id] {
		delete(t.instances, instance)
		delete(t.running, instance)
	}
	delete(t.members, id)
	space, found := old.Space, had
	var last *apigen.EntityRow
	for _, e := range rows {
		if e.Type != apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT {
			continue
		}
		last = e
		if !e.Deleted {
			space, found = e.Entity.Value.Deployment.SpaceID, true
		}
	}
	if !found {
		if len(rows) > 0 {
			return fmt.Errorf("state trees: deployment %d has rows and no version with a document", id)
		}
		return nil
	}
	core, reported := statetree.Leaves{}, statetree.Leaves{}
	for _, e := range rows {
		leaf, ok := statetree.LeafOf(e)
		if !ok {
			return fmt.Errorf("state trees: %v %d has no payload", e.Type, e.ID)
		}
		switch e.Type {
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			core.Set(statetree.DeploymentVersion(space, id, e.Metadata.Authorship.Version), statetree.Encode(leaf))
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			core.Set(statetree.Instance(space, id, e.ID), statetree.Encode(leaf))
			t.instances[e.ID] = id
			t.members[id] = append(t.members[id], e.ID)
			if e.Entity.Value.Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
				t.running[e.ID] = struct{}{}
			}
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			if t.instances[e.ID] == id {
				statusLeaves(reported, statetree.InstanceStatus(space, id, e.ID), e.ID, e.Metadata.Authorship.Version, leaf)
			}
		}
	}
	if last != nil {
		core.Set(statetree.DeploymentID(space, id), statetree.IDLeaf(id))
		core.Set(statetree.DeploymentVersionsDescriptor(space, id), statetree.ListLeaf(tally.Versions))
		core.Set(statetree.DeploymentInstancesDescriptor(space, id), statetree.ListLeaf(tally.Instances))
	}
	if len(reported) > 0 {
		reported.Set(statetree.ReportedDeploymentID(space, id), statetree.IDLeaf(id))
	}
	t.Forest.Sync(statetree.Deployment(space, id), core)
	t.Forest.Sync(statetree.ReportedDeployment(space, id), reported)
	t.keyed(statetree.ReportedSpaceID(space), statetree.IDLeaf(space), statetree.ReportedDeployments(space))
	if last == nil {
		delete(t.Deployments, id)
		return nil
	}
	facts := DeploymentFacts{Space: space, Live: !last.Deleted}
	if facts.Live {
		for hostname := range ingressplan.AcmeRoutes(&last.Entity.Value.Deployment.Spec) {
			facts.AcmeHostnames = append(facts.AcmeHostnames, hostname)
		}
	}
	t.Deployments[id] = facts
	return nil
}

// setInstanceStatus makes the statuses of an instance the tree holds the
// given one, which is the version it states. A nil status removes them.
func (t *Trees) setInstanceStatus(instance uint64, st *apigen.InstanceStatus, version uint32) {
	deployment, ok := t.instances[instance]
	if !ok {
		return
	}
	space := t.Deployments[deployment].Space
	element, leaves := statetree.InstanceStatus(space, deployment, instance), statetree.Leaves{}
	if st != nil {
		statusLeaves(leaves, element, instance, version, apigen.StateLeafValueOneof{InstanceStatus: st})
	}
	t.Forest.Sync(element, leaves)
	t.keyed(statetree.ReportedDeploymentID(space, deployment), statetree.IDLeaf(deployment), statetree.InstanceStatuses(space, deployment))
	t.keyed(statetree.ReportedSpaceID(space), statetree.IDLeaf(space), statetree.ReportedDeployments(space))
}

// setNodeStatus makes the statuses of one type of a node the given one,
// which is the version it states. A status of version 0 removes them.
func (t *Trees) setNodeStatus(typ apigen.CoreEntityType, node uint64, st *apigen.CoreEntityValueOneof, version uint32) {
	element, leaves := statetree.NodeObservedStatus(node), statetree.Leaves{}
	if typ == apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS {
		element = statetree.NodeReportedStatus(node)
	}
	if version != 0 {
		statusLeaves(leaves, element, node, version, apigen.StateLeafValueOneof{NodeObservedStatus: st.NodeObservedStatus, NodeReportedStatus: st.NodeReportedStatus})
	}
	t.Forest.Sync(element, leaves)
	t.counts.setNodeStatus(entityKey{typ, node}, version)
}

// setValue makes the element of a secret, a plain value or an asset what its
// rows are: a leaf for each version.
func (t *Trees) setValue(typ apigen.CoreEntityType, id uint64, rows []*apigen.EntityRow) error {
	kind, ok := valueKind(typ)
	if !ok {
		return fmt.Errorf("state trees: %v is not a value", typ)
	}
	key := entityKey{typ, id}
	old, had := t.at[key]
	t.counts.setValue(key, rows)
	if len(rows) == 0 {
		if had {
			t.Forest.Sync(old, statetree.Leaves{})
			delete(t.at, key)
			t.counts.held[typ]--
		}
		return nil
	}
	if !had {
		t.counts.held[typ]++
	}
	space := valueSpaceOf(&rows[0].Entity)
	element := statetree.Value(kind, space, id)
	if had && !slices.Equal(old.Path, element.Path) {
		t.Forest.Sync(old, statetree.Leaves{})
	}
	leaves := statetree.Leaves{}
	leaves.Set(statetree.ValueID(kind, space, id), statetree.IDLeaf(id))
	for _, e := range rows {
		leaf, ok := statetree.LeafOf(e)
		if !ok {
			return fmt.Errorf("state trees: %v %d has no payload", typ, id)
		}
		leaves.Set(statetree.ValueVersion(kind, space, id, e.ValueVersion), statetree.Encode(leaf))
	}
	t.Forest.Sync(element, leaves)
	t.at[key] = element
	return nil
}

func (t *Trees) seed(ctx context.Context, q *pq.Queries) error {
	fresh := newTrees()
	fresh.AccessGen = t.AccessGen + 1
	entries, err := q.ViewSnapshot(ctx)
	if err != nil {
		return err
	}
	deployments := map[uint64][]*apigen.EntityRow{}
	instances := map[uint64]uint64{}
	values := map[entityKey][]*apigen.EntityRow{}
	var order []entityKey
	current := map[laws.Holder]*apigen.EntityRow{}
	for _, e := range entries {
		holder := laws.Holder{Type: e.Type, ID: e.ID}
		if held := current[holder]; held == nil || e.Metadata.Authorship.Version >= held.Metadata.Authorship.Version {
			current[holder] = e
		}
		switch e.Type {
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			deployments[e.ID] = append(deployments[e.ID], e)
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			deployment := e.Entity.Value.Instance.Deployment.DeploymentID
			instances[e.ID] = deployment
			deployments[deployment] = append(deployments[deployment], e)
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			deployment := instances[e.ID]
			deployments[deployment] = append(deployments[deployment], e)
		case apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
			fresh.setNodeStatus(e.Type, e.ID, &e.Entity.Value, e.Metadata.Authorship.Version)
		case apigen.CoreEntityType_CORE_ENTITY_SECRET, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, apigen.CoreEntityType_CORE_ENTITY_ASSET:
			key := entityKey{e.Type, e.ID}
			if _, seen := values[key]; !seen {
				order = append(order, key)
			}
			values[key] = append(values[key], e)
		default:
			if err := fresh.putSingle(e); err != nil {
				return err
			}
		}
	}
	tallies, err := q.DeploymentTallies(ctx, 0)
	if err != nil {
		return err
	}
	for _, id := range slices.Sorted(maps.Keys(tallies)) {
		if err := fresh.setDeployment(id, deployments[id], tallies[id]); err != nil {
			return err
		}
	}
	for _, key := range order {
		if err := fresh.setValue(key.t, key.id, values[key]); err != nil {
			return err
		}
	}
	for holder, e := range current {
		if !e.Deleted {
			fresh.Laws.Set(holder, laws.Entries(e.Type, &e.Entity))
		}
	}
	if fresh.counts.pruned, err = q.PrunedCounts(ctx); err != nil {
		return err
	}
	fresh.putCounts()
	fresh.Forest.Discard()
	*t = *fresh
	return nil
}

func (t *Trees) refreshDeployment(ctx context.Context, q *pq.Queries, id uint64) error {
	rows, err := q.ViewDeploymentRows(ctx, id)
	if err != nil {
		return err
	}
	tallies, err := q.DeploymentTallies(ctx, id)
	if err != nil {
		return err
	}
	return t.setDeployment(id, rows, tallies[id])
}

// instanceDeployment is the deployment of an instance: the tree holds it
// for an instance of the view state, and a table for any other.
func (t *Trees) instanceDeployment(ctx context.Context, q *pq.Queries, instance uint64) (uint64, error) {
	if deployment, ok := t.instances[instance]; ok {
		return deployment, nil
	}
	row, err := q.GetInstance(ctx, instance)
	if err != nil {
		return 0, err
	}
	return row.Value.Deployment.DeploymentID, nil
}

// statusOf is the status a mutation states and its version, and no status
// for a delete.
func statusOf(a *apigen.Applied) (*apigen.CoreEntityValueOneof, uint32) {
	if a.Mutation.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
		return &apigen.CoreEntityValueOneof{}, 0
	}
	return &a.Mutation.Entity().Value, a.Metadata.Authorship.Version
}

// apply folds the mutations of the events that just closed. A deployment
// and a value are read back from their rows, since the view state changes
// rows no mutation describes. A status is the one its mutation states. The
// counts follow: a deployment is counted again with its rows, a status of an
// instance of the view state adds one to its class, and a status of any
// other instance, or the delete of one, counts its deployment again.
func (t *Trees) apply(ctx context.Context, q *pq.Queries, applied []apigen.Applied) error {
	if len(applied) == 0 {
		return nil
	}
	deployments := map[uint64]struct{}{}
	values := map[entityKey]struct{}{}
	var statuses []int
	// A delete prunes, and so does a status of an instance or a node the
	// tree does not hold.
	prunes := false
	for i := range applied {
		m := &applied[i].Mutation
		typ, id := m.Type(), m.EntityID()
		if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
			prunes = true
		}
		if pq.StreamOf(typ) == pq.StreamCore {
			t.Laws.Set(laws.Holder{Type: typ, ID: id}, laws.Entries(typ, m.Entity()))
		}
		switch typ {
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			deployments[id] = struct{}{}
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			if e := m.Entity(); e != nil && e.Value.Instance != nil {
				deployments[e.Value.Instance.Deployment.DeploymentID] = struct{}{}
			}
			if deployment, ok := t.instances[id]; ok {
				deployments[deployment] = struct{}{}
			}
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			statuses = append(statuses, i)
			if _, held := t.instances[id]; !held || m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
				prunes = true
				deployment, err := t.instanceDeployment(ctx, q, id)
				if err != nil {
					return err
				}
				deployments[deployment] = struct{}{}
			}
		case apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
			if _, held := t.Nodes[id]; !held {
				prunes = true
			}
			status, version := statusOf(&applied[i])
			t.setNodeStatus(typ, id, status, version)
		case apigen.CoreEntityType_CORE_ENTITY_SECRET, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, apigen.CoreEntityType_CORE_ENTITY_ASSET:
			values[entityKey{typ, id}] = struct{}{}
		case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
			rows, err := q.SnapshotOf(ctx, typ)
			if err != nil {
				return err
			}
			if len(rows) == 0 {
				if err := t.dropSingle(typ, id); err != nil {
					return err
				}
				continue
			}
			if err := t.putSingle(rows[0]); err != nil {
				return err
			}
		default:
			if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
				if err := t.dropSingle(typ, id); err != nil {
					return err
				}
				continue
			}
			e := m.Entity()
			if e == nil {
				return fmt.Errorf("state trees: %v %d was applied with no payload", typ, id)
			}
			if err := t.putSingle(&apigen.EntityRow{Type: typ, ID: id, Entity: *e, Metadata: applied[i].Metadata}); err != nil {
				return err
			}
		}
	}
	for id := range deployments {
		if err := t.refreshDeployment(ctx, q, id); err != nil {
			return err
		}
	}
	for _, i := range statuses {
		id := applied[i].Mutation.EntityID()
		if _, refreshed := deployments[t.instances[id]]; refreshed {
			continue
		}
		status, version := statusOf(&applied[i])
		t.setInstanceStatus(id, status.InstanceStatus, version)
		t.countStatus(id, version)
	}
	for key := range values {
		rows, err := q.ValueRows(ctx, key.t, key.id)
		if err != nil {
			return err
		}
		if err := t.setValue(key.t, key.id, rows); err != nil {
			return err
		}
	}
	if prunes {
		pruned, err := q.PrunedCounts(ctx)
		if err != nil {
			return err
		}
		t.counts.pruned = pruned
	}
	t.putCounts()
	return nil
}

// Versioned reports whether an entity has a leaf for each version, so its
// element is more than one leaf.
func Versioned(typ apigen.CoreEntityType) bool {
	_, value := valueKind(typ)
	return value || typ == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
}

// Element is where the leaves of an entity are: one leaf, or the element of
// a deployment or a value with a leaf for each version.
func (t *Trees) Element(typ apigen.CoreEntityType, id uint64) (statetree.Ref, bool) {
	if typ == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT {
		facts, ok := t.Deployments[id]
		return statetree.Deployment(facts.Space, id), ok
	}
	ref, ok := t.at[entityKey{typ, id}]
	return ref, ok
}

// Trees is the state trees. See the type for when it may be read.
func (s *Engine) Trees() *Trees { return s.trees }

func (s *Engine) treesApplied(ctx context.Context, q *pq.Queries, applied []apigen.Applied) {
	defer func() { s.accessGen.Store(s.trees.AccessGen) }()
	if err := s.trees.apply(ctx, q, applied); err != nil {
		s.fatal(ctx, err)
	}
}

func (s *Engine) checkStateTrees(ctx context.Context) error {
	fresh := newTrees()
	if err := fresh.seed(ctx, s.q); err != nil {
		return err
	}
	held, want := s.trees.Forest.Dump(), fresh.Forest.Dump()
	for key, leaf := range want {
		got, ok := held[key]
		if !ok {
			return fmt.Errorf("state trees: %s is in the tables and not in the tree", statetree.Describe(key))
		}
		if !bytes.Equal(got, leaf) {
			return fmt.Errorf("state trees: %s differs from the tables:\n tree:   %s\n tables: %s", statetree.Describe(key), statetree.DescribeLeaf(got), statetree.DescribeLeaf(leaf))
		}
	}
	for key := range held {
		if _, ok := want[key]; !ok {
			return fmt.Errorf("state trees: %s is in the tree and not in the tables", statetree.Describe(key))
		}
	}
	if err := s.trees.Laws.Diff(fresh.Laws); err != nil {
		return err
	}
	return indexDiff(&s.trees.Index, &fresh.Index)
}

func indexDiff(got, want *Index) error {
	for name, pair := range map[string][2]any{
		"spaces":               {got.Spaces, want.Spaces},
		"nodes":                {got.Nodes, want.Nodes},
		"grant templates":      {got.Templates, want.Templates},
		"grants":               {got.Grants, want.Grants},
		"node access policies": {got.NodeAccessPolicies, want.NodeAccessPolicies},
		"network policies":     {got.NetworkPolicies, want.NetworkPolicies},
		"deployments":          {got.Deployments, want.Deployments},
		"locked users":         {got.LockedUsers, want.LockedUsers},
		"approved users":       {got.Approved, want.Approved},
	} {
		if !reflect.DeepEqual(pair[0], pair[1]) {
			return fmt.Errorf("state trees: the index of %s differs from the tables:\n held:   %+v\n tables: %+v", name, pair[0], pair[1])
		}
	}
	return nil
}

package state

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"reflect"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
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
	// LockedUsers is the users no admin has approved: those who followed an
	// invite or a recovery.
	LockedUsers map[uint64]struct{}
}

// Trees is the core and reported state trees with the index beside
// them. The mutations of a block edit it as each operation returns, so it is
// read only under the write lock: inside a subscription callback, or inside
// View.
type Trees struct {
	Forest *statetree.Forest
	Index

	seq       int64
	rebuilt   bool
	at        map[entityKey]statetree.Ref
	instances map[uint64]uint64
	members   map[uint64][]uint64
}

func newTrees() *Trees {
	return &Trees{
		Forest: statetree.NewForest(),
		Index: Index{
			Spaces: map[uint64]struct{}{}, Nodes: map[uint64]struct{}{},
			Templates: map[uint64]*apigen.AuthzGrantTemplate{}, Grants: map[uint64]*apigen.AuthzGrant{},
			NodeAccessPolicies: map[uint64]*apigen.NodeAccessPolicy{}, NetworkPolicies: map[uint64]*apigen.NetworkPolicy{},
			Deployments: map[uint64]DeploymentFacts{}, LockedUsers: map[uint64]struct{}{},
		},
		at:        map[entityKey]statetree.Ref{},
		instances: map[uint64]uint64{},
		members:   map[uint64][]uint64{},
	}
}

// BlockSeq is the number of the last block the trees hold.
func (t *Trees) BlockSeq() int64 { return t.seq }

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
	case apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:
		return statetree.UserInvite(id), true
	case apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY:
		return statetree.UserRecovery(id), true
	case apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS:
		return statetree.NodeStatus(id), true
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
		if e == nil {
			delete(t.Nodes, id)
		} else {
			t.Nodes[id] = struct{}{}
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
		if e == nil {
			delete(t.Grants, id)
		} else {
			value := *e.Value.AuthzGrant
			t.Grants[id] = &value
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
	}
}

func (t *Trees) sessionUser(user uint64) {
	t.keyed(statetree.SessionUserID(user), statetree.IDLeaf(user), statetree.AgentSessions(user), statetree.UserSessions(user))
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
	t.at[key] = ref
	t.Forest.Put(ref, statetree.Encode(leaf))
	t.reindexSingle(e.Type, e.ID, &e.Entity)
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
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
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
		}
	}
	delete(t.at, key)
	t.Forest.Delete(ref)
	t.reindexSingle(typ, id, nil)
	t.keyLeaves(typ, held)
	return nil
}

// setDeployment makes the element of a deployment what its rows are: the
// retained versions, the retained instances and their statuses.
func (t *Trees) setDeployment(id uint64, rows []*apigen.EntityRow, statuses []*apigen.InstanceStatus) error {
	old, had := t.Deployments[id]
	for _, instance := range t.members[id] {
		delete(t.instances, instance)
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
	var versions []uint32
	for _, e := range rows {
		leaf, ok := statetree.LeafOf(e)
		if !ok {
			return fmt.Errorf("state trees: %v %d has no payload", e.Type, e.ID)
		}
		switch e.Type {
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			versions = append(versions, e.Metadata.Authorship.Version)
			core.Set(statetree.DeploymentVersion(space, id, e.Metadata.Authorship.Version), statetree.Encode(leaf))
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			core.Set(statetree.Instance(space, id, e.ID), statetree.Encode(leaf))
			t.instances[e.ID] = id
			t.members[id] = append(t.members[id], e.ID)
		}
	}
	if len(versions) > 0 {
		core.Set(statetree.DeploymentID(space, id), statetree.IDLeaf(id))
		core.Set(statetree.DeploymentLiveVersions(space, id), statetree.LiveVersionsLeaf(versions))
	}
	for _, st := range statuses {
		if t.instances[st.InstanceID] != id {
			continue
		}
		reported.Set(statetree.InstanceStatus(space, id, st.InstanceID), statetree.Encode(apigen.StateLeafValueOneof{InstanceStatus: st}))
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

func (t *Trees) setInstanceStatus(instance uint64, st *apigen.InstanceStatus) {
	deployment, ok := t.instances[instance]
	if !ok {
		return
	}
	space := t.Deployments[deployment].Space
	ref := statetree.InstanceStatus(space, deployment, instance)
	if st == nil {
		t.Forest.Delete(ref)
	} else {
		t.Forest.Put(ref, statetree.Encode(apigen.StateLeafValueOneof{InstanceStatus: st}))
	}
	t.keyed(statetree.ReportedDeploymentID(space, deployment), statetree.IDLeaf(deployment), statetree.InstanceStatuses(space, deployment))
	t.keyed(statetree.ReportedSpaceID(space), statetree.IDLeaf(space), statetree.ReportedDeployments(space))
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
	if len(rows) == 0 {
		if had {
			t.Forest.Sync(old, statetree.Leaves{})
			delete(t.at, key)
		}
		return nil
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

func (t *Trees) seed(ctx context.Context, q *pq.Queries, seq int64) error {
	fresh := newTrees()
	fresh.AccessGen = t.AccessGen + 1
	entries, err := q.SnapshotAll(ctx)
	if err != nil {
		return err
	}
	deployments := map[uint64][]*apigen.EntityRow{}
	statuses := map[uint64][]*apigen.InstanceStatus{}
	instances := map[uint64]uint64{}
	values := map[entityKey][]*apigen.EntityRow{}
	var order []entityKey
	for _, e := range entries {
		switch e.Type {
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			deployments[e.ID] = append(deployments[e.ID], e)
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			deployment := e.Entity.Value.Instance.Deployment.DeploymentID
			instances[e.ID] = deployment
			deployments[deployment] = append(deployments[deployment], e)
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			deployment := instances[e.ID]
			statuses[deployment] = append(statuses[deployment], e.Entity.Value.InstanceStatus)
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
	for _, id := range slices.Sorted(maps.Keys(deployments)) {
		if err := fresh.setDeployment(id, deployments[id], statuses[id]); err != nil {
			return err
		}
	}
	for _, key := range order {
		if err := fresh.setValue(key.t, key.id, values[key]); err != nil {
			return err
		}
	}
	fresh.Forest.Discard()
	fresh.seq, fresh.rebuilt = seq, true
	*t = *fresh
	return nil
}

func (t *Trees) refreshDeployment(ctx context.Context, q *pq.Queries, id uint64) error {
	rows, err := q.DeploymentRows(ctx, id)
	if err != nil {
		return err
	}
	statuses, err := q.ListInstanceStatusesOfDeployment(ctx, id)
	if err != nil {
		return err
	}
	return t.setDeployment(id, rows, statuses)
}

// apply folds the mutations of the events that just closed. A deployment, a
// value and a status are read back from their rows, since retention and a
// stale report change rows no mutation describes.
func (t *Trees) apply(ctx context.Context, q *pq.Queries, seq int64, applied []apigen.Applied) error {
	if len(applied) == 0 {
		return nil
	}
	t.seq = seq
	deployments := map[uint64]struct{}{}
	values := map[entityKey]struct{}{}
	var statuses, nodeStatuses []uint64
	for i := range applied {
		m := &applied[i].Mutation
		typ, id := m.Type(), m.EntityID()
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
			statuses = append(statuses, id)
		case apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS:
			nodeStatuses = append(nodeStatuses, id)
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
	for _, id := range statuses {
		deployment, ok := t.instances[id]
		if _, refreshed := deployments[deployment]; !ok || refreshed {
			continue
		}
		st, err := q.GetLatestInstanceStatus(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			st, err = nil, nil
		}
		if err != nil {
			return err
		}
		t.setInstanceStatus(id, st)
	}
	for _, id := range nodeStatuses {
		st, err := q.GetLatestNodeStatus(ctx, id)
		typ := apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS
		if errors.Is(err, sql.ErrNoRows) {
			if err := t.dropSingle(typ, id); err != nil {
				return err
			}
			continue
		}
		if err != nil {
			return err
		}
		if err := t.putSingle(&apigen.EntityRow{Type: typ, ID: id, Entity: apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NodeStatus: st}}}); err != nil {
			return err
		}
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
	return nil
}

// take returns the changes of the block that was just cut. After a rebuild
// there is no list of changes: every viewer is sent its scope again.
func (t *Trees) take() (changes []statetree.Change, rebuilt bool) {
	rebuilt, t.rebuilt = t.rebuilt, false
	if rebuilt {
		t.Forest.Discard()
		return nil, true
	}
	return t.Forest.Take(), false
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

func (s *Engine) treesApplied(ctx context.Context, q *pq.Queries, seq int64, applied []apigen.Applied) {
	err := s.trees.apply(ctx, q, seq, applied)
	if err == nil {
		return
	}
	slog.ErrorContext(ctx, "state tree fold failed; rebuilding the trees from the tables", "err", err)
	if err := s.trees.seed(ctx, q, seq); err != nil {
		s.fatal(ctx, err)
	}
}

func (s *Engine) checkStateTrees(ctx context.Context) error {
	fresh := newTrees()
	if err := fresh.seed(ctx, s.q, s.trees.seq); err != nil {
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
	} {
		if !reflect.DeepEqual(pair[0], pair[1]) {
			return fmt.Errorf("state trees: the index of %s differs from the tables:\n held:   %+v\n tables: %+v", name, pair[0], pair[1])
		}
	}
	return nil
}

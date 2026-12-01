package state

import (
	"bytes"
	"cmp"
	"context"
	"database/sql"
	"errors"
	"maps"
	"path/filepath"
	"slices"
	"sort"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type foldState = map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity

// canonicalUpdate encodes an update with its mutations in a stable order and
// without meta, the shape the write log holds.
func canonicalUpdate(update WriteUpdate) []byte {
	cp := update
	cp.Mutations = make([]apigen.CoreMutation, 0, len(update.Mutations))
	for _, m := range update.Mutations {
		cp.Mutations = append(cp.Mutations, withoutMeta(m))
	}
	sort.Slice(cp.Mutations, func(i, j int) bool { return bytes.Compare(cp.Mutations[i].Encode(), cp.Mutations[j].Encode()) < 0 })
	return cp.Encode()
}

func withoutMeta(m apigen.CoreMutation) apigen.CoreMutation {
	switch {
	case m.Value.Create != nil:
		c := *m.Value.Create
		c.Meta = apigen.Maybe[apigen.EntityMeta]{}
		return apigen.CoreMutation{Value: apigen.CoreMutationValueOneof{Create: &c}}
	case m.Value.Clone != nil:
		c := *m.Value.Clone
		c.Meta = apigen.Maybe[apigen.EntityMeta]{}
		return apigen.CoreMutation{Value: apigen.CoreMutationValueOneof{Clone: &c}}
	case m.Value.Update != nil:
		u := *m.Value.Update
		u.Meta = apigen.Maybe[apigen.EntityMeta]{}
		return apigen.CoreMutation{Value: apigen.CoreMutationValueOneof{Update: &u}}
	}
	return m
}

// assertUpdateMeta checks that every create, clone and update a commit
// published carries the meta of its rows: a creation time, the commit's own
// envelope unless a stale status report lost to the row it holds, and the
// counters of its type.
func assertUpdateMeta(t *testing.T, update WriteUpdate) {
	t.Helper()
	for i := range update.Mutations {
		m := &update.Mutations[i]
		if m.Kind() == apigen.AuthzVerb_AUTHZ_VERB_DELETE {
			if m.Meta() != nil {
				t.Fatalf("delete of %v %d carries meta at seq %d", m.Type(), m.EntityID(), update.Seq)
			}
			continue
		}
		meta := m.Meta()
		if meta == nil || meta.CreatedTime == 0 || meta.UpdatedSeq == 0 || meta.UpdatedSeq > update.Seq || meta.Deleted {
			t.Fatalf("%v %d published without row meta at seq %d: %+v", m.Type(), m.EntityID(), update.Seq, meta)
		}
		if meta.UpdatedSeq == update.Seq && (meta.UpdatedTime != update.Time || meta.UpdatedActor != update.Actor) {
			t.Fatalf("%v %d meta envelope %+v differs from the commit %d at %d by %d", m.Type(), m.EntityID(), meta, update.Seq, update.Time, update.Actor)
		}
		assertCountersForType(t, m.Type(), meta)
	}
}

func assertCountersForType(t *testing.T, typ apigen.CoreEntityType, meta *apigen.EntityMeta) {
	t.Helper()
	deployment := typ == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	value := typ == apigen.CoreEntityType_CORE_ENTITY_SECRET || typ == apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE || typ == apigen.CoreEntityType_CORE_ENTITY_ASSET
	if (meta.Version > 0) != deployment || (meta.ValueVersion > 0) != value {
		t.Fatalf("%v meta carries the wrong counters: %+v", typ, meta)
	}
}

func assertUpdateMatchesRows(t *testing.T, s *Service, update WriteUpdate) {
	t.Helper()
	ctx := context.Background()
	seq := erru.Must(s.q.GetGlobalSeq(ctx))
	if update.Seq != seq {
		t.Fatalf("published sequence = %d, database sequence = %d", update.Seq, seq)
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatalf("projection tree differs from the tables at seq %d: %v", seq, err)
	}
	assertUpdateReplays(t, s, update)
}

func assertUpdateReplays(t *testing.T, s *Service, update WriteUpdate) {
	t.Helper()
	events := erru.Must(s.q.WriteEventsInRange(context.Background(), update.Seq-1, update.Seq))
	if len(events) != 1 {
		t.Fatalf("seq %d replays as %d events", update.Seq, len(events))
	}
	if !bytes.Equal(canonicalUpdate(update), canonicalUpdate(*events[0])) {
		t.Fatalf("published update differs from persisted rows at seq %d\ngot: %+v\nwant: %+v", update.Seq, update, *events[0])
	}
	for i := range events[0].Mutations {
		if m := &events[0].Mutations[i]; m.Meta() != nil {
			t.Fatalf("write log replays meta for %v %d at seq %d", m.Type(), m.EntityID(), update.Seq)
		}
	}
	assertUpdateMeta(t, update)
}

func foldInto(state foldState, events ...*apigen.CoreWriteUpdate) {
	for _, e := range events {
		for i := range e.Mutations {
			m := &e.Mutations[i]
			if state[m.Type()] == nil {
				state[m.Type()] = map[uint64]*apigen.CoreEntity{}
			}
			if m.Kind() == apigen.AuthzVerb_AUTHZ_VERB_DELETE {
				delete(state[m.Type()], m.EntityID())
				continue
			}
			state[m.Type()][m.EntityID()] = m.Entity()
		}
	}
}

func fullFold(t *testing.T, q *pq.Queries) foldState {
	t.Helper()
	ctx := context.Background()
	seq := erru.Must(q.GetGlobalSeq(ctx))
	state := foldState{}
	foldInto(state, erru.Must(q.WriteEventsInRange(ctx, -1, seq))...)
	return state
}

// snapshotFold is the state a subscriber holds after the opening snapshot:
// the newest entry of every entity, and nothing for a deleted one.
func snapshotFold(t *testing.T, q *pq.Queries) foldState {
	t.Helper()
	state := foldState{}
	for _, e := range erru.Must(q.SnapshotAll(context.Background())) {
		if e.Meta.Deleted {
			continue
		}
		if state[e.EntityType] == nil {
			state[e.EntityType] = map[uint64]*apigen.CoreEntity{}
		}
		state[e.EntityType][e.EntityID] = &e.Entity
	}
	return state
}

// assertSnapshotMatchesRebuild is the meta oracle: the snapshot of the live
// tables, entry for entry including meta, equals the snapshot of tables
// rebuilt from the write log alone. The rebuild runs in a transaction that is
// rolled back.
func assertSnapshotMatchesRebuild(t *testing.T, q *pq.Queries) {
	t.Helper()
	ctx := context.Background()
	live := erru.Must(q.SnapshotAll(ctx))
	assertSnapshotWellFormed(t, live)
	var rebuilt []*apigen.MaterialisedEntity
	rollback := errors.New("rollback")
	if err := q.Tx(ctx, func(tx *pq.Queries) error {
		if err := tx.RebuildFromLog(ctx); err != nil {
			return err
		}
		var err error
		rebuilt, err = tx.SnapshotAll(ctx)
		if err != nil {
			return err
		}
		return rollback
	}); !errors.Is(err, rollback) {
		t.Fatalf("rebuild: %v", err)
	}
	if len(live) != len(rebuilt) {
		t.Fatalf("snapshot holds %d entries, rebuilt %d", len(live), len(rebuilt))
	}
	for i := range live {
		if !bytes.Equal(live[i].Encode(), rebuilt[i].Encode()) {
			t.Fatalf("snapshot entry %d differs from the rebuild\nlive: %+v %+v\nrebuilt: %+v %+v", i, live[i].Meta, live[i].Entity, rebuilt[i].Meta, rebuilt[i].Entity)
		}
	}
}

// assertSnapshotWellFormed checks the shape of a snapshot: every entry
// carries a payload and meta with a creation time and write envelope, the
// counters of its type, and the versions of one entity in ascending order.
func assertSnapshotWellFormed(t *testing.T, entries []*apigen.MaterialisedEntity) {
	t.Helper()
	type key struct {
		typ apigen.CoreEntityType
		id  uint64
	}
	previous := map[key]*apigen.EntityMeta{}
	closed := map[apigen.CoreEntityType]bool{}
	for i, e := range entries {
		meta := &e.Meta
		if e.Entity.Value.Validate() != nil || meta.CreatedTime == 0 || meta.UpdatedTime == 0 {
			t.Fatalf("snapshot entry %d (%v %d) is malformed: %+v %+v", i, e.EntityType, e.EntityID, meta, e.Entity)
		}
		if i > 0 && entries[i-1].EntityType != e.EntityType {
			closed[entries[i-1].EntityType] = true
		}
		if closed[e.EntityType] {
			t.Fatalf("snapshot entry %d (%v) reopens a type", i, e.EntityType)
		}
		assertCountersForType(t, e.EntityType, meta)
		k := key{e.EntityType, e.EntityID}
		if p := previous[k]; p != nil {
			if meta.Version <= p.Version && meta.ValueVersion <= p.ValueVersion {
				t.Fatalf("snapshot repeats %v %d without a later version: %+v after %+v", k.typ, k.id, meta, p)
			}
			if meta.Deleted != p.Deleted || meta.CreatedTime != p.CreatedTime {
				t.Fatalf("snapshot versions of %v %d disagree on identity meta: %+v after %+v", k.typ, k.id, meta, p)
			}
		} else if meta.ValueVersion > 1 {
			t.Fatalf("snapshot opens %v %d at value version %d, want every version", k.typ, k.id, meta.ValueVersion)
		}
		if meta.Deleted && e.EntityType != apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT {
			t.Fatalf("snapshot carries a deleted %v %d", k.typ, k.id)
		}
		previous[k] = meta
	}
}

// snapshotEntries returns the entries of one entity in snapshot order.
func snapshotEntries(t *testing.T, q *pq.Queries, typ apigen.CoreEntityType, id uint64) []*apigen.MaterialisedEntity {
	t.Helper()
	var out []*apigen.MaterialisedEntity
	for _, e := range erru.Must(q.Snapshot(context.Background())) {
		if e.EntityType == typ && e.EntityID == id {
			out = append(out, e)
		}
	}
	return out
}

func sortedKeys[K cmp.Ordered, V any](m map[K]V) []K {
	keys := make([]K, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	slices.Sort(keys)
	return keys
}

func assertFoldEqual(t *testing.T, label string, got, want foldState) {
	t.Helper()
	types := map[apigen.CoreEntityType]bool{}
	for typ := range got {
		types[typ] = true
	}
	for typ := range want {
		types[typ] = true
	}
	for _, typ := range sortedKeys(types) {
		ids := map[uint64]bool{}
		for id := range got[typ] {
			ids[id] = true
		}
		for id := range want[typ] {
			ids[id] = true
		}
		for _, id := range sortedKeys(ids) {
			g, w := got[typ][id], want[typ][id]
			switch {
			case g == nil:
				t.Fatalf("%s: %v %d missing from the fold, want %+v", label, typ, id, w)
			case w == nil:
				t.Fatalf("%s: %v %d unexpected in the fold: %+v", label, typ, id, g)
			case !bytes.Equal(g.Encode(), w.Encode()):
				t.Fatalf("%s: %v %d differs\ngot: %+v\nwant: %+v", label, typ, id, g, w)
			}
		}
	}
}

// retainForSnapshot applies the snapshot retention rule to a full fold:
// finalized instances stay only as the newest final of an ordinal with no
// live instance under a live deployment, and statuses follow their instance.
func retainForSnapshot(full foldState) foldState {
	out := foldState{}
	for typ, entities := range full {
		out[typ] = maps.Clone(entities)
	}
	instances := full[apigen.CoreEntityType_CORE_ENTITY_INSTANCE]
	type ordinal struct {
		deployment uint64
		ordinal    uint32
	}
	live := map[ordinal]bool{}
	newestFinal := map[ordinal]uint64{}
	for id, e := range instances {
		inst := e.Value.Instance
		k := ordinal{inst.Deployment.DeploymentID, inst.InstanceOrdinal}
		if !inst.State.IsFinal() {
			live[k] = true
		} else if id > newestFinal[k] {
			newestFinal[k] = id
		}
	}
	for id, e := range instances {
		inst := e.Value.Instance
		k := ordinal{inst.Deployment.DeploymentID, inst.InstanceOrdinal}
		if inst.State.IsFinal() && (live[k] || newestFinal[k] != id || full[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT][inst.Deployment.DeploymentID] == nil) {
			delete(out[apigen.CoreEntityType_CORE_ENTITY_INSTANCE], id)
		}
	}
	for id := range full[apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS] {
		if out[apigen.CoreEntityType_CORE_ENTITY_INSTANCE][id] == nil {
			delete(out[apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS], id)
		}
	}
	return out
}

var allNodeStatuses = []int64{0, 1, 2, 3, 4, 5, 6, 7, 8}

var oracleTypes = []apigen.CoreEntityType{
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, apigen.CoreEntityType_CORE_ENTITY_INSTANCE, apigen.CoreEntityType_CORE_ENTITY_NODE,
	apigen.CoreEntityType_CORE_ENTITY_SECRET, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, apigen.CoreEntityType_CORE_ENTITY_ASSET,
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY,
	apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY,
	apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY,
	apigen.CoreEntityType_CORE_ENTITY_SPACE, apigen.CoreEntityType_CORE_ENTITY_USER,
	apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT,
	apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET,
	apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG,
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK,
	apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT,
}

// assertFoldMatchesLiveTables checks a fold of the full event range, under
// the retention rule, against the live tables: the same entity ids as the pq
// getters list, the payload of the newest row, and the getter's own view of
// the entity.
func assertFoldMatchesLiveTables(t *testing.T, s *Service, fold foldState) {
	t.Helper()
	ctx := context.Background()
	q := s.q
	entity := func(m pq.Mutation) *apigen.CoreEntity { return &m.Entity }
	live := foldState{}
	put := func(typ apigen.CoreEntityType, id uint64, e *apigen.CoreEntity) {
		if live[typ] == nil {
			live[typ] = map[uint64]*apigen.CoreEntity{}
		}
		live[typ][id] = e
	}
	fold = retainForSnapshot(fold)
	for _, e := range erru.Must(q.ListActiveDeployments(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, e.Deployment.ID, entity(pq.DeploymentMutation(e)))
	}
	for _, e := range erru.Must(q.ListRetainedInstances(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_INSTANCE, e.InstanceID, entity(pq.InstanceMutation(apigen.AuthzVerb_AUTHZ_VERB_CREATE, e)))
	}
	for _, row := range erru.Must(q.ListNodeRows(ctx, allNodeStatuses)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NODE, row.Event.NodeID, entity(pq.NodeMutation(apigen.AuthzVerb_AUTHZ_VERB_CREATE, &row.Event)))
	}
	for _, st := range erru.Must(q.ListLatestInstanceStatuses(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, st.InstanceID, entity(pq.InstanceStatusMutation(0, 0, st)))
	}
	for _, st := range erru.Must(q.ListLatestNodeStatuses(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS, st.NodeID, entity(pq.NodeStatusMutation(0, 0, st)))
	}
	for _, row := range erru.Must(q.ListSecretRows(ctx)) {
		v := erru.Must(q.GetSecretVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion}))
		put(apigen.CoreEntityType_CORE_ENTITY_SECRET, row.ID, entity(pq.SecretMutation(pq.EventMeta{}, row.ID, pq.SecretEntity(row, v))))
	}
	for _, row := range erru.Must(q.ListPlainValueRows(ctx)) {
		v := erru.Must(q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion}))
		put(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, row.ID, entity(pq.PlainValueMutation(pq.EventMeta{}, row.ID, pq.PlainValueEntity(row, v))))
	}
	for _, row := range erru.Must(q.ListAssetRows(ctx)) {
		v := erru.Must(q.GetAssetVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion}))
		put(apigen.CoreEntityType_CORE_ENTITY_ASSET, row.ID, entity(pq.AssetMutation(pq.EventMeta{}, row.ID, pq.AssetEntity(row, v))))
	}
	for _, d := range erru.Must(q.ListVaultDirectories(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, d.ID, entity(pq.VaultDirectoryMutation(pq.EventMeta{}, d)))
	}
	for _, d := range erru.Must(q.ListAssetDirectories(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, d.ID, entity(pq.AssetDirectoryMutation(pq.EventMeta{}, d)))
	}
	for _, e := range erru.Must(q.ListNetworkPolicies(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, e.NetworkPolicyID, entity(pq.NetworkPolicyMutation(pq.EventMeta{}, e.NetworkPolicyID, e.Value)))
	}
	for _, e := range erru.Must(q.ListSpaceDomainPolicies(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, e.SpaceDomainPolicyID, entity(pq.SpaceDomainPolicyMutation(pq.EventMeta{}, e.SpaceDomainPolicyID, e.Value)))
	}
	for _, e := range erru.Must(q.ListNodeAccessPolicies(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, e.NodeAccessPolicyID, entity(pq.NodeAccessPolicyMutation(pq.EventMeta{}, e.NodeAccessPolicyID, e.Value)))
	}
	for _, e := range erru.Must(q.ListAcmeIssuanceAttempts(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, e.AttemptID, entity(pq.AcmeIssuanceAttemptMutation(pq.EventMeta{}, e.AttemptID, e.Value)))
	}
	for _, sp := range erru.Must(q.ListSpaces(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_SPACE, sp.ID, entity(pq.SpaceMutation(pq.EventMeta{}, sp)))
	}
	for _, r := range erru.Must(q.ListUserRows(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_USER, r.ID, entity(pq.UserMutation(pq.EventMeta{}, erru.Must(pq.UserEntity(r)))))
	}
	for _, r := range erru.Must(q.ListAuthzGrantTemplates(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, r.ID, entity(pq.AuthzGrantTemplateMutation(pq.EventMeta{}, erru.Must(pq.AuthzGrantTemplateEntity(r)))))
	}
	for _, r := range erru.Must(q.ListAuthzGrants(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, r.ID, entity(pq.AuthzGrantMutation(pq.EventMeta{}, r.ID, erru.Must(pq.AuthzGrantEntity(r)))))
	}
	for _, r := range erru.Must(q.ListAllAgentSessions(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, r.ID, entity(pq.AgentSessionMutation(pq.EventMeta{}, r.ID, r.Entity())))
	}
	for _, r := range erru.Must(q.ListAllUserSessions(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, r.ID, entity(pq.UserSessionMutation(pq.EventMeta{}, r.ID, r.Entity())))
	}
	for _, r := range erru.Must(q.ListNixStoreResetRows(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET, r.ID, entity(pq.NixStoreResetMutation(pq.EventMeta{}, r.ID, r.Entity())))
	}
	for _, k := range erru.Must(q.ListSecretKeyslots(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, k.ID, entity(pq.SecretKeyslotMutation(pq.EventMeta{}, k)))
	}
	for _, kind := range pq.ChunkKinds {
		for _, r := range erru.Must(q.ListChunks(ctx, kind)) {
			put(kind, r.ID, entity(pq.ChunkMutation(pq.EventMeta{}, r)))
		}
	}
	if r, err := q.GetSystemConfig(ctx); err == nil {
		put(apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, pq.SystemConfigEntityID, entity(pq.SystemConfigMutation(pq.EventMeta{}, erru.Must(apigen.DecodeSystemConfig(r.ConfigBlob)))))
	}
	for _, typ := range oracleTypes {
		ids := map[uint64]bool{}
		for id := range fold[typ] {
			ids[id] = true
		}
		for id := range live[typ] {
			ids[id] = true
		}
		for _, id := range sortedKeys(ids) {
			got, want := fold[typ][id], live[typ][id]
			switch {
			case got == nil:
				t.Fatalf("%v %d is live in the tables but absent from the fold", typ, id)
			case want == nil:
				t.Fatalf("%v %d is in the fold but not live: %+v", typ, id, got)
			}
			latest := erru.Must(q.LatestMutation(ctx, typ, id))
			if !bytes.Equal(got.Encode(), latest.Entity().Encode()) {
				t.Fatalf("%v %d fold differs from the newest logged payload\ngot: %+v\nlog: %+v", typ, id, got, latest.Entity())
			}
			if !bytes.Equal(got.Encode(), want.Encode()) {
				t.Fatalf("%v %d fold differs from the getter\ngot: %+v\nwant: %+v", typ, id, got, want)
			}
		}
	}
}

func spacePeer(spaceID uint64) apigen.NetworkPolicyPeer {
	return apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Space: &apigen.SpacePeer{SpaceID: spaceID}}}}
}

func createNetworkPolicyForTest(s *Service, author int64) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
		if err != nil {
			return err
		}
		now := time.Now().UnixMilli()
		policy := apigen.NetworkPolicy{Action: apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW, Source: spacePeer(1), Destination: spacePeer(1)}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: now, Author: author, EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
		return q.Apply(ctx, u, pq.NetworkPolicyMutation(meta, id, policy))
	}))
	return id
}

func deleteNetworkPolicyForTest(s *Service, id uint64) {
	ctx := context.Background()
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		if _, err := q.GetNetworkPolicy(ctx, id); err != nil {
			return err
		}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli()}
		return q.Apply(ctx, u, pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, id))
	}))
}

func createSpaceDomainPolicyForTest(s *Service, name string, author int64) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY)
		if err != nil {
			return err
		}
		policy := domainpolicy.Default()
		policy.Name = name
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: author, EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
		return q.Apply(ctx, u, pq.SpaceDomainPolicyMutation(meta, id, policy))
	}))
	return id
}

func createNodeAccessPolicyForTest(s *Service, name string, author int64) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY)
		if err != nil {
			return err
		}
		policy := nodeaccess.Builtins()[1]
		policy.Name, policy.Builtin = name, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_NONE
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: author, EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
		return q.Apply(ctx, u, pq.NodeAccessPolicyMutation(meta, id, policy))
	}))
	return id
}

func deleteNodeAccessPolicyForTest(s *Service, id uint64) {
	ctx := context.Background()
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		if _, err := q.GetNodeAccessPolicy(ctx, id); err != nil {
			return err
		}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli()}
		return q.Apply(ctx, u, pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, id))
	}))
}

func writeAcmeAttemptForTest(s *Service, id uint64, hostname string, attemptState apigen.AcmeIssuanceState) uint64 {
	ctx := context.Background()
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		verb := apigen.AuthzVerb_AUTHZ_VERB_UPDATE
		if id == 0 {
			var err error
			id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT)
			if err != nil {
				return err
			}
			verb = apigen.AuthzVerb_AUTHZ_VERB_CREATE
		}
		attempt := apigen.AcmeIssuanceAttempt{Hostname: hostname, Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: attemptState}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), EventType: verb}
		return q.Apply(ctx, u, pq.AcmeIssuanceAttemptMutation(meta, id, attempt))
	}))
	return id
}

func deleteAcmeAttemptForTest(s *Service, id uint64) {
	ctx := context.Background()
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli()}
		return q.Apply(ctx, u, pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, id))
	}))
}

func deleteSpaceDomainPolicyForTest(s *Service, id uint64) {
	ctx := context.Background()
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		if _, err := q.GetSpaceDomainPolicy(ctx, id); err != nil {
			return err
		}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli()}
		return q.Apply(ctx, u, pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, id))
	}))
}

func createUserForTest(s *Service, name string) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER)
		if err != nil {
			return err
		}
		now := time.Now().UnixMilli()
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: now, Author: int64(id), EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
		return q.Apply(ctx, u, pq.UserMutation(meta, apigen.User{ID: id, Name: apigen.Some(name), Authentication: apigen.UserAuthentication{WebAuthnID: []byte{byte(id)}}}))
	}))
	return id
}

func allowRule() apigen.AuthzTemplateRule {
	return apigen.AuthzTemplateRule{Effect: apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{}}}, Selector: apigen.AuthzTemplateSelector{
		Permissions: apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Selector: &apigen.AuthzPermissionSelector{}}},
		Spaces:      apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Selector: &apigen.AuthzSpaceSelector{}}},
		EntityTypes: apigen.AuthzTemplateEntityTypeSelector{Value: apigen.AuthzTemplateEntityTypeSelectorValueOneof{Selector: &apigen.AuthzEntityTypeSelector{}}},
		EntityRefs:  apigen.AuthzTemplateEntityRefSelector{Value: apigen.AuthzTemplateEntityRefSelectorValueOneof{Selector: &apigen.AuthzEntityRefSelector{}}},
	}}
}

func insertGrantTemplateForTest(t *testing.T, s *Service, name string, author int64) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
		if err != nil {
			return err
		}
		now := time.Now().UnixMilli()
		record := apigen.AuthzGrantTemplate{ID: id, Name: name, Spec: apigen.AuthzGrantTemplateSpec{Rules: []apigen.AuthzTemplateRule{allowRule()}}}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: now, Author: author, EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
		return q.Apply(ctx, u, pq.AuthzGrantTemplateMutation(meta, record))
	}); err != nil {
		t.Fatal(err)
	}
	return id
}

func deleteGrantTemplateForTest(t *testing.T, s *Service, id uint64) {
	t.Helper()
	ctx := context.Background()
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		if _, err := q.GetAuthzGrantTemplate(ctx, id); err != nil {
			return err
		}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli()}
		return q.Apply(ctx, u, pq.DeleteMutation(meta, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, id))
	}); err != nil {
		t.Fatal(err)
	}
}

func insertNamedGrantForTest(t *testing.T, s *Service, name string, author int64) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		now := time.Now().UnixMilli()
		record := apigen.AuthzGrant{
			Name:     apigen.Some(name),
			Disabled: true,
			Users:    apigen.AuthzUserSelector{AllUsersExcluding: apigen.Some(apigen.UserIdList{Values: []uint64{4}})},
			Grant:    apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: &apigen.AuthzRule{Effect: apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{}}}}}},
		}
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: now, Author: author, EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}
		return q.Apply(ctx, u, pq.AuthzGrantMutation(meta, id, record))
	}); err != nil {
		t.Fatal(err)
	}
	return id
}

type equivalenceScenario struct {
	pinned   *apigen.DeploymentRecord
	released *apigen.DeploymentRecord
	draining *apigen.DeploymentRecord
	empty    *apigen.DeploymentRecord
}

// seedEquivalenceScenario writes every entity type the fold oracles compare,
// with history the bootstrap compacts: a deployment whose older version a
// live instance pins, ordinals with a retained final, a superseded final, a
// deployment deleted while pinned and then released, one deleted while an
// instance still drains, one deleted with no instance, and value histories
// with renames, updates, and deletes.
func seedEquivalenceScenario(t *testing.T, s *Service) equivalenceScenario {
	t.Helper()
	ctx := apigen.Context{}
	node := testNode(s, "primary")
	other := testNode(s, "secondary")
	setNodeStatusForTest(s, node.Identifier, true, time.Now())
	setNodeStatusForTest(s, other.Identifier, false, time.Now())
	setNodeStatusForTest(s, node.Identifier, true, time.Now())
	running := func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING, 42)
	}
	stopped := func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
	}
	pinned := mustCreateDeploymentForNodeRunning(s, ctx, 1, "pinned", node.ID, true, testSpecWithVersion("v1"))
	oldRun := createInstanceForTest(s, pinned.Deployment.ID, pinned.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, oldRun.ID, running)
	mustSetDeploymentWorkloadState(s, ctx, pinned.Deployment.ID, "v2", true)
	newRun := createInstanceForTest(s, pinned.Deployment.ID, pinned.Meta.Version+1, other.ID, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, newRun.ID, running)
	writeInstanceStatusForTest(s, newRun.ID, running)
	retainedFinal := createInstanceForTest(s, pinned.Deployment.ID, pinned.Meta.Version+1, node.ID, 2, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, retainedFinal.ID, stopped)
	setInstanceState(s, retainedFinal.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	superseded := createInstanceForTest(s, pinned.Deployment.ID, pinned.Meta.Version+1, node.ID, 3, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, superseded.ID, stopped)
	setInstanceState(s, superseded.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	replacement := createInstanceForTest(s, pinned.Deployment.ID, pinned.Meta.Version+1, node.ID, 3, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, replacement.ID, running)

	released := mustCreateDeploymentForNodeRunning(s, ctx, 1, "released", node.ID, true, testSpecWithVersion("v1"))
	releasedRun := createInstanceForTest(s, released.Deployment.ID, released.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, releasedRun.ID, running)
	deleteDeployment(s, ctx, released.Deployment.ID)
	writeInstanceStatusForTest(s, releasedRun.ID, stopped)
	setInstanceState(s, releasedRun.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)

	draining := mustCreateDeploymentForNodeRunning(s, ctx, 1, "draining", other.ID, true, testSpecWithVersion("v1"))
	drainingRun := createInstanceForTest(s, draining.Deployment.ID, draining.Meta.Version, other.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, drainingRun.ID, running)
	deleteDeployment(s, ctx, draining.Deployment.ID)
	setInstanceState(s, drainingRun.ID, apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING)

	empty := mustCreateDeploymentForNodeRunning(s, ctx, 1, "empty", node.ID, false, testSpecWithVersion("v1"))
	updateDeploymentSpec(s, ctx, empty.Deployment.ID, testSpecWithVersion("v2"))
	deleteDeployment(s, ctx, empty.Deployment.ID)

	kept := createSecretForTest(s, "kept")
	appendSecretVersionForTest(s, kept, []byte{9})
	carrySecretForTest(s, kept, "kept-renamed", apigen.AuthzVerb_AUTHZ_VERB_UPDATE)
	gone := createSecretForTest(s, "gone")
	carrySecretForTest(s, gone, "gone", apigen.AuthzVerb_AUTHZ_VERB_DELETE)
	plainValue := createPlainValueForTest(s, "config", "one")
	writePlainValueForTest(s, plainValue, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, "two")
	renamePlainValueForTest(s, plainValue, "config-renamed")
	writePlainValueForTest(s, plainValue, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, "three")
	deletedPlainValue := createPlainValueForTest(s, "deleted", "one")
	writePlainValueForTest(s, deletedPlainValue, apigen.AuthzVerb_AUTHZ_VERB_DELETE, "")
	folder := createVaultDirectoryForTest(s, 1, 0, "folder", 1)
	deleteVaultDirectoryForTest(s, createVaultDirectoryForTest(s, 1, folder.ID, "gone", 1).ID)
	asset := setAssetByKeyForTest(s, "asset", []byte("value"))
	setAssetByKeyForTest(s, "asset", []byte("value two"))
	deleted := setAssetByKeyForTest(s, "deleted", []byte("value"))
	deleteAssetForTest(s, deleted.AssetID)
	if asset.AssetID == deleted.AssetID {
		t.Fatal("asset ids collided")
	}
	createNetworkPolicyForTest(s, 1)
	deleteNetworkPolicyForTest(s, createNetworkPolicyForTest(s, 2))
	createSpaceDomainPolicyForTest(s, "kept", 1)
	deleteSpaceDomainPolicyForTest(s, createSpaceDomainPolicyForTest(s, "gone", 2))
	createNodeAccessPolicyForTest(s, "kept", 1)
	deleteNodeAccessPolicyForTest(s, createNodeAccessPolicyForTest(s, "gone", 2))
	writeAcmeAttemptForTest(s, writeAcmeAttemptForTest(s, 0, "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED), "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED)
	writeAcmeAttemptForTest(s, 0, "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED)
	deleteAcmeAttemptForTest(s, writeAcmeAttemptForTest(s, 0, "gone.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED))
	createSpaceForTest(s, "kept")
	deleteSpaceForTest(s, createSpaceForTest(s, "gone").ID)
	createUserForTest(s, "alice")
	createUserForTest(s, "bob")
	dir := createAssetDirectoryForTest(s, 1, 0, "dir", 1)
	deleteAssetDirectoryForTest(s, createAssetDirectoryForTest(s, 1, dir.ID, "gone", 1).ID)
	insertGrantForTest(t, s, 7, 3, 123)
	deleteGrantForTest(t, s, insertGrantForTest(t, s, 8, 3, 124))
	insertGrantTemplateForTest(t, s, "kept", 3)
	deleteGrantTemplateForTest(t, s, insertGrantTemplateForTest(t, s, "gone", 3))
	insertNamedGrantForTest(t, s, "kept", 3)
	deleteGrantForTest(t, s, insertNamedGrantForTest(t, s, "gone", 3))
	seedLatestOnlyHistory(t, s)
	return equivalenceScenario{pinned: pinned, released: released, draining: draining, empty: empty}
}

func TestFullRangeFoldMatchesLiveTables(t *testing.T) {
	s := Open(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	seedEquivalenceScenario(t, s)
	fold := fullFold(t, s.q)
	for _, typ := range oracleTypes {
		if len(fold[typ]) == 0 {
			t.Fatalf("scenario left no live %v", typ)
		}
	}
	assertFoldMatchesLiveTables(t, s, fold)
}

func TestSnapshotFoldMatchesFullRangeFold(t *testing.T) {
	s := Open(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	scenario := seedEquivalenceScenario(t, s)
	full := fullFold(t, s.q)
	want := retainForSnapshot(full)
	if len(want[apigen.CoreEntityType_CORE_ENTITY_INSTANCE]) >= len(full[apigen.CoreEntityType_CORE_ENTITY_INSTANCE]) {
		t.Fatal("scenario left nothing for the snapshot to compact")
	}
	assertFoldEqual(t, "snapshot", snapshotFold(t, s.q), want)
	assertSnapshotMatchesRebuild(t, s.q)
	deployment := apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	if got := snapshotEntries(t, s.q, deployment, scenario.pinned.Deployment.ID); len(got) != 2 || got[0].Meta.Version != 1 || got[1].Meta.Version != 2 || got[0].Meta.Deleted || got[1].Meta.Deleted {
		t.Fatalf("snapshot holds %+v for the pinned deployment, want the pinned and the newest version", got)
	}
	if got := snapshotEntries(t, s.q, deployment, scenario.released.Deployment.ID); len(got) != 0 {
		t.Fatalf("snapshot holds %d entries of the released deployment", len(got))
	}
	if got := snapshotEntries(t, s.q, deployment, scenario.draining.Deployment.ID); len(got) != 1 || !got[0].Meta.Deleted || got[0].Meta.Version != 1 {
		t.Fatalf("snapshot holds %+v for the draining deployment, want the pinned version marked deleted", got)
	}
	if got := snapshotEntries(t, s.q, deployment, scenario.empty.Deployment.ID); len(got) != 0 {
		t.Fatalf("snapshot holds %d entries of the deleted empty deployment", len(got))
	}
}

func TestPublishedUpdatesMatchReplayedEvents(t *testing.T) {
	s := Open(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	ctx := context.Background()
	before := erru.Must(s.q.GetGlobalSeq(ctx))
	sub, unsub := s.SubscribeUpdates()
	defer unsub()
	seedEquivalenceScenario(t, s)
	after := erru.Must(s.q.GetGlobalSeq(ctx))
	replay := fullFold(t, s.q)
	published := foldState{}
	foldInto(published, erru.Must(s.q.WriteEventsInRange(ctx, -1, before))...)
	next := before + 1
	for next <= after {
		select {
		case update := <-sub:
			if update.Seq != next {
				t.Fatalf("published seq %d, want %d", update.Seq, next)
			}
			assertUpdateReplays(t, s, update)
			foldInto(published, &update)
			next++
		case <-time.After(3 * time.Second):
			t.Fatalf("no update published for seq %d", next)
		}
	}
	select {
	case update := <-sub:
		t.Fatalf("unexpected update after the last commit: %+v", update)
	default:
	}
	assertFoldEqual(t, "published stream", published, replay)
}

func createAgentSessionForTest(t *testing.T, s *Service, sessionID string, userID uint64) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION)
		if err != nil {
			return err
		}
		doc := &apigen.AgentSession{SessionID: sessionID, UserID: userID, Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING, RequestingAddress: "10.0.0.1", ApprovalCode: apigen.Some("1234")}
		return q.Apply(ctx, u, pq.AgentSessionMutation(pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}, id, doc))
	}); err != nil {
		t.Fatal(err)
	}
	return id
}

func approveAgentSessionForTest(t *testing.T, s *Service, sessionID string) {
	t.Helper()
	ctx := context.Background()
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		row, err := q.GetAgentSession(ctx, sessionID)
		if err != nil {
			return err
		}
		row.Status, row.ApprovedAt, row.TokenHash, row.TokenPrefix, row.ExpiresAt = int64(apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED), 1_700_000_100, []byte{9, 9}, "a_abcd", 1_700_100_000
		return q.Apply(ctx, u, pq.AgentSessionMutation(pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: int64(row.UserID), EventType: apigen.AuthzVerb_AUTHZ_VERB_UPDATE}, row.ID, row.Entity()))
	}); err != nil {
		t.Fatal(err)
	}
}

func createUserSessionForTest(t *testing.T, s *Service, sessionID string, userID uint64, revoked bool) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION)
		if err != nil {
			return err
		}
		doc := &apigen.UserSession{SessionID: sessionID, UserID: apigen.Some(userID), ExpiresAt: time.Unix(1_700_200_000, 0), TokenHash: apigen.Some([]byte{1, 2}), UserAgent: "test"}
		return q.Apply(ctx, u, pq.UserSessionMutation(pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: int64(userID), EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}, id, doc))
	}); err != nil {
		t.Fatal(err)
	}
	if revoked {
		if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
			row, err := q.GetUserSession(ctx, sessionID)
			if err != nil {
				return err
			}
			row.RevokedAt = 1_700_000_500
			return q.Apply(ctx, u, pq.UserSessionMutation(pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: int64(userID), EventType: apigen.AuthzVerb_AUTHZ_VERB_UPDATE}, row.ID, row.Entity()))
		}); err != nil {
			t.Fatal(err)
		}
	}
	return id
}

func requestNixStoreResetForTest(t *testing.T, s *Service, repo string, requestedAt int64) {
	t.Helper()
	ctx := context.Background()
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		meta := pq.EventMeta{GlobalSeq: u.Seq, EventTime: requestedAt, Author: 1, EventType: apigen.AuthzVerb_AUTHZ_VERB_UPDATE}
		var id uint64
		switch previous, err := q.GetNixStoreReset(ctx, repo); {
		case errors.Is(err, sql.ErrNoRows):
			meta.EventType = apigen.AuthzVerb_AUTHZ_VERB_CREATE
			if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET); err != nil {
				return err
			}
		case err != nil:
			return err
		default:
			id = previous.ID
		}
		return q.Apply(ctx, u, pq.NixStoreResetMutation(meta, id, &apigen.NixStoreReset{Repo: repo}))
	}); err != nil {
		t.Fatal(err)
	}
}

func machineKeyslot(nodeID uint64) apigen.KeyslotWrapping {
	return apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{MachineKey: &apigen.MachineKey{NodeID: nodeID}}}
}

func recoveryKeyslot() apigen.KeyslotWrapping {
	return apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{RecoveryCode: &apigen.RecoveryCode{KdfSalt: []byte{3}}}}
}

func sameKeyslotWrapping(a, b apigen.KeyslotWrapping) bool {
	switch {
	case a.Value.MachineKey != nil && b.Value.MachineKey != nil:
		return a.Value.MachineKey.NodeID == b.Value.MachineKey.NodeID
	case a.Value.RecoveryCode != nil && b.Value.RecoveryCode != nil:
		return true
	}
	return false
}

func writeKeyslotForTest(t *testing.T, s *Service, wrapping apigen.KeyslotWrapping, smkVersion uint32) {
	t.Helper()
	ctx := context.Background()
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		now := time.Now().UnixMilli()
		slot := apigen.SecretKeyslot{SmkVersion: smkVersion, WrappedSmk: []byte{byte(smkVersion)}, Nonce: []byte{2}, Wrapping: wrapping}
		verb := apigen.AuthzVerb_AUTHZ_VERB_CREATE
		for _, k := range erru.Must(q.ListSecretKeyslots(ctx)) {
			if sameKeyslotWrapping(k.Wrapping, wrapping) {
				verb, slot.ID = apigen.AuthzVerb_AUTHZ_VERB_UPDATE, k.ID
			}
		}
		if slot.ID == 0 {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT)
			if err != nil {
				return err
			}
			slot.ID = id
		}
		return q.Apply(ctx, u, pq.SecretKeyslotMutation(pq.EventMeta{GlobalSeq: u.Seq, EventTime: now, Author: 7, EventType: verb}, slot))
	}); err != nil {
		t.Fatal(err)
	}
}

func deleteKeyslotsForTest(t *testing.T, s *Service, nodeID uint64) {
	t.Helper()
	ctx := context.Background()
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		deletes, err := q.NodeSecretKeyslotDeletes(ctx, pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli()}, nodeID)
		if err != nil {
			return err
		}
		return q.Apply(ctx, u, deletes...)
	}); err != nil {
		t.Fatal(err)
	}
}

func boolSetting(v bool) apigen.BoolSetting {
	return apigen.BoolSetting{Value: apigen.BoolSettingValue{Value: apigen.BoolSettingValueValueOneof{Literal: &v}}}
}

func stringSetting(v string) apigen.StringSetting {
	return apigen.StringSetting{Value: apigen.StringSettingValue{Value: apigen.StringSettingValueValueOneof{Literal: &v}}}
}

func testSystemConfig(hash string) *apigen.SystemConfig {
	return &apigen.SystemConfig{
		MasterPasswordHash: apigen.Some(hash),
		NetworkUlaPrefix:   []byte{0xfd, 1, 2, 3, 4, 5},
		Settings: apigen.ClusterSettings{
			HttpWeb:  apigen.HttpWebSettings{Enabled: boolSetting(true), Listen: stringSetting(":8080")},
			HttpsWeb: apigen.HttpsWebSettings{Enabled: boolSetting(false), Listen: stringSetting(":8443"), TlsSelfManaged: boolSetting(true), AcmeHosts: stringSetting(""), AcmeEmail: stringSetting("")},
			Cluster:  apigen.ClusterListenSettings{Listen: stringSetting(":7443"), EnrollmentListen: stringSetting(":7444")},
			Backup: apigen.BackupSettings{Enabled: boolSetting(false), S3AccessKeyID: stringSetting(""), S3Bucket: stringSetting(""), S3Path: stringSetting(""),
				S3Region: stringSetting(""), S3Endpoint: stringSetting("")},
			LargeAssets: apigen.LargeAssetsSettings{UseSeparateS3: boolSetting(false), S3AccessKeyID: stringSetting(""), S3Bucket: stringSetting(""), S3Path: stringSetting(""),
				S3Region: stringSetting(""), S3Endpoint: stringSetting(""), KeepLocalCopy: boolSetting(true)},
			Auth:    apigen.AuthSettings{PasswordLoginEnabled: boolSetting(false), RequirePasskey: boolSetting(false)},
			Archive: apigen.ArchiveSettings{Enabled: boolSetting(false), S3Path: stringSetting("")},
		},
	}
}

func writeSystemConfigForTest(t *testing.T, s *Service, hash string) {
	t.Helper()
	ctx := context.Background()
	if err := s.Commit(ctx, nil, func(q *pq.Queries, u *WriteUpdate) error {
		verb := apigen.AuthzVerb_AUTHZ_VERB_UPDATE
		if _, err := q.GetSystemConfig(ctx); errors.Is(err, sql.ErrNoRows) {
			verb = apigen.AuthzVerb_AUTHZ_VERB_CREATE
		} else if err != nil {
			return err
		}
		return q.Apply(ctx, u, pq.SystemConfigMutation(pq.EventMeta{GlobalSeq: u.Seq, EventTime: time.Now().UnixMilli(), Author: 1, EventType: verb}, testSystemConfig(hash)))
	}); err != nil {
		t.Fatal(err)
	}
}

// seedLatestOnlyHistory writes creates and updates of the session, reset,
// keyslot, and settings types, with one keyslot removed again.
func seedLatestOnlyHistory(t *testing.T, s *Service) {
	t.Helper()
	createAgentSessionForTest(t, s, "agent-pending", 1)
	createAgentSessionForTest(t, s, "agent-approved", 1)
	approveAgentSessionForTest(t, s, "agent-approved")
	createUserSessionForTest(t, s, "user-live", 1, false)
	createUserSessionForTest(t, s, "user-revoked", 2, true)
	requestNixStoreResetForTest(t, s, "github.com/acme/app", 1_000)
	requestNixStoreResetForTest(t, s, "github.com/acme/app", 2_000)
	requestNixStoreResetForTest(t, s, "github.com/acme/lib", 3_000)
	writeKeyslotForTest(t, s, machineKeyslot(1), 1)
	writeKeyslotForTest(t, s, machineKeyslot(2), 1)
	writeKeyslotForTest(t, s, recoveryKeyslot(), 1)
	writeKeyslotForTest(t, s, recoveryKeyslot(), 2)
	deleteKeyslotsForTest(t, s, 2)
	writeSystemConfigForTest(t, s, "one")
	writeSystemConfigForTest(t, s, "two")
	seedChunkHistory(t, s)
}

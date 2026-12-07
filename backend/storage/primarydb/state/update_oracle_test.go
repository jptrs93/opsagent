package state

import (
	"bytes"
	"cmp"
	"context"
	"database/sql"
	"encoding/binary"
	"errors"
	"maps"
	"path/filepath"
	"reflect"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

type foldState = map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity

type publishedBlock struct {
	*apigen.Block
	// rows is the metadata the row of each entity the block wrote held when the block was published, read under the write lock.
	rows map[entityKey]apigen.WriteMetadata
}

func subscribePublished(s *Engine) (chan publishedBlock, func()) {
	ctx := context.Background()
	_, ch, unsubscribe := Subscribe(s, func() struct{} { return struct{}{} }, func(c *Commit) (publishedBlock, bool) {
		rows := map[entityKey]apigen.WriteMetadata{}
		for m := range c.Block.Mutations() {
			if md := erru.Must(s.q.MetadataOf(ctx, m.Type(), m.EntityID())); md != nil {
				rows[entityKey{m.Type(), m.EntityID()}] = *md
			}
		}
		return publishedBlock{c.Block, rows}, true
	})
	return ch, unsubscribe
}

func mutationsOfBlock(b *apigen.Block) []*apigen.Mutation {
	return slices.Collect(b.Mutations())
}

// assertBlockMetadata checks the metadata of what a block wrote. Every
// mutation states a version, and a delete carries no payload. The row of an
// entity the block wrote carries a creation time and the acceptance, the
// author and the version of the last event of the block that wrote it. A
// delete, an instance the block finalized and a status may be left with no
// row.
func assertBlockMetadata(t *testing.T, published publishedBlock) {
	t.Helper()
	type write struct {
		header *apigen.EventHeader
		m      *apigen.Mutation
	}
	last := map[entityKey]write{}
	if published.Time == 0 {
		t.Fatalf("block %d states no time", published.BlockSeq)
	}
	for event := range published.Events() {
		if event.Header.AuthorTime == 0 || event.Header.AuthorKind == apigen.AuthorKind_AUTHOR_KIND_UNSPECIFIED || len(event.Mutations) == 0 {
			t.Fatalf("block %d holds a malformed event: %+v", published.BlockSeq, event.Header)
		}
		for i := range event.Mutations {
			m := &event.Mutations[i]
			if m.Header.Version == 0 {
				t.Fatalf("%v %d states no version in block %d", m.Type(), m.EntityID(), published.BlockSeq)
			}
			if (m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE) != (m.Entity() == nil) {
				t.Fatalf("%v %d: a %v carries the payload %+v in block %d", m.Type(), m.EntityID(), m.Kind(), m.Entity(), published.BlockSeq)
			}
			last[entityKey{m.Type(), m.EntityID()}] = write{&event.Header, m}
		}
	}
	for key, w := range last {
		md, ok := published.rows[key]
		if !ok {
			if w.m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
				continue
			}
			e := w.m.Entity().Value
			if (e.Instance == nil || !e.Instance.State.IsFinal()) && e.InstanceStatus == nil && e.NodeObservedStatus == nil {
				t.Fatalf("%v %d has no row after block %d wrote it", key.t, key.id, published.BlockSeq)
			}
			continue
		}
		if md.CreatedTime == 0 || md.BlockSeq() == 0 || md.BlockSeq() > published.BlockSeq {
			t.Fatalf("%v %d holds no write metadata after block %d: %+v", key.t, key.id, published.BlockSeq, md)
		}
		if md.BlockSeq() < published.BlockSeq {
			t.Fatalf("%v %d kept the metadata of block %d after block %d wrote it", key.t, key.id, md.BlockSeq(), published.BlockSeq)
		}
		if md.Acceptance.Time != published.Time || md.Authorship.Time != w.header.AuthorTime || !reflect.DeepEqual(md.Authorship.AuthorOf(), w.header.AuthorOf()) || md.Authorship.Version != w.m.Header.Version {
			t.Fatalf("%v %d metadata %+v differs from its event %+v at version %d in block %d", key.t, key.id, md, *w.header, w.m.Header.Version, published.BlockSeq)
		}
	}
}

func assertBlockMatchesLog(t *testing.T, s *Engine, published publishedBlock) {
	t.Helper()
	ctx := context.Background()
	last := erru.Must(s.q.LastBlockSeq(ctx))
	if published.BlockSeq != last {
		t.Fatalf("published block %d, and the last block of the log is %d", published.BlockSeq, last)
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatalf("the trees differ from the tables at block %d: %v", last, err)
	}
	assertBlockReplays(t, s, published)
}

func assertBlockReplays(t *testing.T, s *Engine, published publishedBlock) {
	t.Helper()
	logged := erru.Must(s.q.Blocks(context.Background(), published.BlockSeq-1, published.BlockSeq))
	if len(logged) != 1 {
		t.Fatalf("block %d reads back as %d blocks", published.BlockSeq, len(logged))
	}
	if !bytes.Equal(published.Encode(), logged[0].Encode()) {
		t.Fatalf("the published block differs from the log at block %d\ngot: %+v\nwant: %+v", published.BlockSeq, published.Block, logged[0])
	}
	assertBlockMetadata(t, published)
}

func foldInto(state foldState, blocks ...*apigen.Block) {
	for _, b := range blocks {
		for m := range b.Mutations() {
			if state[m.Type()] == nil {
				state[m.Type()] = map[uint64]*apigen.CoreEntity{}
			}
			if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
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
	last := erru.Must(q.LastBlockSeq(ctx))
	state := foldState{}
	foldInto(state, erru.Must(q.Blocks(ctx, 0, last))...)
	return state
}

// snapshotFold is the state the tables hold: the newest entry of every
// entity, and nothing for a deployment whose last version deletes it.
func snapshotFold(t *testing.T, q *pq.Queries) foldState {
	t.Helper()
	return foldEntries(erru.Must(q.SnapshotAll(context.Background())))
}

// viewFold is the same fold of the view state alone.
func viewFold(t *testing.T, q *pq.Queries) foldState {
	t.Helper()
	return foldEntries(erru.Must(q.ViewSnapshot(context.Background())))
}

func foldEntries(entries []*apigen.EntityRow) foldState {
	state := foldState{}
	for _, e := range entries {
		if e.Deleted {
			delete(state[e.Type], e.ID)
			continue
		}
		if state[e.Type] == nil {
			state[e.Type] = map[uint64]*apigen.CoreEntity{}
		}
		state[e.Type][e.ID] = &e.Entity
	}
	return state
}

// assertSnapshotMatchesRebuild is the metadata oracle: the snapshot of the
// live tables, entry for entry including metadata, equals the snapshot of
// tables rebuilt from the write log alone, and so does the view state. The
// rebuild runs in a transaction that is rolled back.
func assertSnapshotMatchesRebuild(t *testing.T, q *pq.Queries) {
	t.Helper()
	ctx := context.Background()
	live, liveView := erru.Must(q.SnapshotAll(ctx)), erru.Must(q.ViewSnapshot(ctx))
	assertSnapshotWellFormed(t, live)
	var rebuilt, rebuiltView []*apigen.EntityRow
	rollback := errors.New("rollback")
	if err := q.Tx(ctx, func(tx *pq.Queries) error {
		if err := tx.RebuildFromLog(ctx); err != nil {
			return err
		}
		var err error
		if rebuilt, err = tx.SnapshotAll(ctx); err != nil {
			return err
		}
		if rebuiltView, err = tx.ViewSnapshot(ctx); err != nil {
			return err
		}
		return rollback
	}); !errors.Is(err, rollback) {
		t.Fatalf("rebuild: %v", err)
	}
	for label, pair := range map[string][2][]*apigen.EntityRow{"snapshot": {live, rebuilt}, "view state": {liveView, rebuiltView}} {
		live, rebuilt := pair[0], pair[1]
		if len(live) != len(rebuilt) {
			t.Fatalf("%s holds %d entries, rebuilt %d", label, len(live), len(rebuilt))
		}
		for i := range live {
			if !bytes.Equal(encodeEntry(live[i]), encodeEntry(rebuilt[i])) {
				t.Fatalf("%s entry %d differs from the rebuild\nlive: %+v %+v\nrebuilt: %+v %+v", label, i, live[i].Metadata, live[i].Entity, rebuilt[i].Metadata, rebuilt[i].Entity)
			}
		}
	}
}

func encodeEntry(e *apigen.EntityRow) []byte {
	out := binary.BigEndian.AppendUint64([]byte{byte(e.Type)}, e.ID)
	out = binary.BigEndian.AppendUint32(out, e.ValueVersion)
	out = append(out, e.Metadata.Encode()...)
	if e.Deleted {
		return out
	}
	return append(out, e.Entity.Encode()...)
}

func isValueType(typ apigen.CoreEntityType) bool {
	return typ == apigen.CoreEntityType_CORE_ENTITY_SECRET || typ == apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE || typ == apigen.CoreEntityType_CORE_ENTITY_ASSET
}

// assertSnapshotWellFormed checks the shape of a snapshot: every entry
// carries a payload and metadata with a creation time and the acceptance of
// a write, the counters of its type, and the versions of one entity in
// ascending order.
func assertSnapshotWellFormed(t *testing.T, entries []*apigen.EntityRow) {
	t.Helper()
	type key struct {
		typ apigen.CoreEntityType
		id  uint64
	}
	previous := map[key]*apigen.EntityRow{}
	closed := map[apigen.CoreEntityType]bool{}
	for i, e := range entries {
		md := &e.Metadata
		if (!e.Deleted && e.Entity.Value.Validate() != nil) || md.CreatedTime == 0 || md.Acceptance.Time == 0 || md.BlockSeq() == 0 {
			t.Fatalf("snapshot entry %d (%v %d) is malformed: %+v %+v", i, e.Type, e.ID, md, e.Entity)
		}
		if i > 0 && entries[i-1].Type != e.Type {
			closed[entries[i-1].Type] = true
		}
		if closed[e.Type] {
			t.Fatalf("snapshot entry %d (%v) reopens a type", i, e.Type)
		}
		if md.Authorship.Version == 0 || (e.ValueVersion > 0) != isValueType(e.Type) {
			t.Fatalf("%v %d carries the wrong counters: version %d, value version %d", e.Type, e.ID, md.Authorship.Version, e.ValueVersion)
		}
		k := key{e.Type, e.ID}
		if p := previous[k]; p != nil {
			if md.Authorship.Version <= p.Metadata.Authorship.Version && e.ValueVersion <= p.ValueVersion {
				t.Fatalf("snapshot repeats %v %d without a later version: %+v after %+v", k.typ, k.id, md, p.Metadata)
			}
			if p.Deleted || md.CreatedTime != p.Metadata.CreatedTime {
				t.Fatalf("snapshot versions of %v %d disagree on the creation time, or follow the version that deletes it: %+v after %+v", k.typ, k.id, md, p.Metadata)
			}
		} else if e.ValueVersion > 1 {
			t.Fatalf("snapshot opens %v %d at value version %d, want every version", k.typ, k.id, e.ValueVersion)
		} else if e.Deleted {
			t.Fatalf("snapshot holds the version that deletes %v %d and no version before it", k.typ, k.id)
		}
		if e.Deleted && e.Type != apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT {
			t.Fatalf("snapshot carries a deleted %v %d", k.typ, k.id)
		}
		previous[k] = e
	}
}

// viewEntries returns the entries of one entity that are in the view state,
// in snapshot order.
func viewEntries(t *testing.T, q *pq.Queries, typ apigen.CoreEntityType, id uint64) []*apigen.EntityRow {
	t.Helper()
	var out []*apigen.EntityRow
	for _, e := range erru.Must(q.ViewSnapshot(context.Background())) {
		if e.Type == typ && e.ID == id {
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

// viewStateOf applies the rule of the view state to a full fold: finalized
// instances stay only as the newest final of an ordinal with no live
// instance under a live deployment, and statuses follow their instance.
func viewStateOf(full foldState) foldState {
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
	apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY, apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG,
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK,
	apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT,
	apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE,
}

// assertFoldMatchesLiveTables checks a fold of the full event range against
// the live tables: the same entity ids as the pq getters list, the payload of
// the newest row, and the getter's own view of the entity.
func assertFoldMatchesLiveTables(t *testing.T, s *Engine, fold foldState) {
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
	for _, e := range erru.Must(q.ListActiveDeployments(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, e.Deployment.ID, entity(pq.DeploymentMutation(pq.Create, &e.Deployment)))
	}
	for _, e := range erru.Must(q.ListAllInstances(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_INSTANCE, e.InstanceID, entity(pq.InstanceMutation(pq.Create, &e.Value)))
	}
	for _, row := range erru.Must(q.ListNodeRows(ctx, allNodeStatuses)) {
		node := row.Event.Value
		node.ID = row.Event.NodeID
		put(apigen.CoreEntityType_CORE_ENTITY_NODE, node.ID, entity(pq.NodeMutation(pq.Create, &node)))
	}
	for _, st := range erru.Must(q.ListLatestInstanceStatuses(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, st.InstanceID, entity(pq.InstanceStatusMutation(1, st)))
	}
	for _, st := range erru.Must(q.ListLatestNodeObservedStatuses(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, st.NodeID, entity(pq.NodeObservedStatusMutation(1, st)))
	}
	for _, row := range erru.Must(q.ListSecretRows(ctx)) {
		v := erru.Must(q.GetSecretVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion}))
		put(apigen.CoreEntityType_CORE_ENTITY_SECRET, row.ID, entity(pq.SecretMutation(pq.Create, row.ID, pq.SecretEntity(row, v))))
	}
	for _, row := range erru.Must(q.ListPlainValueRows(ctx)) {
		v := erru.Must(q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion}))
		put(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, row.ID, entity(pq.PlainValueMutation(pq.Create, row.ID, pq.PlainValueEntity(row, v))))
	}
	for _, row := range erru.Must(q.ListAssetRows(ctx)) {
		v := erru.Must(q.GetAssetVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion}))
		put(apigen.CoreEntityType_CORE_ENTITY_ASSET, row.ID, entity(pq.AssetMutation(pq.Create, row.ID, pq.AssetEntity(row, v))))
	}
	for _, d := range erru.Must(q.ListVaultDirectories(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, d.ID, entity(pq.VaultDirectoryMutation(pq.Create, d)))
	}
	for _, d := range erru.Must(q.ListAssetDirectories(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, d.ID, entity(pq.AssetDirectoryMutation(pq.Create, d)))
	}
	for _, e := range erru.Must(q.ListNetworkPolicies(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, e.NetworkPolicyID, entity(pq.NetworkPolicyMutation(pq.Create, e.NetworkPolicyID, e.Value)))
	}
	for _, e := range erru.Must(q.ListSpaceDomainPolicies(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, e.SpaceDomainPolicyID, entity(pq.SpaceDomainPolicyMutation(pq.Create, e.SpaceDomainPolicyID, e.Value)))
	}
	for _, e := range erru.Must(q.ListNodeAccessPolicies(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, e.NodeAccessPolicyID, entity(pq.NodeAccessPolicyMutation(pq.Create, e.NodeAccessPolicyID, e.Value)))
	}
	for _, e := range erru.Must(q.ListAcmeIssuanceAttempts(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, e.AttemptID, entity(pq.AcmeIssuanceAttemptMutation(pq.Create, e.AttemptID, e.Value)))
	}
	for _, sp := range erru.Must(q.ListSpaces(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_SPACE, sp.ID, entity(pq.SpaceMutation(pq.Create, sp)))
	}
	for _, r := range erru.Must(q.ListUserRows(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_USER, r.ID, entity(pq.UserMutation(pq.Create, erru.Must(pq.UserEntity(r)))))
	}
	for _, r := range erru.Must(q.ListAuthzGrantTemplates(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, r.ID, entity(pq.AuthzGrantTemplateMutation(pq.Create, erru.Must(pq.AuthzGrantTemplateEntity(r)))))
	}
	for _, r := range erru.Must(q.ListAuthzGrants(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, r.ID, entity(pq.AuthzGrantMutation(pq.Create, r.ID, erru.Must(pq.AuthzGrantEntity(r)))))
	}
	for _, r := range erru.Must(q.ListAllAgentSessions(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, r.ID, entity(pq.AgentSessionMutation(pq.Create, r.ID, r.Entity())))
	}
	for _, r := range erru.Must(q.ListAllUserSessions(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, r.ID, entity(pq.UserSessionMutation(pq.Create, r.ID, r.Entity())))
	}
	for _, r := range erru.Must(q.ListNixStoreResetRows(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET, r.ID, entity(pq.NixStoreResetMutation(pq.Create, r.ID, r.Entity())))
	}
	for _, k := range erru.Must(q.ListSecretKeyslots(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, k.ID, entity(pq.SecretKeyslotMutation(pq.Create, k)))
	}
	for _, r := range erru.Must(q.ListRootKeys(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY, r.Key.ID, entity(pq.RootKeyMutation(pq.Create, r.Key.ID, r.Key)))
	}
	for _, r := range erru.Must(q.ListAgentSessionInvites(ctx)) {
		put(apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE, r.Invite.ID, entity(pq.AgentSessionInviteMutation(pq.Create, r.Invite.ID, r.Invite)))
	}
	for _, kind := range pq.ChunkKinds {
		for _, r := range erru.Must(q.ListChunks(ctx, kind)) {
			put(kind, r.ID, entity(pq.ChunkMutation(pq.Create, r)))
		}
	}
	if r, err := q.GetSystemConfig(ctx); err == nil {
		put(apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, pq.SystemConfigEntityID, entity(pq.SystemConfigMutation(pq.Create, erru.Must(apigen.DecodeSystemConfig(r.ConfigBlob)))))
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

func createNetworkPolicyForTest(s *Engine, author apigen.Author) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, Write(s, author, func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
		if err != nil {
			return err
		}
		policy := apigen.NetworkPolicy{Action: apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW, Source: spacePeer(1), Destination: spacePeer(1)}
		b.Apply(ctx, pq.NetworkPolicyMutation(pq.Create, id, policy))
		return nil
	}))
	return id
}

func deleteNetworkPolicyForTest(s *Engine, id uint64) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetNetworkPolicy(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, id))
		return nil
	}))
}

func createSpaceDomainPolicyForTest(s *Engine, name string, author apigen.Author) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, Write(s, author, func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY)
		if err != nil {
			return err
		}
		policy := domainpolicy.Default()
		policy.Name = name
		b.Apply(ctx, pq.SpaceDomainPolicyMutation(pq.Create, id, policy))
		return nil
	}))
	return id
}

func createNodeAccessPolicyForTest(s *Engine, name string, author apigen.Author) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, Write(s, author, func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY)
		if err != nil {
			return err
		}
		policy := nodeaccess.Builtins()[0]
		policy.Name, policy.Builtin = name, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_NONE
		b.Apply(ctx, pq.NodeAccessPolicyMutation(pq.Create, id, policy))
		return nil
	}))
	return id
}

func deleteNodeAccessPolicyForTest(s *Engine, id uint64) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetNodeAccessPolicy(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, id))
		return nil
	}))
}

func writeAcmeAttemptForTest(s *Engine, id uint64, hostname string, attemptState apigen.AcmeIssuanceState) uint64 {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		kind := pq.Update
		if id == 0 {
			var err error
			id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT)
			if err != nil {
				return err
			}
			kind = pq.Create
		}
		attempt := apigen.AcmeIssuanceAttempt{Hostname: hostname, Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: attemptState}
		b.Apply(ctx, pq.AcmeIssuanceAttemptMutation(kind, id, attempt))
		return nil
	}))
	return id
}

func deleteAcmeAttemptForTest(s *Engine, id uint64) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, id))
		return nil
	}))
}

func deleteSpaceDomainPolicyForTest(s *Engine, id uint64) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetSpaceDomainPolicy(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, id))
		return nil
	}))
}

func createUserForTest(s *Engine, name string) uint64 {
	ctx := context.Background()
	var id uint64
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER)
		if err != nil {
			return err
		}
		b.Apply(ctx, pq.UserMutation(pq.Create, apigen.User{ID: id, Name: apigen.Some(name), Authentication: apigen.UserAuthentication{WebAuthnID: []byte{byte(id)}}, Status: apigen.UserStatus_USER_STATUS_ACTIVE}))
		return nil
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

func insertGrantTemplateForTest(t *testing.T, s *Engine, name string, author apigen.Author) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := Write(s, author, func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
		if err != nil {
			return err
		}
		record := apigen.AuthzGrantTemplate{ID: id, Name: name, Spec: apigen.AuthzGrantTemplateSpec{Rules: []apigen.AuthzTemplateRule{allowRule()}}}
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(pq.Create, record))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return id
}

func deleteGrantTemplateForTest(t *testing.T, s *Engine, id uint64) {
	t.Helper()
	ctx := context.Background()
	if err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetAuthzGrantTemplate(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, id))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

func insertNamedGrantForTest(t *testing.T, s *Engine, name string, author apigen.Author) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := Write(s, author, func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		record := apigen.AuthzGrant{
			Name:     apigen.Some(name),
			Disabled: true,
			Users:    apigen.AuthzUserSelector{AllUsersExcluding: apigen.Some(apigen.UserIdList{Values: []uint64{4}})},
			Grant:    apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: &apigen.AuthzRule{Effect: apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{}}}}}},
		}
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Create, id, record))
		return nil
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
func seedEquivalenceScenario(t *testing.T, s *Engine) equivalenceScenario {
	t.Helper()
	ctx := apigen.Context{}
	node := testNode(s, "primary")
	other := testNode(s, "secondary")
	setNodeObservedStatusForTest(s, node.Identifier, true, time.Now())
	setNodeObservedStatusForTest(s, other.Identifier, false, time.Now())
	setNodeObservedStatusForTest(s, node.Identifier, true, time.Now())
	running := func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING, 42)
	}
	stopped := func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
	}
	pinned := mustCreateDeploymentForNodeRunning(s, ctx, 1, "pinned", node.ID, true, testSpecWithVersion("v1"))
	oldRun := createInstanceForTest(s, pinned.Deployment.ID, pinned.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, oldRun.ID, running)
	mustSetDeploymentWorkloadState(s, ctx, pinned.Deployment.ID, "v2", true)
	newRun := createInstanceForTest(s, pinned.Deployment.ID, pinned.Version()+1, other.ID, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, newRun.ID, running)
	writeInstanceStatusForTest(s, newRun.ID, running)
	retainedFinal := createInstanceForTest(s, pinned.Deployment.ID, pinned.Version()+1, node.ID, 2, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, retainedFinal.ID, stopped)
	setInstanceState(s, retainedFinal.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	superseded := createInstanceForTest(s, pinned.Deployment.ID, pinned.Version()+1, node.ID, 3, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, superseded.ID, stopped)
	setInstanceState(s, superseded.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	replacement := createInstanceForTest(s, pinned.Deployment.ID, pinned.Version()+1, node.ID, 3, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, replacement.ID, running)

	released := mustCreateDeploymentForNodeRunning(s, ctx, 1, "released", node.ID, true, testSpecWithVersion("v1"))
	releasedRun := createInstanceForTest(s, released.Deployment.ID, released.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, releasedRun.ID, running)
	deleteDeployment(s, ctx, released.Deployment.ID)
	writeInstanceStatusForTest(s, releasedRun.ID, stopped)
	setInstanceState(s, releasedRun.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)

	draining := mustCreateDeploymentForNodeRunning(s, ctx, 1, "draining", other.ID, true, testSpecWithVersion("v1"))
	drainingRun := createInstanceForTest(s, draining.Deployment.ID, draining.Version(), other.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, drainingRun.ID, running)
	deleteDeployment(s, ctx, draining.Deployment.ID)
	setInstanceState(s, drainingRun.ID, apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING)

	empty := mustCreateDeploymentForNodeRunning(s, ctx, 1, "empty", node.ID, false, testSpecWithVersion("v1"))
	updateDeploymentSpec(s, ctx, empty.Deployment.ID, testSpecWithVersion("v2"))
	deleteDeployment(s, ctx, empty.Deployment.ID)

	kept := createSecretForTest(s, "kept")
	appendSecretVersionForTest(s, kept, []byte{9})
	carrySecretForTest(s, kept, "kept-renamed", pq.Update)
	gone := createSecretForTest(s, "gone")
	carrySecretForTest(s, gone, "gone", pq.Delete)
	plainValue := createPlainValueForTest(s, "config", "one")
	writePlainValueForTest(s, plainValue, pq.Update, "two")
	renamePlainValueForTest(s, plainValue, "config-renamed")
	writePlainValueForTest(s, plainValue, pq.Update, "three")
	deletedPlainValue := createPlainValueForTest(s, "deleted", "one")
	writePlainValueForTest(s, deletedPlainValue, pq.Delete, "")
	folder := createVaultDirectoryForTest(s, 1, 0, "folder", apigen.UserAuthor(1))
	deleteVaultDirectoryForTest(s, createVaultDirectoryForTest(s, 1, folder.ID, "gone", apigen.UserAuthor(1)).ID)
	asset := setAssetByKeyForTest(s, "asset", []byte("value"))
	setAssetByKeyForTest(s, "asset", []byte("value two"))
	deleted := setAssetByKeyForTest(s, "deleted", []byte("value"))
	deleteAssetForTest(s, deleted.AssetID)
	if asset.AssetID == deleted.AssetID {
		t.Fatal("asset ids collided")
	}
	createNetworkPolicyForTest(s, apigen.UserAuthor(1))
	deleteNetworkPolicyForTest(s, createNetworkPolicyForTest(s, apigen.UserAuthor(2)))
	createSpaceDomainPolicyForTest(s, "kept", apigen.UserAuthor(1))
	deleteSpaceDomainPolicyForTest(s, createSpaceDomainPolicyForTest(s, "gone", apigen.UserAuthor(2)))
	createNodeAccessPolicyForTest(s, "kept", apigen.UserAuthor(1))
	deleteNodeAccessPolicyForTest(s, createNodeAccessPolicyForTest(s, "gone", apigen.UserAuthor(2)))
	writeAcmeAttemptForTest(s, writeAcmeAttemptForTest(s, 0, "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED), "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED)
	writeAcmeAttemptForTest(s, 0, "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED)
	deleteAcmeAttemptForTest(s, writeAcmeAttemptForTest(s, 0, "gone.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED))
	createSpaceForTest(s, "kept")
	deleteSpaceForTest(s, createSpaceForTest(s, "gone").ID)
	createUserForTest(s, "alice")
	createUserForTest(s, "bob")
	dir := createAssetDirectoryForTest(s, 1, 0, "dir", apigen.UserAuthor(1))
	deleteAssetDirectoryForTest(s, createAssetDirectoryForTest(s, 1, dir.ID, "gone", apigen.UserAuthor(1)).ID)
	insertGrantForTest(t, s, 7, apigen.UserAuthor(3), 123)
	deleteGrantForTest(t, s, insertGrantForTest(t, s, 8, apigen.UserAuthor(3), 124))
	insertGrantTemplateForTest(t, s, "kept", apigen.UserAuthor(3))
	deleteGrantTemplateForTest(t, s, insertGrantTemplateForTest(t, s, "gone", apigen.UserAuthor(3)))
	insertNamedGrantForTest(t, s, "kept", apigen.UserAuthor(3))
	deleteGrantForTest(t, s, insertNamedGrantForTest(t, s, "gone", apigen.UserAuthor(3)))
	seedLatestOnlyHistory(t, s)
	return equivalenceScenario{pinned: pinned, released: released, draining: draining, empty: empty}
}

func TestFullRangeFoldMatchesLiveTables(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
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
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	scenario := seedEquivalenceScenario(t, s)
	full := fullFold(t, s.q)
	want := viewStateOf(full)
	if len(want[apigen.CoreEntityType_CORE_ENTITY_INSTANCE]) >= len(full[apigen.CoreEntityType_CORE_ENTITY_INSTANCE]) {
		t.Fatal("scenario left nothing outside the view state")
	}
	assertFoldEqual(t, "snapshot", snapshotFold(t, s.q), full)
	assertFoldEqual(t, "view state", viewFold(t, s.q), want)
	assertSnapshotMatchesRebuild(t, s.q)
	deployment := apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	if got := viewEntries(t, s.q, deployment, scenario.pinned.Deployment.ID); len(got) != 2 || got[0].Metadata.Authorship.Version != 1 || got[1].Metadata.Authorship.Version != 2 || got[0].Deleted || got[1].Deleted {
		t.Fatalf("snapshot holds %+v for the pinned deployment, want the pinned and the newest version", got)
	}
	if got := viewEntries(t, s.q, deployment, scenario.released.Deployment.ID); len(got) != 0 {
		t.Fatalf("snapshot holds %d entries of the released deployment", len(got))
	}
	if got := viewEntries(t, s.q, deployment, scenario.draining.Deployment.ID); len(got) != 2 || got[0].Deleted || got[0].Metadata.Authorship.Version != 1 || !got[1].Deleted || got[1].Metadata.Authorship.Version != 2 {
		t.Fatalf("snapshot holds %+v for the draining deployment, want the pinned version and the version that deletes it", got)
	}
	if got := viewEntries(t, s.q, deployment, scenario.empty.Deployment.ID); len(got) != 0 {
		t.Fatalf("snapshot holds %d entries of the deleted empty deployment", len(got))
	}
}

func TestPublishedBlocksMatchReplayedEvents(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	ctx := context.Background()
	before := erru.Must(s.q.LastBlockSeq(ctx))
	sub, unsub := subscribePublished(s)
	defer unsub()
	seedEquivalenceScenario(t, s)
	after := erru.Must(s.q.LastBlockSeq(ctx))
	replay := fullFold(t, s.q)
	published := foldState{}
	foldInto(published, erru.Must(s.q.Blocks(ctx, 0, before))...)
	next := before + 1
	for next <= after {
		select {
		case block := <-sub:
			if block.BlockSeq != next {
				t.Fatalf("published block %d, want %d", block.BlockSeq, next)
			}
			assertBlockReplays(t, s, block)
			foldInto(published, block.Block)
			next++
		case <-time.After(3 * time.Second):
			t.Fatalf("block %d was not published", next)
		}
	}
	select {
	case block := <-sub:
		t.Fatalf("unexpected block after the last write: %+v", block.Block)
	default:
	}
	assertFoldEqual(t, "published stream", published, replay)
}

func createAgentSessionForTest(t *testing.T, s *Engine, sessionID string, userID uint64) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION)
		if err != nil {
			return err
		}
		doc := &apigen.AgentSession{SessionID: sessionID, UserID: userID, Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING, RequestingAddress: "10.0.0.1", ApprovalCode: apigen.Some("1234")}
		b.Apply(ctx, pq.AgentSessionMutation(pq.Create, id, doc))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return id
}

func approveAgentSessionForTest(t *testing.T, s *Engine, sessionID string) {
	t.Helper()
	ctx := context.Background()
	approver := apigen.UserAuthor(erru.Must(s.q.GetAgentSession(ctx, sessionID)).UserID)
	if err := Write(s, approver, func(q *pq.Queries, b *Block) error {
		row, err := q.GetAgentSession(ctx, sessionID)
		if err != nil {
			return err
		}
		row.Status, row.ApprovedAt, row.TokenHash, row.TokenPrefix, row.ExpiresAt = int64(apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED), 1_700_000_100, []byte{9, 9}, "a_abcd", 1_700_100_000
		b.Apply(ctx, pq.AgentSessionMutation(pq.Update, row.ID, row.Entity()))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

func createUserSessionForTest(t *testing.T, s *Engine, sessionID string, userID uint64, revoked bool) uint64 {
	t.Helper()
	ctx := context.Background()
	var id uint64
	if err := Write(s, apigen.UserAuthor(userID), func(q *pq.Queries, b *Block) error {
		var err error
		id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION)
		if err != nil {
			return err
		}
		doc := &apigen.UserSession{SessionID: sessionID, UserID: userID, ExpiresAt: time.Unix(1_700_200_000, 0), TokenHash: apigen.Some([]byte{1, 2}), UserAgent: "test"}
		b.Apply(ctx, pq.UserSessionMutation(pq.Create, id, doc))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if revoked {
		if err := Write(s, apigen.UserAuthor(userID), func(q *pq.Queries, b *Block) error {
			row, err := q.GetUserSession(ctx, sessionID)
			if err != nil {
				return err
			}
			row.RevokedAt = 1_700_000_500
			b.Apply(ctx, pq.UserSessionMutation(pq.Update, row.ID, row.Entity()))
			return nil
		}); err != nil {
			t.Fatal(err)
		}
	}
	return id
}

func requestNixStoreResetForTest(t *testing.T, s *Engine, repo string, requestedAt int64) {
	t.Helper()
	ctx := context.Background()
	if err := writeAtForTest(s, requestedAt, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		kind := pq.Update
		var id uint64
		switch previous, err := q.GetNixStoreReset(ctx, repo); {
		case errors.Is(err, sql.ErrNoRows):
			kind = pq.Create
			if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET); err != nil {
				return err
			}
		case err != nil:
			return err
		default:
			id = previous.ID
		}
		b.Apply(ctx, pq.NixStoreResetMutation(kind, id, &apigen.NixStoreReset{Repo: repo}))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

func machineKeyslot(nodeID uint64) apigen.KeyslotWrapping {
	return apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{MachineKey: &apigen.MachineKey{NodeID: nodeID}}}
}

func formerRootKeyKeyslot() apigen.KeyslotWrapping {
	return apigen.KeyslotWrapping{Value: apigen.KeyslotWrappingValueOneof{FormerRootKey: &apigen.FormerRootKey{KdfSalt: []byte{3}}}}
}

func sameKeyslotWrapping(a, b apigen.KeyslotWrapping) bool {
	switch {
	case a.Value.MachineKey != nil && b.Value.MachineKey != nil:
		return a.Value.MachineKey.NodeID == b.Value.MachineKey.NodeID
	case a.Value.FormerRootKey != nil && b.Value.FormerRootKey != nil:
		return true
	}
	return false
}

func writeKeyslotForTest(t *testing.T, s *Engine, wrapping apigen.KeyslotWrapping, smkVersion uint32) {
	t.Helper()
	ctx := context.Background()
	if err := Write(s, apigen.UserAuthor(7), func(q *pq.Queries, b *Block) error {
		slot := apigen.SecretKeyslot{SmkVersion: smkVersion, WrappedSmk: []byte{byte(smkVersion)}, Nonce: []byte{2}, Wrapping: wrapping}
		kind := pq.Create
		for _, k := range erru.Must(q.ListSecretKeyslots(ctx)) {
			if sameKeyslotWrapping(k.Wrapping, wrapping) {
				kind, slot.ID = pq.Update, k.ID
			}
		}
		if slot.ID == 0 {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT)
			if err != nil {
				return err
			}
			slot.ID = id
		}
		b.Apply(ctx, pq.SecretKeyslotMutation(kind, slot))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

func rotateRootKeyForTest(t *testing.T, s *Engine, smkVersion uint32) {
	t.Helper()
	ctx := context.Background()
	if err := Write(s, apigen.UserAuthor(7), func(q *pq.Queries, b *Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY)
		if err != nil {
			return err
		}
		ms := []pq.Mutation{pq.RootKeyMutation(pq.Create, id, apigen.RootKey{SmkVersion: smkVersion, WrappedSmk: []byte{byte(smkVersion)}, Nonce: []byte{2}, KdfSalt: []byte{3}})}
		for _, r := range erru.Must(q.ListRootKeys(ctx)) {
			if !r.Key.RevokedAt.Present {
				r.Key.RevokedAt = apigen.Some(b.Now())
				ms = append(ms, pq.RootKeyMutation(pq.Update, r.Key.ID, r.Key))
			}
		}
		b.Apply(ctx, ms...)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

func deleteKeyslotsForTest(t *testing.T, s *Engine, nodeID uint64) {
	t.Helper()
	ctx := context.Background()
	if err := Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		deletes, err := q.NodeSecretKeyslotDeletes(ctx, nodeID)
		if err != nil {
			return err
		}
		b.Apply(ctx, deletes...)
		return nil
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
		NetworkUlaPrefix: []byte{0xfd, 1, 2, 3, 4, 5},
		Settings: apigen.ClusterSettings{
			HttpWeb:  apigen.HttpWebSettings{Enabled: boolSetting(true), Listen: stringSetting(":8080")},
			HttpsWeb: apigen.HttpsWebSettings{Enabled: boolSetting(false), Listen: stringSetting(":8443"), TlsSelfManaged: boolSetting(true), AcmeHosts: stringSetting(""), AcmeEmail: stringSetting(hash)},
			Cluster:  apigen.ClusterListenSettings{Listen: stringSetting(":7443")},
			Backup: apigen.BackupSettings{Enabled: boolSetting(false), S3AccessKeyID: stringSetting(""), S3Bucket: stringSetting(""), S3Path: stringSetting(""),
				S3Region: stringSetting(""), S3Endpoint: stringSetting("")},
			LargeAssets: apigen.LargeAssetsSettings{UseSeparateS3: boolSetting(false), S3AccessKeyID: stringSetting(""), S3Bucket: stringSetting(""), S3Path: stringSetting(""),
				S3Region: stringSetting(""), S3Endpoint: stringSetting(""), KeepLocalCopy: boolSetting(true)},
			Auth:    apigen.AuthSettings{PasswordLoginEnabled: boolSetting(false), RequirePasskey: boolSetting(false)},
			Archive: apigen.ArchiveSettings{Enabled: boolSetting(false), S3Path: stringSetting("")},
		},
	}
}

func writeSystemConfigForTest(t *testing.T, s *Engine, hash string) {
	t.Helper()
	ctx := context.Background()
	if err := Write(s, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		kind := pq.Update
		if _, err := q.GetSystemConfig(ctx); errors.Is(err, sql.ErrNoRows) {
			kind = pq.Create
		} else if err != nil {
			return err
		}
		b.Apply(ctx, pq.SystemConfigMutation(kind, testSystemConfig(hash)))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

// writeAgentInvitesForTest writes two agent session invites of the user:
// one that counts a request and is revoked, and one that is deleted again.
func writeAgentInvitesForTest(t *testing.T, s *Engine, userID uint64) {
	t.Helper()
	ctx := context.Background()
	var kept, removed uint64
	create := func(id *uint64) WriteOperation {
		return func(q *pq.Queries, b *Block) {
			*id = erru.Must(q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE))
			b.Apply(ctx, pq.AgentSessionInviteMutation(pq.Create, *id, apigen.AgentSessionInvite{
				Label: "laptop", UserID: userID, TokenHash: apigen.Some([]byte{byte(*id)}), MaxUses: apigen.Some(uint32(3)), ExpiresAt: time.Unix(1_900_000_000, 0),
			}))
		}
	}
	<-s.QueueOperation(s.Self(), create(&kept))
	<-s.QueueOperation(s.Self(), create(&removed))
	<-s.QueueOperation(s.Self(), func(q *pq.Queries, b *Block) {
		row := erru.Must(q.GetAgentSessionInvite(ctx, kept))
		row.Invite.Uses, row.Invite.RevokedAt = 1, apigen.Some(time.Unix(1_800_000_000, 0))
		b.Apply(ctx, pq.AgentSessionInviteMutation(pq.Update, kept, row.Invite), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE, removed))
	})
}

// seedLatestOnlyHistory writes creates and updates of the session, agent
// session invite, reset, keyslot, root key, and settings types, with one
// keyslot and one invite removed again.
func seedLatestOnlyHistory(t *testing.T, s *Engine) {
	t.Helper()
	createAgentSessionForTest(t, s, "agent-pending", 1)
	createAgentSessionForTest(t, s, "agent-approved", 1)
	approveAgentSessionForTest(t, s, "agent-approved")
	writeAgentInvitesForTest(t, s, 1)
	createUserSessionForTest(t, s, "user-live", 1, false)
	createUserSessionForTest(t, s, "user-revoked", 2, true)
	requestNixStoreResetForTest(t, s, "github.com/acme/app", 1_000)
	requestNixStoreResetForTest(t, s, "github.com/acme/app", 2_000)
	requestNixStoreResetForTest(t, s, "github.com/acme/lib", 3_000)
	writeKeyslotForTest(t, s, machineKeyslot(1), 1)
	writeKeyslotForTest(t, s, machineKeyslot(2), 1)
	writeKeyslotForTest(t, s, formerRootKeyKeyslot(), 1)
	writeKeyslotForTest(t, s, formerRootKeyKeyslot(), 2)
	deleteKeyslotsForTest(t, s, 2)
	rotateRootKeyForTest(t, s, 1)
	rotateRootKeyForTest(t, s, 2)
	writeSystemConfigForTest(t, s, "one")
	writeSystemConfigForTest(t, s, "two")
	seedChunkHistory(t, s)
}

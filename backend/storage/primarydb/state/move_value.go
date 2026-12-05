package state

import (
	"bytes"
	"cmp"
	"context"
	"database/sql"
	"errors"
	"net/http"
	"slices"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var MovePinsOldVersionErr = apigen.NewApiErr("A deployment pins a version that is not the current one. Roll it to the current version and repeat the move", "move_pins_old_version", http.StatusConflict)
var MoveSpaceNotFoundErr = apigen.NewApiErr("The destination space does not exist", "move_space_not_found", http.StatusNotFound)
var MoveSameSpaceErr = apigen.NewApiErr("The destination is the space the object is in", "move_same_space", http.StatusBadRequest)

// MoveReferencesOutsideSpaceErr refuses a move a referrer cannot follow: a
// deployment references an object of its own space or of the global space.
var MoveReferencesOutsideSpaceErr = apigen.NewApiErr("The object is referenced from outside the destination space", "move_references_outside_space", http.StatusBadRequest)

// MoveReferencedBySettingsErr refuses the move of a value a cluster setting
// names: a setting names a value of the global space.
var MoveReferencedBySettingsErr = apigen.NewApiErr("A value named by a cluster setting cannot leave the global space", "move_referenced_by_settings", http.StatusConflict)

// MoveMalformedErr refuses a write of a move group whose mutations are not
// those of a move.
var MoveMalformedErr = apigen.NewApiErr("The mutations are not those of a move: the clone first, the update of each deployment or network policy that names its source, and the delete of the source last", "move_malformed", http.StatusBadRequest)

// MoveMutationsDifferErr refuses a write of a move whose mutations are not
// the ones the move makes.
var MoveMutationsDifferErr = apigen.NewApiErr("The mutations of the write are not the move it states", "move_mutations_differ", http.StatusBadRequest)

// Stated is a move as its caller stated it in a write: the clone, the update
// of each referrer and the delete of the source. The move derives the same
// mutations from the state, and the write is the move when they are equal.
type Stated struct {
	Mutations []apigen.Mutation
	// Resolve gives an entity the caller stated the id of the clone: in the
	// clone itself, and wherever a referrer names the placeholder of the
	// clone.
	Resolve func(e *apigen.CoreEntity, cloneID uint64)
}

type statedKey struct {
	t  apigen.CoreEntityType
	id uint64
}

// Check compares the mutations the caller stated with made, the mutations
// of the move. The clone states no id, so it is held under id 0.
func (s *Stated) Check(ctx context.Context, q *pq.Queries, cloneID uint64, made []pq.Mutation) error {
	if len(s.Mutations) != len(made) {
		return MoveMutationsDifferErr
	}
	stated := make(map[statedKey]*apigen.Mutation, len(s.Mutations))
	for i := range s.Mutations {
		m := &s.Mutations[i]
		stated[statedKey{m.Type(), m.EntityID()}] = m
	}
	for i := range made {
		m := &made[i]
		key, version := statedKey{m.Type, m.ID}, uint32(1)
		if m.Kind == pq.Clone {
			key.id = 0
		} else {
			md, err := q.MetadataOf(ctx, m.Type, m.ID)
			if err != nil {
				return err
			}
			version = md.Authorship.Version + 1
		}
		got := stated[key]
		if got == nil || got.Kind() != m.Kind || got.Header.SourceID != m.Source {
			return MoveMutationsDifferErr
		}
		if got.Header.Version != version {
			return ErrVersion
		}
		entity := got.Entity()
		if m.Kind == pq.Delete {
			if entity != nil {
				return MoveMutationsDifferErr
			}
			continue
		}
		if entity == nil {
			return MoveMutationsDifferErr
		}
		resolved, err := apigen.DecodeCoreEntity(entity.EncodeUnchecked())
		if err != nil {
			return MoveMutationsDifferErr
		}
		s.Resolve(resolved, cloneID)
		if !bytes.Equal(resolved.EncodeUnchecked(), m.Entity.EncodeUnchecked()) {
			return MoveMutationsDifferErr
		}
	}
	return nil
}

type MovePlan struct {
	CloneID uint64
	Clone   pq.Mutation
	// Applied is the mutations of the move as the log holds them.
	Applied     []apigen.Applied
	Written     apigen.WriteMetadata
	Deployments []apigen.DeploymentExpectedBlockSeq
	Policies    []apigen.NetworkPolicyExpectedBlockSeq
	Refusals    []Refusal
}

type StagedClone struct {
	Type    apigen.CoreEntityType
	ID      uint64
	SpaceID uint64
	Key     string
}

func DeploymentRefs(records []*apigen.DeploymentRecord) []apigen.EntityRef {
	out := make([]apigen.EntityRef, 0, len(records))
	for _, record := range records {
		out = append(out, apigen.EntityRef{EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: record.Deployment.ID})
	}
	return out
}

func Referrers(records []*apigen.DeploymentRecord, t ReferenceType, id uint64) []*apigen.DeploymentRecord {
	var out []*apigen.DeploymentRecord
	for _, record := range records {
		if record.Deployment.ID == id && t == DeploymentReference || record.Deleted {
			continue
		}
		if References(&record.Deployment.Spec, t, id) {
			out = append(out, record)
		}
	}
	slices.SortFunc(out, func(a, b *apigen.DeploymentRecord) int { return cmp.Compare(a.Deployment.ID, b.Deployment.ID) })
	return out
}

func ExpectedSeqs(referrers []*apigen.DeploymentRecord) []apigen.DeploymentExpectedBlockSeq {
	out := make([]apigen.DeploymentExpectedBlockSeq, 0, len(referrers))
	for _, record := range referrers {
		out = append(out, apigen.DeploymentExpectedBlockSeq{DeploymentID: record.Deployment.ID, ExpectedBlockSeq: record.BlockSeq()})
	}
	return out
}

// CheckExpected compares the list a caller sent with the referrers the
// primary derived, both as id and block. It names every id that is listed
// twice or with a bad value, and every id that is missing from the list, is
// not a referrer, or has a write newer than the block the caller saw.
func CheckExpected(t apigen.CoreEntityType, actual, expected map[uint64]int64, listed []uint64, invalid, changed error) []Refusal {
	var bad, differ []apigen.EntityRef
	ref := func(id uint64) apigen.EntityRef { return apigen.EntityRef{EntityType: t, EntityID: id} }
	seen := make(map[uint64]struct{}, len(listed))
	for _, id := range listed {
		if _, duplicate := seen[id]; duplicate || id == 0 || expected[id] < 0 {
			bad = append(bad, ref(id))
			continue
		}
		seen[id] = struct{}{}
		if current, ok := actual[id]; !ok || (expected[id] != 0 && current > expected[id]) {
			differ = append(differ, ref(id))
		}
	}
	for id := range actual {
		if _, ok := seen[id]; !ok {
			differ = append(differ, ref(id))
		}
	}
	var out []Refusal
	if len(bad) > 0 {
		out = append(out, Refusal{Err: invalid, Entities: sortRefs(bad)})
	}
	if len(differ) > 0 {
		out = append(out, Refusal{Err: changed, Entities: sortRefs(differ)})
	}
	return out
}

func sortRefs(refs []apigen.EntityRef) []apigen.EntityRef {
	slices.SortFunc(refs, func(a, b apigen.EntityRef) int { return cmp.Compare(a.EntityID, b.EntityID) })
	return slices.CompactFunc(refs, func(a, b apigen.EntityRef) bool { return a.EntityID == b.EntityID })
}

func CheckExpectedDeployments(referrers []*apigen.DeploymentRecord, expected []apigen.DeploymentExpectedBlockSeq) []Refusal {
	actual := make(map[uint64]int64, len(referrers))
	for _, record := range referrers {
		actual[record.Deployment.ID] = record.BlockSeq()
	}
	want := make(map[uint64]int64, len(expected))
	listed := make([]uint64, 0, len(expected))
	for _, item := range expected {
		listed = append(listed, item.DeploymentID)
		if _, dup := want[item.DeploymentID]; !dup {
			want[item.DeploymentID] = item.ExpectedBlockSeq
		}
	}
	return CheckExpected(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, actual, want, listed, ErrInvalidReferencingDeployments, ErrReferencingDeploymentsChanged)
}

// RewriteReferrer is the next version of a referrer, with every reference to
// from changed to name to, as a record that is not written yet: it states the
// version the write will make and no acceptance.
func RewriteReferrer(prev *apigen.DeploymentRecord, t ReferenceType, from uint64, to ReferenceTarget) (*apigen.DeploymentRecord, error) {
	def, err := apigen.DecodeDeployment(prev.Deployment.Encode())
	if err != nil {
		return nil, err
	}
	def.DropRemovedFields()
	RewriteReferences(&def.Spec, t, from, to)
	next, _ := pq.BuildDeploymentUpdate(prev, def)
	return &apigen.DeploymentRecord{Deployment: *next, Metadata: apigen.WriteMetadata{
		Authorship:  apigen.WriteAuthorship{Version: prev.Version() + 1},
		CreatedTime: prev.Metadata.CreatedTime,
	}}, nil
}

type ValueMove struct {
	Type      ReferenceType
	SourceID  uint64
	DestSpace uint64
	// Expected is the referrers the caller listed, each with the block it
	// saw it at, or 0 for any block.
	Expected []apigen.DeploymentExpectedBlockSeq
	Preview  bool
	Author   apigen.Author
	// Stated is the move as a write stated it. It is nil for a move the
	// primary derives from a request of its own.
	Stated *Stated
}

type ValueSource struct {
	SpaceID  uint64
	Version  uint32
	Key      string
	Refusals []Refusal
	Clone    func(cloneID uint64) (pq.Mutation, error)
}

// MoveValue moves a secret to another space as a write of its own. The
// source reads the secret under the lock and makes the clone, which the
// caller seals. A preview runs the same steps and writes nothing.
func (s *Engine) MoveValue(m ValueMove, source func(ctx context.Context, q *pq.Queries) (*ValueSource, error)) (*MovePlan, error) {
	var plan *MovePlan
	err := Write(s, m.Author, func(q *pq.Queries, b *Block) error {
		var err error
		plan, err = s.moveValue(context.Background(), q, b, m, source)
		return err
	})
	if err != nil {
		return nil, asRefusal(err)
	}
	return plan, nil
}

// moveValue moves a secret, a plain value or an asset to another space in
// one event: the clone, the rewritten pins and the delete of the source. It
// runs under the lock. A preview runs the same steps and stops before the
// apply. The id of the clone is read and not taken, so a preview and a
// refusal write nothing and take no id.
func (s *Engine) moveValue(ctx context.Context, q *pq.Queries, b *Block, m ValueMove, source func(ctx context.Context, q *pq.Queries) (*ValueSource, error)) (*MovePlan, error) {
	plan := &MovePlan{}
	entityType := m.Type.EntityType()
	v := &View{ctx: ctx, q: q, e: s, trees: s.trees, changes: map[laws.Holder]*Change{}}
	access, err := s.accessOf(v, m.Author)
	if err != nil {
		return nil, err
	}
	src, err := source(ctx, q)
	if err != nil {
		return nil, err
	}
	if !access.Can(view, m.Type.kind(), src.SpaceID, m.SourceID) {
		return nil, m.Type.notFound()
	}
	records, err := q.ListActiveDeployments(ctx)
	if err != nil {
		return nil, err
	}
	referrers := Referrers(records, m.Type, m.SourceID)
	plan.Deployments = ExpectedSeqs(referrers)
	plan.Refusals = moveAccessRefusals(access, moved{kind: m.Type.kind(), id: m.SourceID, spaceID: src.SpaceID, destSpace: m.DestSpace}, referrers, nil)
	if src.SpaceID == m.DestSpace {
		plan.Refusals = append(plan.Refusals, Refusal{Err: MoveSameSpaceErr})
	}
	plan.Refusals = append(plan.Refusals, src.Refusals...)
	if !m.Preview {
		plan.Refusals = append(plan.Refusals, CheckExpectedDeployments(referrers, m.Expected)...)
	}
	var pinned []*apigen.DeploymentRecord
	for _, record := range referrers {
		if PinsOtherVersion(&record.Deployment.Spec, m.Type, m.SourceID, src.Version) {
			pinned = append(pinned, record)
		}
	}
	if len(pinned) > 0 {
		plan.Refusals = append(plan.Refusals, Refusal{Err: MovePinsOldVersionErr, Entities: DeploymentRefs(pinned)})
	}
	cloneID, err := q.PeekEntityID(ctx, entityType)
	if err != nil {
		return nil, err
	}
	plan.CloneID = cloneID
	rewritten := make([]*apigen.DeploymentRecord, 0, len(referrers))
	for _, prev := range referrers {
		record, err := RewriteReferrer(prev, m.Type, m.SourceID, ReferenceTarget{ID: cloneID, Version: 1})
		if err != nil {
			return nil, err
		}
		rewritten = append(rewritten, record)
	}
	if fields := v.settingsNaming(m.Type, m.SourceID); len(fields) > 0 {
		e := MoveReferencedBySettingsErr
		e.DisplayErr += ": " + strings.Join(fields, "; ")
		plan.Refusals = append(plan.Refusals, Refusal{Err: e})
	}
	refusals, err := v.validateRewrittenReferrers(StagedClone{Type: entityType, ID: cloneID, SpaceID: m.DestSpace, Key: src.Key}, rewritten)
	if err != nil {
		return nil, err
	}
	plan.Refusals = append(plan.Refusals, refusals...)
	if m.Preview {
		return plan, nil
	}
	if len(plan.Refusals) > 0 {
		return nil, &OperationError{Refusals: plan.Refusals}
	}
	clone, err := src.Clone(cloneID)
	if err != nil {
		return nil, err
	}
	plan.Clone = clone
	ms := []pq.Mutation{pq.CloneMutation(clone, m.SourceID)}
	for _, record := range rewritten {
		ms = append(ms, pq.DeploymentMutation(pq.Update, &record.Deployment))
	}
	ms = append(ms, pq.DeleteMutation(entityType, m.SourceID))
	if m.Stated != nil {
		if err := m.Stated.Check(ctx, q, cloneID, ms); err != nil {
			return nil, err
		}
	}
	plan.Applied = b.Apply(ctx, ms...)
	plan.Written = plan.Applied[0].Metadata
	return plan, nil
}

// settingsNaming is the fields of the cluster settings that name the value.
func (v *View) settingsNaming(t ReferenceType, id uint64) []string {
	config := v.Entity(systemConfigT, pq.SystemConfigEntityID)
	if config == nil {
		return nil
	}
	settings := &config.Value.SystemConfig.Settings
	var out []string
	add := func(field string) {
		if label := "cluster settings (" + field + ")"; !slices.Contains(out, label) {
			out = append(out, label)
		}
	}
	switch t {
	case SecretReference:
		for _, ref := range settings.SecretRefs() {
			if ref.Ref.Present && ref.Ref.Value.Valid() && ref.Ref.Value.SecretID == id {
				add(ref.Field)
			}
		}
	case PlainValueReference:
		for _, ref := range settings.PlainValueRefs() {
			if ref.Ref != nil && ref.Ref.Valid() && ref.Ref.PlainValueID == id {
				add(ref.Field)
			}
		}
	}
	return out
}

func userSpace(spaceID uint64) uint64 {
	if spaceID == 0 {
		return laws.DefaultSpaceID
	}
	return spaceID
}

func directoryRef(id uint64) apigen.Maybe[uint64] {
	if id == 0 {
		return apigen.Maybe[uint64]{}
	}
	return apigen.Some(id)
}

// plainValueSource reads the plain value a move names and makes its clone
// in a directory of the destination space.
func plainValueSource(id, destSpace, directoryID uint64) func(ctx context.Context, q *pq.Queries) (*ValueSource, error) {
	return func(ctx context.Context, q *pq.Queries) (*ValueSource, error) {
		row, err := q.GetPlainValueRowByID(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, laws.ErrValueNotFound
		}
		if err != nil {
			return nil, err
		}
		version, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
		if err != nil {
			return nil, err
		}
		refusals, err := DestinationRefusals(ctx, q, destSpace, directoryID, row.Key)
		if err != nil {
			return nil, err
		}
		return &ValueSource{SpaceID: row.SpaceID, Version: version.ValueVersion, Key: row.Key, Refusals: refusals, Clone: func(cloneID uint64) (pq.Mutation, error) {
			clone := pq.PlainValueEntity(row, version)
			clone.Fs.DirectoryID, clone.SpaceID = directoryRef(directoryID), destSpace
			return pq.PlainValueMutation(pq.Create, cloneID, clone), nil
		}}, nil
	}
}

// assetSource reads the asset a move names and makes its clone in a
// directory of the destination space. The clone names the content of the
// source, which the store of this machine must hold.
func assetSource(id, destSpace, directoryID uint64) func(ctx context.Context, q *pq.Queries) (*ValueSource, error) {
	return func(ctx context.Context, q *pq.Queries) (*ValueSource, error) {
		row, err := q.GetAssetRowByID(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, laws.ErrAssetNotFound
		}
		if err != nil {
			return nil, err
		}
		version, err := q.GetAssetVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
		if err != nil {
			return nil, err
		}
		src := &ValueSource{SpaceID: row.SpaceID, Version: version.ValueVersion, Key: row.Key}
		refuse := func(err error) { src.Refusals = append(src.Refusals, Refusal{Err: err}) }
		if _, err := q.GetSpace(ctx, destSpace); errors.Is(err, sql.ErrNoRows) {
			refuse(MoveSpaceNotFoundErr)
		} else if err != nil {
			return nil, err
		}
		if directoryID != 0 {
			dir, err := q.GetAssetDirectoryByID(ctx, directoryID)
			if err != nil && !errors.Is(err, sql.ErrNoRows) {
				return nil, err
			}
			if err != nil || dir.SpaceID != destSpace {
				refuse(laws.ErrAssetDirectoryNotFound)
			}
		}
		taken, err := q.AssetKeyTaken(ctx, destSpace, directoryID, row.Key, 0, 0)
		if err != nil {
			return nil, err
		}
		if taken {
			refuse(laws.ErrAssetAlreadyExists)
		}
		stored, err := q.GetAssetStoreRowByID(ctx, version.StorageKey)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return nil, err
		}
		if err != nil || version.Sha256 == "" || stored.Sha256 != version.Sha256 {
			refuse(laws.ErrAssetContentMissing)
		}
		src.Clone = func(cloneID uint64) (pq.Mutation, error) {
			clone := pq.AssetEntity(row, version)
			clone.Fs.DirectoryID, clone.SpaceID = directoryRef(directoryID), destSpace
			return pq.AssetMutation(pq.Create, cloneID, clone), nil
		}
		return src, nil
	}
}

// valueMove is the pathway of the groups that move a plain value or an
// asset to another space as a clone under a new id.
func (s *Engine) valueMove(op Operation) (pathway, error) {
	t, reference := plainValueT, PlainValueReference
	if op.Group == apigen.OperationGroup_OPERATION_GROUP_ASSET_MOVE {
		t, reference = assetT, AssetReference
	}
	stated, err := readMove(t, op.Mutations)
	if err != nil {
		return nil, err
	}
	move := ValueMove{Type: reference, SourceID: stated.sourceID, Expected: stated.deployments, Author: op.Author, Stated: statedAs(op.Mutations, reference)}
	var source func(ctx context.Context, q *pq.Queries) (*ValueSource, error)
	if clone := stated.clone.Value.PlainValue; clone != nil {
		move.DestSpace = userSpace(clone.SpaceID)
		source = plainValueSource(stated.sourceID, move.DestSpace, clone.Fs.DirectoryID.Value)
	} else {
		clone := stated.clone.Value.Asset
		move.DestSpace = userSpace(clone.SpaceID)
		source = assetSource(stated.sourceID, move.DestSpace, clone.Fs.DirectoryID.Value)
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		plan, err := s.moveValue(ctx, q, b, move, source)
		if err != nil {
			return nil, err
		}
		return plan.Applied, nil
	}, nil
}

// MovePreview names the move a preview runs.
type MovePreview struct {
	Type        apigen.CoreEntityType
	ID          uint64
	SpaceID     uint64
	DirectoryID uint64
}

// PreviewMove answers what the move of a deployment, a plain value or an
// asset to another space would do now: the referrers it would rewrite and
// every refusal, those of the permissions of author among them. It runs the
// steps of the move under the lock and writes nothing.
func (s *Engine) PreviewMove(ctx context.Context, author apigen.Author, p MovePreview) (plan *MovePlan, err error) {
	s.View(func() {
		switch p.Type {
		case deploymentT:
			plan, err = s.moveDeployment(ctx, s.q, nil, author, MoveRequest{DeploymentID: p.ID, SpaceID: p.SpaceID, Preview: true})
		case plainValueT:
			dest := userSpace(p.SpaceID)
			plan, err = s.moveValue(ctx, s.q, nil, ValueMove{Type: PlainValueReference, SourceID: p.ID, DestSpace: dest, Preview: true, Author: author}, plainValueSource(p.ID, dest, p.DirectoryID))
		case assetT:
			dest := userSpace(p.SpaceID)
			plan, err = s.moveValue(ctx, s.q, nil, ValueMove{Type: AssetReference, SourceID: p.ID, DestSpace: dest, Preview: true, Author: author}, assetSource(p.ID, dest, p.DirectoryID))
		default:
			err = ErrNotWritable
		}
	})
	if err != nil {
		return nil, asRefusal(err)
	}
	return plan, nil
}

func DestinationRefusals(ctx context.Context, q *pq.Queries, spaceID, directoryID uint64, key string) ([]Refusal, error) {
	var out []Refusal
	if _, err := q.GetSpace(ctx, spaceID); errors.Is(err, sql.ErrNoRows) {
		return append(out, Refusal{Err: MoveSpaceNotFoundErr}), nil
	} else if err != nil {
		return nil, err
	}
	if directoryID != 0 {
		dir, err := q.GetVaultDirectoryByID(ctx, directoryID)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return nil, err
		}
		if err != nil || dir.SpaceID != spaceID {
			return append(out, Refusal{Err: laws.ErrVaultDirectoryNotFound}), nil
		}
	}
	taken, err := q.ValueKeyTaken(ctx, spaceID, directoryID, key, 0, 0)
	if err != nil {
		return nil, err
	}
	if taken {
		out = append(out, Refusal{Err: laws.ErrValueAlreadyExists})
	}
	return out, nil
}

// statedMove is a move as a write states it.
type statedMove struct {
	clone       *apigen.CoreEntity
	sourceID    uint64
	deployments []apigen.DeploymentExpectedBlockSeq
	policies    []apigen.NetworkPolicyExpectedBlockSeq
}

func entityIs(e *apigen.CoreEntity, t apigen.CoreEntityType) bool {
	if e == nil {
		return false
	}
	switch v := e.Value; t {
	case deploymentT:
		return v.Deployment != nil
	case plainValueT:
		return v.PlainValue != nil
	case assetT:
		return v.Asset != nil
	case networkPolicyT:
		return v.NetworkPolicy != nil
	}
	return false
}

// readMove reads the mutations of the move of an entity of type t: the clone
// of the source first, the delete of the source last, and between them the
// update of each referrer. A referrer is a deployment, and for the move of a
// deployment a network policy as well.
func readMove(t apigen.CoreEntityType, mutations []apigen.Mutation) (*statedMove, error) {
	if len(mutations) < 2 {
		return nil, MoveMalformedErr
	}
	first, last := &mutations[0], &mutations[len(mutations)-1]
	if first.Kind() != pq.Clone || first.Type() != t || first.EntityID() != 0 || first.Header.SourceID == 0 || !entityIs(first.Entity(), t) {
		return nil, MoveMalformedErr
	}
	if last.Kind() != pq.Delete || last.Type() != t || last.EntityID() != first.Header.SourceID {
		return nil, MoveMalformedErr
	}
	out := &statedMove{clone: first.Entity(), sourceID: first.Header.SourceID}
	for i := 1; i < len(mutations)-1; i++ {
		m := &mutations[i]
		if m.Kind() != pq.Update || m.EntityID() == 0 || !entityIs(m.Entity(), m.Type()) {
			return nil, MoveMalformedErr
		}
		switch {
		case m.Type() == deploymentT:
			out.deployments = append(out.deployments, apigen.DeploymentExpectedBlockSeq{DeploymentID: m.EntityID()})
		case m.Type() == networkPolicyT && t == deploymentT:
			out.policies = append(out.policies, apigen.NetworkPolicyExpectedBlockSeq{NetworkPolicyID: m.EntityID()})
		default:
			return nil, MoveMalformedErr
		}
	}
	return out, nil
}

// statedAs is the stated move as the move checks it. A referrer names the
// clone by the placeholder of the first mutation of the write, and the id of
// the clone takes its place. Everything else is as stated.
func statedAs(mutations []apigen.Mutation, t ReferenceType) *Stated {
	placeholder := apigen.PlaceholderID(0)
	return &Stated{Mutations: mutations, Resolve: func(e *apigen.CoreEntity, cloneID uint64) {
		switch v := &e.Value; {
		case v.Deployment != nil && v.Deployment.ID == 0, v.PlainValue != nil, v.Asset != nil:
			pq.StampEntityID(e, cloneID)
		case v.Deployment != nil:
			RenameReferences(&v.Deployment.Spec, t, placeholder, cloneID)
		case v.NetworkPolicy != nil:
			policy := netpolicy.RewriteDeployment(*v.NetworkPolicy, placeholder, cloneID)
			v.NetworkPolicy = &policy
		}
	}}
}

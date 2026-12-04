package values

import (
	"bytes"
	"cmp"
	"context"
	"database/sql"
	"errors"
	"net/http"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var MovePinsOldVersionErr = apigen.NewApiErr("A deployment pins a version that is not the current one. Roll it to the current version and repeat the move", "move_pins_old_version", http.StatusConflict)
var MoveSpaceNotFoundErr = apigen.NewApiErr("The destination space does not exist", "move_space_not_found", http.StatusNotFound)
var MoveSameSpaceErr = apigen.NewApiErr("The destination is the space the object is in", "move_same_space", http.StatusBadRequest)

// MoveReferencesOutsideSpaceErr refuses a move a referrer cannot follow: a
// deployment references an object of its own space or of the global space.
var MoveReferencesOutsideSpaceErr = apigen.NewApiErr("The object is referenced from outside the destination space", "move_references_outside_space", http.StatusBadRequest)

var ErrMovePreview = errors.New("move preview")

// MoveMutationsDifferErr refuses a write of a move whose mutations are not
// the ones the move makes.
var MoveMutationsDifferErr = apigen.NewApiErr("The mutations of the write are not the move it states", "move_mutations_differ", http.StatusBadRequest)

// ErrStatedVersion refuses a write of a move that states, for an entity it
// updates or deletes, a version other than the one after the version the
// entity is at.
var ErrStatedVersion = errors.New("the entity is not at the version before the one this write states")

// Stated is a move as its caller stated it in a write: the clone, the update
// of each referrer and the delete of the source. The move derives the same
// mutations from the state, and the write is the move when they are equal.
type Stated struct {
	Group     apigen.OperationGroup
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
			return ErrStatedVersion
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

type Refusal struct {
	Err      error
	Entities []apigen.EntityRef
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

type MoveRefusedError struct {
	Refusals []Refusal
}

func (e *MoveRefusedError) Error() string { return e.Refusals[0].Err.Error() }

func (e *MoveRefusedError) Unwrap() error { return e.Refusals[0].Err }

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
	Expected  []apigen.DeploymentExpectedBlockSeq
	Preview   bool
	Author    apigen.Author
	// Stated is the move as a write stated it. It is nil for a move the
	// primary derives from a request of its own.
	Stated   *Stated
	Validate func(q *pq.Queries, clone StagedClone, referrers []*apigen.DeploymentRecord) ([]Refusal, error)
}

type ValueSource struct {
	SpaceID  uint64
	Version  uint32
	Key      string
	Refusals []Refusal
	Clone    func(cloneID uint64) (pq.Mutation, error)
}

// MoveValue moves a secret, a plain value or an asset to another space in one
// write: the clone, the rewritten pins and the delete of the source. A
// preview runs the same steps and stops before the apply. The id of the
// clone is read and not taken, so a preview and a refusal write nothing and
// take no id.
func MoveValue(store *state.Engine, m ValueMove, source func(ctx context.Context, q *pq.Queries) (*ValueSource, error)) (*MovePlan, error) {
	ctx := context.Background()
	plan := &MovePlan{}
	entityType := m.Type.EntityType()
	err := state.Write(store, m.Author, func(q *pq.Queries, b *state.Block) error {
		*plan = MovePlan{}
		src, err := source(ctx, q)
		if err != nil {
			return err
		}
		if src.SpaceID == m.DestSpace {
			plan.Refusals = append(plan.Refusals, Refusal{Err: MoveSameSpaceErr})
		}
		plan.Refusals = append(plan.Refusals, src.Refusals...)
		records, err := q.ListActiveDeployments(ctx)
		if err != nil {
			return err
		}
		referrers := Referrers(records, m.Type, m.SourceID)
		plan.Deployments = ExpectedSeqs(referrers)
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
			return err
		}
		plan.CloneID = cloneID
		rewritten := make([]*apigen.DeploymentRecord, 0, len(referrers))
		for _, prev := range referrers {
			record, err := RewriteReferrer(prev, m.Type, m.SourceID, ReferenceTarget{ID: cloneID, Version: 1})
			if err != nil {
				return err
			}
			rewritten = append(rewritten, record)
		}
		if m.Validate != nil {
			refusals, err := m.Validate(q, StagedClone{Type: entityType, ID: cloneID, SpaceID: m.DestSpace, Key: src.Key}, rewritten)
			if err != nil {
				return err
			}
			plan.Refusals = append(plan.Refusals, refusals...)
		}
		if m.Preview {
			return ErrMovePreview
		}
		if len(plan.Refusals) > 0 {
			return &MoveRefusedError{Refusals: plan.Refusals}
		}
		clone, err := src.Clone(cloneID)
		if err != nil {
			return err
		}
		plan.Clone = clone
		ms := []pq.Mutation{pq.CloneMutation(clone, m.SourceID)}
		for _, record := range rewritten {
			ms = append(ms, pq.DeploymentMutation(pq.Update, &record.Deployment))
		}
		ms = append(ms, pq.DeleteMutation(entityType, m.SourceID))
		if m.Stated != nil {
			if err := m.Stated.Check(ctx, q, cloneID, ms); err != nil {
				return err
			}
			b.Group(m.Stated.Group)
		}
		plan.Applied = b.Apply(ctx, ms...)
		plan.Written = plan.Applied[0].Metadata
		return nil
	})
	if m.Preview && errors.Is(err, ErrMovePreview) {
		return plan, nil
	}
	if err != nil {
		return nil, err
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
		dir, err := GetDirectory(ctx, q, directoryID)
		if err != nil && !errors.Is(err, ErrDirectoryNotFound) {
			return nil, err
		}
		if err != nil || dir.SpaceID != spaceID {
			return append(out, Refusal{Err: ErrDirectoryNotFound}), nil
		}
	}
	taken, err := NameTaken(ctx, q, spaceID, directoryID, key, 0, 0)
	if err != nil {
		return nil, err
	}
	if taken {
		out = append(out, Refusal{Err: ErrAlreadyExists})
	}
	return out, nil
}

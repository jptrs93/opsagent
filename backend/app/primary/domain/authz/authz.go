package authz

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"sort"
	"sync/atomic"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var (
	ErrNotFound        = errors.New("authz: not found")
	ErrBuiltin         = errors.New("authz: builtin grant template is read-only")
	ErrNameTaken       = errors.New("authz: grant template name already in use")
	ErrTemplateInUse   = errors.New("authz: grant template is referenced by grants")
	ErrInvalid         = errors.New("authz: invalid")
	ErrLastAdmin       = errors.New("authz: cannot remove the last access-managing grant")
	ErrBuiltinGrant    = errors.New("authz: builtin grant is read-only")
	ErrGrantNameTaken  = errors.New("authz: grant name already in use")
	ErrVersionConflict = errors.New("authz: grant was modified concurrently")
)

// adminAccess is what makes a user a cluster admin: it may give grants.
var adminAccess = RequestedAccess{
	Verb:       apigen.AuthzVerb_AUTHZ_VERB_CREATE,
	SpaceID:    0,
	EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS,
}

type RequestedAccess struct {
	Verb       apigen.AuthzVerb
	SpaceID    uint64
	EntityType apigen.AuthzEntityKind
	EntityID   uint64
	Delegated  bool
}

// Service answers access checks from the grants and grant templates the
// engine holds. It keeps the rules it derived from them and derives them
// again when a write changed a grant or a template.
type Service struct {
	store *state.Engine
	held  atomic.Pointer[heldAt]
}

type heldAt struct {
	gen   uint64
	held  Held
	rules *Rules
}

func Open(store *state.Engine) (*Service, error) {
	s := &Service{store: store}
	for _, b := range builtinTemplates() {
		if err := upsertBuiltinGrantTemplate(store, b.ID, b.Name, b.Spec.Encode()); err != nil {
			return nil, fmt.Errorf("authz: seed builtin %s: %w", b.Name, err)
		}
	}
	if err := ensureBuiltinGrants(store); err != nil {
		return nil, fmt.Errorf("authz: seed builtin grants: %w", err)
	}
	return s, nil
}

// HeldBy is the templates and grants of the state trees. The caller holds
// the state lock, and what it gets is the trees' own: it does not keep it
// past the lock.
func HeldBy(trees *state.Trees) Held {
	return Held{Templates: trees.Templates, Grants: trees.Grants}
}

// current is the templates, grants and rules as of the last write.
func (s *Service) current() *heldAt {
	if at := s.held.Load(); at != nil && at.gen == s.store.AccessGen() {
		return at
	}
	at := &heldAt{}
	s.store.View(func() {
		trees := s.store.Trees()
		at.gen = trees.AccessGen
		at.held = HeldBy(trees).With(nil, nil)
	})
	at.rules = at.held.Rules()
	s.held.Store(at)
	return at
}

func GrantSelects(g *apigen.AuthzGrant, userID uint64) bool {
	if g.Users.AllUsersExcluding.Present {
		return !slices.Contains(g.Users.AllUsersExcluding.Value.Values, userID)
	}
	return slices.Contains(g.Users.ExactUsers.Value.Values, userID)
}

func (s *Service) HasAccess(userID uint64, req RequestedAccess) bool {
	return s.current().rules.HasAccess(userID, req)
}

// IsAdmin reports whether the user is a cluster admin.
func (s *Service) IsAdmin(userID uint64) bool {
	return s.current().rules.IsAdmin(userID, false)
}

func (s *Service) SpaceVisible(userID uint64, spaceID uint64, delegated bool) bool {
	return s.current().rules.SpaceVisible(userID, spaceID, delegated)
}

// The writes below are the primary's own and the ones the tests make: they
// run the rules of a grant and of a template and take no permission. A user
// writes a grant or a template through the write of whole-entity mutations,
// which runs the same rules.

func (s *Service) CreateGrantTemplate(name string, spec *apigen.AuthzGrantTemplateSpec, author apigen.Author) (*apigen.AuthzGrantTemplate, error) {
	if err := validateTemplate(name, spec); err != nil {
		return nil, err
	}
	rec := &apigen.AuthzGrantTemplate{Name: name, Spec: cloneTemplateSpec(spec)}
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		if HeldBy(b.Trees()).TemplateNameTaken(name, 0) {
			return ErrNameTaken
		}
		id, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
		if err != nil {
			return err
		}
		rec.ID = id
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(pq.Create, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return cloneTemplate(rec), nil
}

func (s *Service) UpdateGrantTemplate(id uint64, name string, spec *apigen.AuthzGrantTemplateSpec, author apigen.Author) (*apigen.AuthzGrantTemplate, error) {
	if err := validateTemplate(name, spec); err != nil {
		return nil, err
	}
	rec := &apigen.AuthzGrantTemplate{ID: id, Name: name, Spec: cloneTemplateSpec(spec)}
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := HeldBy(b.Trees())
		existing := held.Templates[id]
		if existing == nil {
			return ErrNotFound
		}
		if err := ValidateTemplateChange(existing, rec); err != nil {
			return err
		}
		if held.TemplateNameTaken(name, id) {
			return ErrNameTaken
		}
		if err := held.ValidateTemplateUse(rec); err != nil {
			return err
		}
		b.Apply(ctx, pq.AuthzGrantTemplateMutation(pq.Update, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return cloneTemplate(rec), nil
}

func (s *Service) DeleteGrantTemplate(id uint64, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := HeldBy(b.Trees())
		existing := held.Templates[id]
		if existing == nil {
			return ErrNotFound
		}
		if err := ValidateTemplateChange(existing, nil); err != nil {
			return err
		}
		if held.TemplateInUse(id) {
			return ErrTemplateInUse
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, id))
		return nil
	})
}

func (s *Service) GrantTemplate(id uint64) (*apigen.AuthzGrantTemplate, error) {
	rec := s.current().held.Templates[id]
	if rec == nil {
		return nil, ErrNotFound
	}
	return cloneTemplate(rec), nil
}

func (s *Service) GrantTemplates() []*apigen.AuthzGrantTemplate {
	held := s.current().held
	out := make([]*apigen.AuthzGrantTemplate, 0, len(held.Templates))
	for _, rec := range held.Templates {
		out = append(out, cloneTemplate(rec))
	}
	sortByID(out, func(t *apigen.AuthzGrantTemplate) uint64 { return t.ID })
	return out
}

// validateGrantWrite is the rules of a grant that read the held state: its
// source, its name and the users it names.
func validateGrantWrite(ctx context.Context, q *pq.Queries, held Held, rec *apigen.AuthzGrant) error {
	if err := held.ValidateSource(&rec.Grant); err != nil {
		return err
	}
	if err := ValidateGrant(rec); err != nil {
		return err
	}
	if held.GrantNameTaken(rec) {
		return ErrGrantNameTaken
	}
	return requireUsers(ctx, q, rec.Users)
}

func (s *Service) CreateGrant(g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	if g == nil {
		return nil, invalidf("authz: grant is empty")
	}
	// A copy encodes the grant, and a grant its schema refuses does not
	// encode. The source is checked first so that the refusal is its own.
	if err := s.current().held.ValidateSource(&g.Grant); err != nil {
		return nil, err
	}
	rec := cloneGrant(g)
	rec.ID = 0
	rec.Builtin = apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		if err := validateGrantWrite(ctx, q, HeldBy(b.Trees()), rec); err != nil {
			return err
		}
		id, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		rec.ID = id
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Create, id, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return cloneGrant(rec), nil
}

// UpdateGrant replaces the grant. expectedBlockSeq 0 skips the version check. A
// builtin grant accepts no change.
func (s *Service) UpdateGrant(id uint64, expectedBlockSeq int64, g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	if g == nil {
		return nil, invalidf("authz: grant is empty")
	}
	// A copy encodes the grant, and a grant its schema refuses does not
	// encode. The source is checked first so that the refusal is its own.
	if err := s.current().held.ValidateSource(&g.Grant); err != nil {
		return nil, err
	}
	rec := cloneGrant(g)
	rec.ID = id
	ctx := context.Background()
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := HeldBy(b.Trees())
		prev := held.Grants[id]
		if prev == nil {
			return ErrNotFound
		}
		rec.Builtin = prev.Builtin
		if err := ValidateGrantChange(prev, rec); err != nil {
			return err
		}
		if err := validateGrantWrite(ctx, q, held, rec); err != nil {
			return err
		}
		if LastAdmin(held, held.With(nil, map[uint64]*apigen.AuthzGrant{id: rec})) {
			return ErrLastAdmin
		}
		md, err := q.MetadataOf(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, id)
		if err != nil {
			return err
		}
		if expectedBlockSeq != 0 && md.BlockSeq() > expectedBlockSeq {
			return ErrVersionConflict
		}
		b.Apply(ctx, pq.AuthzGrantMutation(pq.Update, id, *rec))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return cloneGrant(rec), nil
}

// GrantMutations is what a caller writing grants inside its own write gets
// from CreateGrantsWithin: given the queries and the user id the caller
// allocated, it builds the grant creates.
type GrantMutations func(q *pq.Queries, userID uint64) ([]pq.Mutation, error)

// ValidateGrantSources reports the first source that could not become a
// grant.
func (s *Service) ValidateGrantSources(sources []apigen.AuthzGrantSource) error {
	held := s.current().held
	for i := range sources {
		if err := held.ValidateSource(&sources[i]); err != nil {
			return err
		}
	}
	return nil
}

// CreateGrantsWithin runs commit with a builder for the mutations of the
// sources, so a user and its grants land in one write. Each source becomes a
// grant that selects that one user. The builder runs inside the write of the
// caller, and validates the sources against the templates held there.
func (s *Service) CreateGrantsWithin(sources []apigen.AuthzGrantSource, commit func(build GrantMutations) error) ([]*apigen.AuthzGrant, error) {
	var recs []*apigen.AuthzGrant
	build := func(q *pq.Queries, userID uint64) ([]pq.Mutation, error) {
		held := HeldBy(s.store.Trees())
		for i := range sources {
			if err := held.ValidateSource(&sources[i]); err != nil {
				return nil, err
			}
		}
		recs = recs[:0]
		ms := make([]pq.Mutation, 0, len(sources))
		for _, src := range sources {
			id, err := q.NextEntityID(context.Background(), apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
			if err != nil {
				return nil, err
			}
			rec := cloneGrant(&apigen.AuthzGrant{ID: id, Users: ExactUsers(userID), Grant: src})
			recs = append(recs, rec)
			ms = append(ms, pq.AuthzGrantMutation(pq.Create, id, *rec))
		}
		return ms, nil
	}
	if err := commit(build); err != nil {
		return nil, err
	}
	out := make([]*apigen.AuthzGrant, 0, len(recs))
	for _, rec := range recs {
		out = append(out, cloneGrant(rec))
	}
	return out, nil
}

func (s *Service) DeleteGrant(id uint64, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		held := HeldBy(b.Trees())
		prev := held.Grants[id]
		if prev == nil {
			return ErrNotFound
		}
		if err := ValidateGrantChange(prev, nil); err != nil {
			return err
		}
		if LastAdmin(held, held.With(nil, map[uint64]*apigen.AuthzGrant{id: nil})) {
			return ErrLastAdmin
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, id))
		return nil
	})
}

func (s *Service) Grant(id uint64) (*apigen.AuthzGrant, error) {
	if g := s.current().held.Grants[id]; g != nil {
		return cloneGrant(g), nil
	}
	return nil, ErrNotFound
}

func (s *Service) GrantsForUser(userID uint64) []*apigen.AuthzGrant {
	out := make([]*apigen.AuthzGrant, 0)
	for _, g := range s.current().held.sortedGrants() {
		if GrantSelects(g, userID) {
			out = append(out, cloneGrant(g))
		}
	}
	return out
}

func (s *Service) Grants() []*apigen.AuthzGrant {
	grants := s.current().held.sortedGrants()
	out := make([]*apigen.AuthzGrant, 0, len(grants))
	for _, g := range grants {
		out = append(out, cloneGrant(g))
	}
	return out
}

func cloneTemplate(rec *apigen.AuthzGrantTemplate) *apigen.AuthzGrantTemplate {
	c, err := apigen.DecodeAuthzGrantTemplate(rec.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone grant template: %v", err))
	}
	return c
}

func cloneTemplateSpec(t *apigen.AuthzGrantTemplateSpec) apigen.AuthzGrantTemplateSpec {
	c, err := apigen.DecodeAuthzGrantTemplateSpec(t.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone grant template spec: %v", err))
	}
	return *c
}

func cloneGrant(g *apigen.AuthzGrant) *apigen.AuthzGrant {
	c, err := apigen.DecodeAuthzGrant(g.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone grant: %v", err))
	}
	return c
}

func cloneRule(r *apigen.AuthzRule) apigen.AuthzRule {
	c, err := apigen.DecodeAuthzRule(r.Encode())
	if err != nil {
		panic(fmt.Sprintf("authz: clone rule: %v", err))
	}
	return *c
}

func sortByID[T any](items []T, id func(T) uint64) {
	sort.Slice(items, func(i, j int) bool { return id(items[i]) < id(items[j]) })
}

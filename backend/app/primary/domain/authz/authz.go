package authz

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"sort"
	"sync"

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

type GrantTemplateRow struct {
	Name string
	Blob []byte
}

type Service struct {
	mu        sync.RWMutex
	store     *state.Engine
	templates map[uint64]*apigen.AuthzGrantTemplate
	grants    map[uint64]*apigen.AuthzGrant
	rules     *Rules
}

func Open(store *state.Engine) (*Service, error) {
	s := &Service{
		store:     store,
		templates: make(map[uint64]*apigen.AuthzGrantTemplate),
		grants:    make(map[uint64]*apigen.AuthzGrant),
	}
	ctx := context.Background()
	for _, b := range builtinTemplates() {
		if err := upsertBuiltinGrantTemplate(store, b.ID, b.Name, b.Spec.Encode()); err != nil {
			return nil, fmt.Errorf("authz: seed builtin %s: %w", b.Name, err)
		}
	}
	templateRows, err := store.Queries().ListAuthzGrantTemplates(ctx)
	if err != nil {
		return nil, err
	}
	for _, row := range templateRows {
		rec, err := pq.AuthzGrantTemplateEntity(row)
		if err != nil {
			return nil, fmt.Errorf("authz: decode grant template %d: %w", row.ID, err)
		}
		s.templates[rec.ID] = &rec
	}
	if err := ensureBuiltinGrants(store); err != nil {
		return nil, fmt.Errorf("authz: seed builtin grants: %w", err)
	}
	grantRows, err := store.Queries().ListAuthzGrants(ctx)
	if err != nil {
		return nil, err
	}
	for _, row := range grantRows {
		rec, err := pq.AuthzGrantEntity(row)
		if err != nil {
			return nil, fmt.Errorf("authz: decode grant %d: %w", row.ID, err)
		}
		s.grants[rec.ID] = &rec
	}
	s.reindexLocked()
	return s, nil
}

func GrantSelects(g *apigen.AuthzGrant, userID uint64) bool {
	if g.Users.AllUsersExcluding.Present {
		return !slices.Contains(g.Users.AllUsersExcluding.Value.Values, userID)
	}
	return slices.Contains(g.Users.ExactUsers.Value.Values, userID)
}

func (s *Service) reindexLocked() {
	s.rules = NewRules(s.templates, s.sortedGrantsLocked())
}

func (s *Service) sortedGrantsLocked() []*apigen.AuthzGrant {
	out := make([]*apigen.AuthzGrant, 0, len(s.grants))
	for _, g := range s.grants {
		out = append(out, g)
	}
	sortByID(out, func(g *apigen.AuthzGrant) uint64 { return g.ID })
	return out
}

func (s *Service) HasAccess(userID uint64, req RequestedAccess) bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.rules.HasAccess(userID, req)
}

// IsAdmin reports whether the user is a cluster admin.
func (s *Service) IsAdmin(userID uint64) bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.rules.IsAdmin(userID, false)
}

func (s *Service) SpaceVisible(userID uint64, spaceID uint64, delegated bool) bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.rules.SpaceVisible(userID, spaceID, delegated)
}

func (s *Service) CreateGrantTemplate(name string, spec *apigen.AuthzGrantTemplateSpec, author apigen.Author) (*apigen.AuthzGrantTemplate, error) {
	if err := validateTemplate(name, spec); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.templateNameTakenLocked(name, 0) {
		return nil, ErrNameTaken
	}
	rec := &apigen.AuthzGrantTemplate{
		Name: name,
		Spec: cloneTemplateSpec(spec),
	}
	id, err := insertGrantTemplate(s.store, author, GrantTemplateRow{Name: rec.Name, Blob: rec.Spec.Encode()})
	if err != nil {
		return nil, err
	}
	rec.ID = id
	s.templates[id] = rec
	return cloneTemplate(rec), nil
}

func (s *Service) UpdateGrantTemplate(id uint64, name string, spec *apigen.AuthzGrantTemplateSpec, author apigen.Author) (*apigen.AuthzGrantTemplate, error) {
	if err := validateTemplate(name, spec); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	existing := s.templates[id]
	if existing == nil {
		return nil, ErrNotFound
	}
	if existing.Builtin {
		return nil, ErrBuiltin
	}
	if s.templateNameTakenLocked(name, id) {
		return nil, ErrNameTaken
	}
	rec := cloneTemplate(existing)
	rec.Name = name
	rec.Spec = cloneTemplateSpec(spec)
	for _, g := range s.sortedGrantsLocked() {
		tg := g.Grant.Value.Template
		if tg == nil || tg.TemplateID != id {
			continue
		}
		if err := validateArgs(rec, tg.Args); err != nil {
			return nil, fmt.Errorf("authz: update would invalidate grant %d: %w", g.ID, err)
		}
	}
	if err := updateGrantTemplate(s.store, author, id, name, rec.Spec.Encode()); err != nil {
		return nil, err
	}
	s.templates[id] = rec
	return cloneTemplate(rec), nil
}

func (s *Service) DeleteGrantTemplate(id uint64, author apigen.Author) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	existing := s.templates[id]
	if existing == nil {
		return ErrNotFound
	}
	if existing.Builtin {
		return ErrBuiltin
	}
	for _, g := range s.grants {
		if tg := g.Grant.Value.Template; tg != nil && tg.TemplateID == id {
			return ErrTemplateInUse
		}
	}
	if err := deleteGrantTemplate(s.store, author, id); err != nil {
		return err
	}
	delete(s.templates, id)
	return nil
}

func (s *Service) GrantTemplate(id uint64) (*apigen.AuthzGrantTemplate, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	rec := s.templates[id]
	if rec == nil {
		return nil, ErrNotFound
	}
	return cloneTemplate(rec), nil
}

func (s *Service) GrantTemplates() []*apigen.AuthzGrantTemplate {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]*apigen.AuthzGrantTemplate, 0, len(s.templates))
	for _, rec := range s.templates {
		out = append(out, cloneTemplate(rec))
	}
	sortByID(out, func(t *apigen.AuthzGrantTemplate) uint64 { return t.ID })
	return out
}

func (s *Service) templateNameTakenLocked(name string, excludeID uint64) bool {
	for _, rec := range s.templates {
		if rec.ID != excludeID && rec.Name == name {
			return true
		}
	}
	return false
}

func (s *Service) validateGrantSourceLocked(src *apigen.AuthzGrantSource) error {
	if src.Value.Validate() != nil {
		return invalidf("authz: grant must set exactly one of template and rule")
	}
	switch {
	case src.Value.Rule != nil:
		if err := validateRule(src.Value.Rule); err != nil {
			return fmt.Errorf("authz: grant rule: %w", err)
		}
	case src.Value.Template != nil:
		tg := src.Value.Template
		t := s.templates[tg.TemplateID]
		if t == nil {
			return fmt.Errorf("authz: grant template %d: %w", tg.TemplateID, ErrNotFound)
		}
		if err := validateArgs(t, tg.Args); err != nil {
			return err
		}
	}
	return nil
}

func (s *Service) validateGrantLocked(g *apigen.AuthzGrant) error {
	if g.Name.Present {
		if err := validateGrantName(g.Name.Value); err != nil {
			return err
		}
		for _, other := range s.grants {
			if other.ID != g.ID && other.Name.Present && other.Name.Value == g.Name.Value {
				return ErrGrantNameTaken
			}
		}
	}
	return validateUserSelector(g.Users)
}

func (s *Service) givesAdminLocked(g *apigen.AuthzGrant) bool {
	return !g.Disabled && s.rules.grantMatches(g, adminAccess, false)
}

func (s *Service) adminRemainsLocked(id uint64, next *apigen.AuthzGrant) bool {
	if next != nil && s.givesAdminLocked(next) {
		return true
	}
	for _, g := range s.grants {
		if g.ID != id && s.givesAdminLocked(g) {
			return true
		}
	}
	return false
}

func (s *Service) CreateGrant(g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	if g == nil {
		return nil, invalidf("authz: grant is empty")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := s.validateGrantSourceLocked(&g.Grant); err != nil {
		return nil, err
	}
	rec := cloneGrant(g)
	rec.ID = 0
	rec.Builtin = apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE
	if err := s.validateGrantLocked(rec); err != nil {
		return nil, err
	}
	id, err := insertGrant(s.store, author, rec)
	if err != nil {
		return nil, err
	}
	rec.ID = id
	s.grants[id] = rec
	s.reindexLocked()
	return cloneGrant(rec), nil
}

// UpdateGrant replaces the grant. expectedBlockSeq 0 skips the version check. A
// builtin grant accepts no change.
func (s *Service) UpdateGrant(id uint64, expectedBlockSeq int64, g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	if g == nil {
		return nil, invalidf("authz: grant is empty")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	prev := s.grants[id]
	if prev == nil {
		return nil, ErrNotFound
	}
	if prev.Builtin != apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE {
		return nil, ErrBuiltinGrant
	}
	if err := s.validateGrantSourceLocked(&g.Grant); err != nil {
		return nil, err
	}
	rec := cloneGrant(g)
	rec.ID = id
	rec.Builtin = prev.Builtin
	if err := s.validateGrantLocked(rec); err != nil {
		return nil, err
	}
	if s.givesAdminLocked(prev) && !s.adminRemainsLocked(id, rec) {
		return nil, ErrLastAdmin
	}
	if err := updateGrant(s.store, author, id, expectedBlockSeq, rec); err != nil {
		return nil, err
	}
	s.grants[id] = rec
	s.reindexLocked()
	return cloneGrant(rec), nil
}

// GrantMutations is what a caller writing grants inside its own write gets
// from CreateGrantsWithin: given the queries and the user id the caller
// allocated, it builds the grant creates.
type GrantMutations func(q *pq.Queries, userID uint64) ([]pq.Mutation, error)

// ValidateGrantSources reports the first source that could not become a
// grant.
func (s *Service) ValidateGrantSources(sources []apigen.AuthzGrantSource) error {
	s.mu.RLock()
	defer s.mu.RUnlock()
	for i := range sources {
		if err := s.validateGrantSourceLocked(&sources[i]); err != nil {
			return err
		}
	}
	return nil
}

// CreateGrantsWithin validates the sources, then runs commit with a builder
// for their mutations, so a user and its grants land in one write. Each
// source becomes a grant that selects that one user. The cache takes the
// grants once commit returns without error. The service lock is held
// throughout, as it is for CreateGrant.
func (s *Service) CreateGrantsWithin(sources []apigen.AuthzGrantSource, commit func(build GrantMutations) error) ([]*apigen.AuthzGrant, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for i := range sources {
		if err := s.validateGrantSourceLocked(&sources[i]); err != nil {
			return nil, err
		}
	}
	var recs []*apigen.AuthzGrant
	build := func(q *pq.Queries, userID uint64) ([]pq.Mutation, error) {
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
		s.grants[rec.ID] = rec
		out = append(out, cloneGrant(rec))
	}
	s.reindexLocked()
	return out, nil
}

func (s *Service) DeleteGrant(id uint64, author apigen.Author) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	prev := s.grants[id]
	if prev == nil {
		return ErrNotFound
	}
	if prev.Builtin != apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE {
		return ErrBuiltinGrant
	}
	if s.givesAdminLocked(prev) && !s.adminRemainsLocked(id, nil) {
		return ErrLastAdmin
	}
	if err := deleteGrant(s.store, author, id); err != nil {
		return err
	}
	delete(s.grants, id)
	s.reindexLocked()
	return nil
}

func (s *Service) Grant(id uint64) (*apigen.AuthzGrant, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	if g := s.grants[id]; g != nil {
		return cloneGrant(g), nil
	}
	return nil, ErrNotFound
}

func (s *Service) GrantsForUser(userID uint64) []*apigen.AuthzGrant {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]*apigen.AuthzGrant, 0)
	for _, g := range s.sortedGrantsLocked() {
		if GrantSelects(g, userID) {
			out = append(out, cloneGrant(g))
		}
	}
	return out
}

func (s *Service) Grants() []*apigen.AuthzGrant {
	s.mu.RLock()
	defer s.mu.RUnlock()
	grants := s.sortedGrantsLocked()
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

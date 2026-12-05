package grants

import (
	"context"
	"fmt"
	"sort"
	"sync/atomic"

	"github.com/jptrs93/opsagent/backend/lib/authz"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// Service answers access checks from the grants and grant templates the
// engine holds. It keeps the rules it derived from them and derives them
// again when a write changed a grant or a template.
type Service struct {
	store *state.Engine
	held  atomic.Pointer[heldAt]
}

type heldAt struct {
	gen   uint64
	held  authz.Held
	rules *authz.Rules
}

func Open(store *state.Engine) (*Service, error) {
	s := &Service{store: store}
	for _, b := range authz.BuiltinTemplates() {
		if err := upsertBuiltinGrantTemplate(store, b.ID, b.Name, b.Spec.Encode()); err != nil {
			return nil, fmt.Errorf("authz: seed builtin %s: %w", b.Name, err)
		}
	}
	if err := ensureBuiltinGrants(store); err != nil {
		return nil, fmt.Errorf("authz: seed builtin grants: %w", err)
	}
	return s, nil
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
		at.held = state.HeldBy(trees).With(nil, nil)
	})
	at.rules = at.held.Rules()
	s.held.Store(at)
	return at
}

func (s *Service) HasAccess(userID uint64, req authz.RequestedAccess) bool {
	return s.current().rules.HasAccess(userID, req)
}

// IsAdmin reports whether the user is a cluster admin.
func (s *Service) IsAdmin(userID uint64) bool {
	return s.current().rules.IsAdmin(userID, false)
}

func (s *Service) SpaceVisible(userID uint64, spaceID uint64, delegated bool) bool {
	return s.current().rules.SpaceVisible(userID, spaceID, delegated)
}

func (s *Service) GrantTemplate(id uint64) (*apigen.AuthzGrantTemplate, error) {
	rec := s.current().held.Templates[id]
	if rec == nil {
		return nil, authz.ErrNotFound
	}
	return authz.CloneTemplate(rec), nil
}

func (s *Service) GrantTemplates() []*apigen.AuthzGrantTemplate {
	held := s.current().held
	out := make([]*apigen.AuthzGrantTemplate, 0, len(held.Templates))
	for _, rec := range held.Templates {
		out = append(out, authz.CloneTemplate(rec))
	}
	sortByID(out, func(t *apigen.AuthzGrantTemplate) uint64 { return t.ID })
	return out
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
		held := state.HeldBy(s.store.Trees())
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
			rec := authz.CloneGrant(&apigen.AuthzGrant{ID: id, Users: authz.ExactUsers(userID), Grant: src})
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
		out = append(out, authz.CloneGrant(rec))
	}
	return out, nil
}

func (s *Service) Grant(id uint64) (*apigen.AuthzGrant, error) {
	if g := s.current().held.Grants[id]; g != nil {
		return authz.CloneGrant(g), nil
	}
	return nil, authz.ErrNotFound
}

func (s *Service) GrantsForUser(userID uint64) []*apigen.AuthzGrant {
	out := make([]*apigen.AuthzGrant, 0)
	for _, g := range s.current().held.SortedGrants() {
		if authz.GrantSelects(g, userID) {
			out = append(out, authz.CloneGrant(g))
		}
	}
	return out
}

func (s *Service) Grants() []*apigen.AuthzGrant {
	grants := s.current().held.SortedGrants()
	out := make([]*apigen.AuthzGrant, 0, len(grants))
	for _, g := range grants {
		out = append(out, authz.CloneGrant(g))
	}
	return out
}

func sortByID[T any](items []T, id func(T) uint64) {
	sort.Slice(items, func(i, j int) bool { return id(items[i]) < id(items[j]) })
}

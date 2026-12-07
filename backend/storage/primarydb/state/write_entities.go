package state

import (
	"context"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var (
	// ErrDenied refuses a mutation its author holds no permission for.
	ErrDenied = errors.New("access denied")
	// ErrVersion refuses a mutation whose version is not the one after the
	// version the entity is at.
	ErrVersion = errors.New("the entity is not at the version before the one this write states")
	// ErrUnchanged refuses an update that changes nothing.
	ErrUnchanged = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_UNCHANGED, errors.New("the update changes nothing"))
	// ErrNotWritable refuses an entity type or a kind of mutation that a
	// write does not take.
	ErrNotWritable = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NOT_WRITABLE, errors.New("this entity type and kind of mutation is not written through a write"))
	// ErrShape refuses a mutation that does not hold together: a body of
	// another type, a delete with a body, an id that the header and the body
	// state differently, or an entity named twice.
	ErrShape = errors.New("the mutation is malformed")
)

// Change is one mutation of a write with the entity before it.
type Change struct {
	Index int
	Type  apigen.CoreEntityType
	Kind  apigen.MutationKind
	ID    uint64
	// Before is absent in a create, and After in a delete.
	Before, After *apigen.CoreEntity
	// Version is the version the mutation makes.
	Version uint32
}

func (c *Change) refuse(err error) *OperationError {
	return &OperationError{Refusals: []Refusal{{Err: err, Index: c.Index, Type: c.Type}}}
}

func (c *Change) holder() laws.Holder { return holderOf(c.Type, c.ID) }

func holderOf(t apigen.CoreEntityType, id uint64) laws.Holder { return laws.Holder{Type: t, ID: id} }

// Type is what the pathway of entity writes holds for one entity type
// beside the rules of lib/laws, which read the entity alone.
type Type struct {
	// Kinds is the kinds of mutation a write takes for the type. A type
	// with none is read by the rules of other types and is not written.
	Kinds []apigen.MutationKind
	// Of is the id of an entity of the type, and false for an entity of
	// another type.
	Of func(e *apigen.CoreEntity) (uint64, bool)
	// Read is the entity as the tables hold it, or nil.
	Read func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error)
	// Authorize is the permissions the mutation needs. It reads other
	// entities through v, which holds the tables with the write laid over
	// them and no index.
	Authorize func(v *View, a Access, c *Change) error
	// Normal is the rules on the entity a mutation states that read what
	// the write makes of another entity it names. It runs with the rules
	// of the change, before a create has its id.
	Normal func(v *View, c *Change) error
	// Context is the rules of the mutation that read other entities. It
	// reads them in the state the write would leave.
	Context func(v *View, c *Change) error
}

// Takes reports whether the group of entity writes takes mutations of the
// type.
func (s *Engine) Takes(t apigen.CoreEntityType) bool { return s.types[t] != nil }

// CompareLaws is for tests. fn receives, for each entity write that reaches
// the laws, their verdict for the keys the write made dirty and their
// verdict for every key of the state the write would leave.
func (s *Engine) CompareLaws(fn func(dirty, all error)) { s.compareLaws = fn }

// entityWrites is the pathway of the operation group of entity writes: any
// number of creates, updates and deletes of separate entities, each of an
// entity type and a kind the group takes. A write states the end state of
// every entity it names. What the mutations alone decide is checked when the
// operation is submitted. The rest runs in the engine: each entity with the
// version before it and the permissions of the author, then the rules that
// read other entities and the laws of the state, against the state the
// write would leave.
func (s *Engine) entityWrites(op Operation) (pathway, error) {
	changes, err := s.shape(op.Mutations, s.entityKinds, ErrNotWritable)
	if err != nil {
		return nil, err
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		return s.writeEntities(ctx, q, b, op.Author, changes, forms{})
	}, nil
}

// entityKinds reports whether the group of entity writes takes a kind of
// mutation of an entity type.
func (s *Engine) entityKinds(t apigen.CoreEntityType, k apigen.MutationKind) bool {
	held := s.types[t]
	return held != nil && contains(held.Kinds, k)
}

// forms is the steps of a group whose mutations state an entity in another
// form than the state holds it in. Each brings the entity closer to the
// form of the state, and refuses the write or changes the stated entity.
type forms struct {
	// read runs once the entity before each mutation is read, before any
	// rule.
	read func(v *View, changes []*Change) error
	// identified runs once every create has its id, before the laws.
	identified func(v *View, changes []*Change) error
}

// writeEntities is the part of a write of whole entities that runs in the
// engine: each entity with the version before it and the permissions of the
// author, then the rules that read other entities and the laws of the
// state, against the state the write would leave.
func (s *Engine) writeEntities(ctx context.Context, q *pq.Queries, b *Block, author apigen.Author, changes []*Change, f forms) ([]apigen.Applied, error) {
	view := &View{ctx: ctx, q: q, e: s, trees: b.Trees(), changes: map[laws.Holder]*Change{}, author: author, now: b.Now()}
	access, err := s.accessOf(view, author)
	if err != nil {
		return nil, err
	}
	if err := s.read(view, changes); err != nil {
		return nil, err
	}
	if f.read != nil {
		if err := f.read(view, changes); err != nil {
			return nil, err
		}
	}
	if err := s.before(view, access, changes); err != nil {
		return nil, err
	}
	if err := assignIDs(ctx, q, changes); err != nil {
		return nil, err
	}
	if f.identified != nil {
		if err := f.identified(view, changes); err != nil {
			return nil, err
		}
	}
	view.index = b.Trees().Laws.Delta()
	for _, c := range changes {
		view.changes[c.holder()] = c
		view.index.Set(c.holder(), laws.Entries(c.Type, c.After))
	}
	for _, c := range changes {
		for i := range s.laws {
			if marks := s.laws[i].Marks; marks != nil {
				for _, k := range marks(view, c) {
					view.index.Mark(k)
				}
			}
		}
	}
	if err := s.check(view, changes); err != nil {
		return nil, err
	}
	ms := make([]pq.Mutation, 0, len(changes))
	for _, c := range changes {
		m := pq.Mutation{Kind: c.Kind, Type: c.Type, ID: c.ID, Version: c.Version}
		if c.After != nil {
			m.Entity = *c.After
		}
		ms = append(ms, m)
	}
	b.changes = append(b.changes, changes...)
	return b.Apply(ctx, ms...), nil
}

// ErrValue is the cause of a refusal for a value law.
var ErrValue = errors.New("a value breaks a law of its type")

// shape is what the mutations alone decide, in three steps that each read
// every mutation: the mutations are those of a write, with values of their
// types; the group takes the type and the kind of each; and the values
// break no value law. A refusal for value laws states every one the write
// breaks. takes says which types and kinds the group takes, and notTaken is
// the refusal of a mutation of another.
func (s *Engine) shape(mutations []apigen.Mutation, takes func(apigen.CoreEntityType, apigen.MutationKind) bool, notTaken error) ([]*Change, error) {
	if len(mutations) == 0 {
		return nil, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	seen := map[laws.Holder]struct{}{}
	changes := make([]*Change, 0, len(mutations))
	checks := make([]apigen.ValueCheck, len(mutations))
	for i := range mutations {
		m := &mutations[i]
		c := &Change{Index: i, Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
		create, deleted := c.Kind == pq.Create, c.Kind == pq.Delete
		// The header of a kind that no entity type of the group takes has
		// a form of its own, and the group refuses the kind below.
		if create || deleted || c.Kind == pq.Update {
			switch {
			case deleted != (c.After == nil), create != (c.ID == 0), c.Version == 0, create && c.Version != 1:
				return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
			}
		}
		if c.After != nil {
			// The write works on a copy: a create is given its id in the
			// body, and the request stays as the caller made it.
			after, err := apigen.DecodeCoreEntity(c.After.EncodeUnchecked())
			if err != nil {
				return nil, c.refuse(apigen.NotAnOperation(apigen.MalformedReason_MALFORMED_REASON_BODY, fmt.Errorf("%w: %v", ErrShape, err)))
			}
			c.After = after
			if takes(c.Type, c.Kind) {
				if id, ok := s.types[c.Type].Of(c.After); !ok || id != c.ID {
					return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
				}
			}
			checks[i] = c.After.CheckValue()
		}
		if !create {
			if _, twice := seen[c.holder()]; twice {
				return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_ENTITY_TWICE))
			}
			seen[c.holder()] = struct{}{}
		}
		changes = append(changes, c)
	}
	refusal := &OperationError{}
	for i, c := range changes {
		if paths := checks[i].NotOfType; len(paths) > 0 {
			refusal.Refusals = append(refusal.Refusals, Refusal{Index: c.Index, Type: c.Type,
				Err: &apigen.MalformedError{Reason: apigen.MalformedReason_MALFORMED_REASON_VALUE_TYPE, Paths: paths, Cause: ErrShape}})
		}
	}
	if len(refusal.Refusals) > 0 {
		return nil, refusal
	}
	for _, c := range changes {
		if !takes(c.Type, c.Kind) {
			return nil, c.refuse(notTaken)
		}
	}
	for i, c := range changes {
		for _, v := range checks[i].Laws {
			law := v.Law.Law()
			refusal.Refusals = append(refusal.Refusals, Refusal{Index: c.Index, Type: c.Type,
				Err: &apigen.LawError{Law: law, Paths: v.Paths, Cause: fmt.Errorf("%w: %v", ErrValue, law)}})
		}
	}
	if len(refusal.Refusals) > 0 {
		refusal.Complete = true
		return nil, refusal
	}
	return changes, nil
}

// read reads the entity before each mutation.
func (s *Engine) read(v *View, changes []*Change) error {
	for _, c := range changes {
		if c.Kind == pq.Create {
			continue
		}
		v.changes[c.holder()] = c
		before, err := s.types[c.Type].Read(v.ctx, v.q, c.ID)
		if err != nil {
			return err
		}
		c.Before = before
	}
	return nil
}

// before checks what the entity before each mutation and the author decide:
// the permissions, the version, and the rules on the change.
func (s *Engine) before(v *View, access Access, changes []*Change) error {
	for _, c := range changes {
		t := s.types[c.Type]
		if err := t.Authorize(v, access, c); err != nil {
			return c.refuse(asAccess(c, err))
		}
		if c.Kind != pq.Create {
			md, err := v.q.MetadataOf(v.ctx, c.Type, c.ID)
			if err != nil {
				return err
			}
			if md == nil || c.Before == nil || c.Version != md.Authorship.Version+1 {
				return c.refuse(ErrVersion)
			}
			if c.After != nil && equal(c.Before, c.After) {
				return c.refuse(ErrUnchanged)
			}
		}
		if err := laws.Change(c.Before, c.After); err != nil {
			return c.refuse(err)
		}
		if t.Normal != nil {
			if err := t.Normal(v, c); err != nil {
				return c.refuse(err)
			}
		}
	}
	return nil
}

// assignIDs gives each create the next id of its type. The apply of a create
// moves the counter, so a refused write leaves it as it was.
func assignIDs(ctx context.Context, q *pq.Queries, changes []*Change) error {
	next := map[apigen.CoreEntityType]uint64{}
	for _, c := range changes {
		if c.Kind != pq.Create {
			continue
		}
		id, ok := next[c.Type]
		if !ok {
			peeked, err := q.PeekEntityID(ctx, c.Type)
			if err != nil {
				return err
			}
			id = peeked
		}
		next[c.Type] = id + 1
		c.ID = id
		pq.StampEntityID(c.After, id)
	}
	return nil
}

// check is the rules that read other entities, and the laws for the keys
// the write made dirty.
func (s *Engine) check(v *View, changes []*Change) error {
	for _, c := range changes {
		if t := s.types[c.Type]; t.Context != nil {
			if err := t.Context(v, c); err != nil {
				var refusal *OperationError
				if errors.As(err, &refusal) {
					return refusal
				}
				return c.refuse(err)
			}
		}
	}
	err := s.checkLaws(v, v.index.Dirty())
	if s.compareLaws != nil {
		s.compareLaws(err, s.checkLaws(v, v.index.All()))
	}
	return err
}

func (s *Engine) checkLaws(v *View, keys []laws.Key) error {
	for i := range s.laws {
		law := &s.laws[i]
		var of []laws.Key
		for _, k := range keys {
			if k.Kind == law.Kind {
				of = append(of, k)
			}
		}
		if len(of) == 0 {
			continue
		}
		if err := law.Check(v, of); err != nil {
			return err
		}
	}
	return nil
}

func contains(kinds []apigen.MutationKind, k apigen.MutationKind) bool {
	for _, kind := range kinds {
		if kind == k {
			return true
		}
	}
	return false
}

func equal(a, b *apigen.CoreEntity) bool {
	return string(a.EncodeUnchecked()) == string(b.EncodeUnchecked())
}

var (
	create = apigen.AuthzVerb_AUTHZ_VERB_CREATE
	update = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	remove = apigen.AuthzVerb_AUTHZ_VERB_DELETE
	view   = apigen.AuthzVerb_AUTHZ_VERB_VIEW
	reveal = apigen.AuthzVerb_AUTHZ_VERB_REVEAL
)

func verbOf(kind apigen.MutationKind) apigen.AuthzVerb {
	switch kind {
	case pq.Create:
		return create
	case pq.Delete:
		return remove
	}
	return update
}

// entityAccess is a verb on one entity: an entity the author cannot view is
// answered as one that does not exist.
func entityAccess(a Access, verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, spaceID, entityID uint64, notFound error) error {
	if !a.Can(view, kind, spaceID, entityID) {
		return apigen.NoAccess(view, kind, notFound)
	}
	if !a.Can(verb, kind, spaceID, entityID) {
		return apigen.NoAccess(verb, kind, ErrDenied)
	}
	return nil
}

// require is the permission of a mutation on an entity kind in a space. A
// create needs the verb. An update or a delete of an entity the author
// cannot view is answered as an entity that does not exist.
func require(a Access, c *Change, notFound error, spaceID, entityID uint64, kinds ...apigen.AuthzEntityKind) error {
	can := func(verb apigen.AuthzVerb) bool {
		for _, kind := range kinds {
			if a.Can(verb, kind, spaceID, entityID) {
				return true
			}
		}
		return false
	}
	if c.Kind != pq.Create && (c.Before == nil || !can(view)) {
		return apigen.NoAccess(view, kinds[0], notFound)
	}
	if !can(verbOf(c.Kind)) {
		return apigen.NoAccess(verbOf(c.Kind), kinds[0], ErrDenied)
	}
	return nil
}

func malformed(reason apigen.MalformedReason) error {
	return apigen.NotAnOperation(reason, ErrShape)
}

// asAccess is a refusal of the permissions of a mutation as an access
// refusal. A refusal that states its class keeps it.
func asAccess(c *Change, err error) error {
	var (
		law    *apigen.LawError
		group  *apigen.GroupError
		access *apigen.AccessError
	)
	if errors.As(err, &law) || errors.As(err, &group) || errors.As(err, &access) {
		return err
	}
	return apigen.NoAccess(verbOf(c.Kind), apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, err)
}

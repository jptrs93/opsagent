// Package write is the pathway of the operation group of entity writes: any
// number of creates, updates and deletes of separate entities, each of an
// entity type and a kind the group takes. A write states the end state of
// every entity it names, and is validated in three phases: the payload
// alone, each entity with the version before it, and the laws of the state
// inside the engine's lock, against the state the write would leave. A write
// that is refused has touched nothing.
package write

import (
	"context"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var (
	// ErrDenied refuses a mutation its author holds no permission for.
	ErrDenied = errors.New("access denied")
	// ErrVersion refuses a mutation whose version is not the one after the
	// version the entity is at.
	ErrVersion = errors.New("the entity is not at the version before the one this write states")
	// ErrUnchanged refuses an update that changes nothing.
	ErrUnchanged = errors.New("the update changes nothing")
	// ErrNotWritable refuses an entity type or a kind of mutation that a
	// write does not take.
	ErrNotWritable = errors.New("this entity type and kind of mutation is not written through a write")
	// ErrShape refuses a mutation that does not hold together: a body of
	// another type, a delete with a body, an id that the header and the body
	// state differently, or an entity named twice.
	ErrShape = errors.New("the mutation is malformed")
	// ErrFixed refuses a change of a field that is fixed after the create.
	ErrFixed = errors.New("a field that is fixed after the create was changed")
)

// Refusal is the refusal of one mutation of a write.
type Refusal struct {
	// Index is the position of the mutation in the write.
	Index int
	Type  apigen.CoreEntityType
	Err   error
}

func (r *Refusal) Error() string { return fmt.Sprintf("mutation %d: %v", r.Index, r.Err) }
func (r *Refusal) Unwrap() error { return r.Err }

// Access answers whether the author of a write holds a verb on a kind of
// entity in a space.
type Access interface {
	Can(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, spaceID, entityID uint64) bool
	// SpaceVisible reports whether the author sees that the space exists.
	SpaceVisible(spaceID uint64) bool
	// NodeVisible reports whether the author sees the node: by a grant, or
	// because the node may run a space the author sees.
	NodeVisible(nodeID uint64) bool
}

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

func (c *Change) refuse(err error) *Refusal {
	return &Refusal{Index: c.Index, Type: c.Type, Err: err}
}

func (c *Change) holder() laws.Holder { return holderOf(c.Type, c.ID) }

func holderOf(t apigen.CoreEntityType, id uint64) laws.Holder { return laws.Holder{Type: t, ID: id} }

// Type is the rules of one entity type.
type Type struct {
	// Kinds is the kinds of mutation a write takes for the type. A type
	// with none is read by the rules of other types and is not written.
	Kinds []apigen.MutationKind
	// Of is the id of an entity of the type, and false for an entity of
	// another type.
	Of func(e *apigen.CoreEntity) (uint64, bool)
	// Read is the entity as the tables hold it, or nil.
	Read func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error)
	// Shape is the entity-local rules that read the body alone.
	Shape func(after *apigen.CoreEntity) error
	// Change is the entity-local rules that read the entity before and
	// after: the fields fixed after the create, and the rules on the change.
	// v holds the entity before each mutation of the write, for a rule that
	// reads what the write makes of another entity it names.
	Change func(v *View, c *Change) error
	// Authorize is the permissions the mutation needs. It reads other
	// entities through v, which holds the tables with the write laid over
	// them and no index.
	Authorize func(v *View, a Access, c *Change) error
	// Context is the rules of the mutation that read other entities. It
	// reads them in the state the write would leave.
	Context func(v *View, c *Change) error
}

// Writer runs writes against an engine.
type Writer struct {
	Engine *state.Engine
	// Deployments is what the rules of a deployment read beside the state:
	// the secret store, the verifier of a Nix source, the listeners the
	// platform reserves, and which nodes are connected.
	Deployments *deployments.Service
	// SettingsChange is the rules on a change of the cluster settings that
	// read beside the state. It is nil where nothing beside the state
	// constrains the change.
	SettingsChange func(current, next apigen.ClusterSettings) error
	types          map[apigen.CoreEntityType]*Type
	laws           []Law
	// compare is a seam of the tests: it receives the verdict of the laws
	// for the dirty keys and for every key of the state the write leaves.
	compare func(dirty, all error)
}

func New(engine *state.Engine, deployments *deployments.Service) *Writer {
	w := &Writer{Engine: engine, Deployments: deployments, laws: stateLaws()}
	w.types = types(w)
	return w
}

// Takes reports whether a write takes mutations of the type.
func (w *Writer) Takes(t apigen.CoreEntityType) bool { return w.types[t] != nil }

// Version is the version a mutation of the entity must state: the one after
// the version it is at, and 1 for an entity that does not exist.
func (w *Writer) Version(t apigen.CoreEntityType, id uint64) uint32 {
	md, err := w.Engine.Queries().MetadataOf(context.Background(), t, id)
	if err != nil {
		panic(fmt.Sprintf("MetadataOf: %v", err))
	}
	if md == nil {
		return 1
	}
	return md.Authorship.Version + 1
}

// Run validates the mutations as one write of author and applies them in one
// event. The error of a refused write is a *Refusal.
func (w *Writer) Run(author apigen.Author, access Access, mutations []apigen.Mutation) ([]apigen.Applied, error) {
	ctx := context.Background()
	changes, err := w.shape(mutations)
	if err != nil {
		return nil, err
	}
	if err := w.before(ctx, w.Engine.Queries(), access, changes); err != nil {
		return nil, err
	}
	var applied []apigen.Applied
	err = state.Write(w.Engine, author, func(q *pq.Queries, b *state.Block) error {
		if err := w.unchangedSince(ctx, q, changes); err != nil {
			return err
		}
		if err := w.assignIDs(ctx, q, changes); err != nil {
			return err
		}
		view := &View{ctx: ctx, q: q, w: w, trees: b.Trees(), index: b.Trees().Laws.Delta(), changes: map[laws.Holder]*Change{}}
		for _, c := range changes {
			view.changes[c.holder()] = c
			view.index.Set(c.holder(), laws.Entries(c.Type, c.After))
		}
		for _, c := range changes {
			for i := range w.laws {
				if marks := w.laws[i].Marks; marks != nil {
					for _, k := range marks(view, c) {
						view.index.Mark(k)
					}
				}
			}
		}
		if err := w.check(view, changes); err != nil {
			return err
		}
		b.Group(apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES)
		ms := make([]pq.Mutation, 0, len(changes))
		for _, c := range changes {
			m := pq.Mutation{Kind: c.Kind, Type: c.Type, ID: c.ID, Version: c.Version}
			if c.After != nil {
				m.Entity = *c.After
			}
			ms = append(ms, m)
		}
		applied = b.Apply(ctx, ms...)
		return nil
	})
	return applied, err
}

// shape is phase 1: what the payload alone decides.
func (w *Writer) shape(mutations []apigen.Mutation) ([]*Change, error) {
	if len(mutations) == 0 {
		return nil, &Refusal{Err: ErrShape}
	}
	seen := map[laws.Holder]struct{}{}
	changes := make([]*Change, 0, len(mutations))
	for i := range mutations {
		m := &mutations[i]
		c := &Change{Index: i, Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
		t := w.types[c.Type]
		if t == nil || !contains(t.Kinds, c.Kind) {
			return nil, c.refuse(ErrNotWritable)
		}
		create, deleted := c.Kind == pq.Create, c.Kind == pq.Delete
		switch {
		case deleted != (c.After == nil), create != (c.ID == 0), c.Version == 0, create && c.Version != 1:
			return nil, c.refuse(ErrShape)
		}
		if c.After != nil {
			// The write works on a copy: a create is given its id in the
			// body, and the request stays as the caller made it.
			after, err := apigen.DecodeCoreEntity(c.After.EncodeUnchecked())
			if err != nil {
				return nil, c.refuse(fmt.Errorf("%w: %v", ErrShape, err))
			}
			c.After = after
			if id, ok := t.Of(c.After); !ok || id != c.ID {
				return nil, c.refuse(ErrShape)
			}
			// The rules of the type come first, so a refusal is the one the
			// type states. The rules of the schema follow.
			if err := t.Shape(c.After); err != nil {
				return nil, c.refuse(err)
			}
			if err := c.After.Validate(); err != nil {
				return nil, c.refuse(fmt.Errorf("%w: %v", ErrShape, err))
			}
		}
		if !create {
			if _, twice := seen[c.holder()]; twice {
				return nil, c.refuse(ErrShape)
			}
			seen[c.holder()] = struct{}{}
		}
		changes = append(changes, c)
	}
	return changes, nil
}

// before is phase 2: each entity with the version before it.
func (w *Writer) before(ctx context.Context, q *pq.Queries, access Access, changes []*Change) error {
	v := &View{ctx: ctx, q: q, w: w, changes: map[laws.Holder]*Change{}}
	for _, c := range changes {
		if c.Kind != pq.Create {
			v.changes[c.holder()] = c
		}
	}
	for _, c := range changes {
		if c.Kind != pq.Create {
			before, err := w.types[c.Type].Read(ctx, q, c.ID)
			if err != nil {
				return err
			}
			c.Before = before
		}
	}
	for _, c := range changes {
		t := w.types[c.Type]
		if err := t.Authorize(v, access, c); err != nil {
			return c.refuse(err)
		}
		if c.Kind != pq.Create {
			md, err := q.MetadataOf(ctx, c.Type, c.ID)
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
		if t.Change != nil {
			if err := t.Change(v, c); err != nil {
				return c.refuse(err)
			}
		}
	}
	return nil
}

// unchangedSince opens phase 3: an entity that is still at the version
// phase 2 read is the entity phase 2 validated.
func (w *Writer) unchangedSince(ctx context.Context, q *pq.Queries, changes []*Change) error {
	for _, c := range changes {
		if c.Kind == pq.Create {
			continue
		}
		md, err := q.MetadataOf(ctx, c.Type, c.ID)
		if err != nil {
			return err
		}
		if md == nil || c.Version != md.Authorship.Version+1 {
			return c.refuse(ErrVersion)
		}
	}
	return nil
}

// assignIDs gives each create the next id of its type. The apply of a create
// moves the counter, so a refused write leaves it as it was.
func (w *Writer) assignIDs(ctx context.Context, q *pq.Queries, changes []*Change) error {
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

// check is the rest of phase 3: the rules that read other entities, and the
// laws for the keys the write made dirty.
func (w *Writer) check(v *View, changes []*Change) error {
	for _, c := range changes {
		if t := w.types[c.Type]; t.Context != nil {
			if err := t.Context(v, c); err != nil {
				return c.refuse(err)
			}
		}
	}
	err := w.checkLaws(v, v.index.Dirty())
	if w.compare != nil {
		w.compare(err, w.checkLaws(v, v.index.All()))
	}
	return err
}

func (w *Writer) checkLaws(v *View, keys []laws.Key) error {
	for i := range w.laws {
		law := &w.laws[i]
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
		return notFound
	}
	if !a.Can(verb, kind, spaceID, entityID) {
		return ErrDenied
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
		return notFound
	}
	if !can(verbOf(c.Kind)) {
		return ErrDenied
	}
	return nil
}

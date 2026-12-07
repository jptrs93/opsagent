package state

import (
	"context"
	"fmt"
	"sort"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// View is the state a write would leave: the tables and the indexes of the
// engine with the mutations of the write laid over them. A rule that reads
// another entity reads through it and never from the tables.
type View struct {
	ctx context.Context
	q   *pq.Queries
	e   *Engine
	// index is set once every create has its id.
	index     *laws.Delta
	changes   map[laws.Holder]*Change
	trees     *Trees
	liveState *LiveState
	// author is the author of the write.
	author apigen.Author
	// now is the time of the block.
	now time.Time
}

// byPrimary reports whether the node of the primary authors the write.
func (v *View) byPrimary() bool {
	return v.author.Kind == apigen.AuthorKind_AUTHOR_KIND_NODE && v.author.ID == v.e.self
}

// Change is the mutation of the write that names the entity, or nil.
func (v *View) Change(h laws.Holder) *Change { return v.changes[h] }

// Holders is the entities that contribute the key.
func (v *View) Holders(k laws.Key) []laws.Holder { return v.index.Holders(k) }

// Exists reports whether the entity exists.
func (v *View) Exists(t apigen.CoreEntityType, id uint64) bool {
	if c := v.changes[laws.Holder{Type: t, ID: id}]; c != nil {
		return c.After != nil
	}
	md, err := v.q.MetadataOf(v.ctx, t, id)
	if err != nil {
		panic(fmt.Sprintf("MetadataOf: %v", err))
	}
	return md != nil
}

// Entity is the entity, or nil when it does not exist. The type must be one
// a write takes.
func (v *View) Entity(t apigen.CoreEntityType, id uint64) *apigen.CoreEntity {
	if c := v.changes[laws.Holder{Type: t, ID: id}]; c != nil {
		return c.After
	}
	e, err := v.e.types[t].Read(v.ctx, v.q, id)
	if err != nil {
		panic(fmt.Sprintf("read %v %d: %v", t, id, err))
	}
	return e
}

// All is every entity of a type.
func (v *View) All(t apigen.CoreEntityType) []*apigen.CoreEntity {
	rows, err := v.q.SnapshotOf(v.ctx, t)
	if err != nil {
		panic(fmt.Sprintf("snapshot of %v: %v", t, err))
	}
	var out []*apigen.CoreEntity
	for _, row := range rows {
		if row.Deleted {
			continue
		}
		if _, written := v.changes[laws.Holder{Type: t, ID: row.ID}]; !written {
			out = append(out, &row.Entity)
		}
	}
	for h, c := range v.changes {
		if h.Type == t && c.After != nil {
			out = append(out, c.After)
		}
	}
	of := v.e.types[t].Of
	sort.Slice(out, func(i, j int) bool {
		a, _ := of(out[i])
		b, _ := of(out[j])
		return a < b
	})
	return out
}

// first is the first mutation of the write that names an entity of the
// type, for the mutation a refusal of a law is stated against.
func (v *View) first(t apigen.CoreEntityType) *Change {
	var first *Change
	for h, c := range v.changes {
		if h.Type == t && (first == nil || c.Index < first.Index) {
			first = c
		}
	}
	return first
}

// written is the first holder among hs that the write names, for the
// mutation a refusal of a law is stated against.
func (v *View) written(hs []laws.Holder) *Change {
	var first *Change
	for _, h := range hs {
		if c := v.changes[h]; c != nil && c.After != nil && (first == nil || c.Index < first.Index) {
			first = c
		}
	}
	return first
}

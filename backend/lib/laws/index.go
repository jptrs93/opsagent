package laws

import (
	"cmp"
	"fmt"
	"slices"
)

// Index is the entries of every entity: for each key its holders, and for
// each holder the keys it contributes.
type Index struct {
	holders map[Key][]Holder
	keys    map[Holder][]Key
}

func NewIndex() *Index {
	return &Index{holders: map[Key][]Holder{}, keys: map[Holder][]Key{}}
}

// Set makes keys the entries of h. No keys removes the holder.
func (x *Index) Set(h Holder, keys []Key) {
	for _, k := range x.keys[h] {
		held := slices.DeleteFunc(x.holders[k], func(o Holder) bool { return o == h })
		if len(held) == 0 {
			delete(x.holders, k)
		} else {
			x.holders[k] = held
		}
	}
	if len(keys) == 0 {
		delete(x.keys, h)
		return
	}
	x.keys[h] = slices.Clone(keys)
	for _, k := range keys {
		x.holders[k] = append(x.holders[k], h)
	}
}

// Holders is the entities that contribute k.
func (x *Index) Holders(k Key) []Holder { return x.holders[k] }

// Keys is the entries h contributes.
func (x *Index) Keys(h Holder) []Key { return x.keys[h] }

func sortHolders(hs []Holder) []Holder {
	out := slices.Clone(hs)
	slices.SortFunc(out, func(a, b Holder) int {
		return cmp.Or(cmp.Compare(a.Type, b.Type), cmp.Compare(a.ID, b.ID))
	})
	return out
}

// Diff reports the first difference between two indexes, for the check of a
// folded index against one built again from the tables.
func (x *Index) Diff(want *Index) error {
	for k, hs := range want.holders {
		if got := x.holders[k]; !slices.Equal(sortHolders(got), sortHolders(hs)) {
			return fmt.Errorf("law index: key %v is held by %v, and the tables give %v", k, got, hs)
		}
	}
	for k, hs := range x.holders {
		if _, ok := want.holders[k]; !ok {
			return fmt.Errorf("law index: key %v is held by %v, and the tables give no holder", k, hs)
		}
	}
	return nil
}

// Delta is the entries a write changes, laid over an index that the write
// does not touch. A key whose holders the write changes is dirty.
type Delta struct {
	base  *Index
	keys  map[Holder][]Key
	added map[Key][]Holder
	dirty map[Key]struct{}
}

func (x *Index) Delta() *Delta {
	return &Delta{base: x, keys: map[Holder][]Key{}, added: map[Key][]Holder{}, dirty: map[Key]struct{}{}}
}

// Set makes keys the entries of h in the delta. A write names an entity
// once, so h is set once.
func (d *Delta) Set(h Holder, keys []Key) {
	before := d.base.keys[h]
	d.keys[h] = slices.Clone(keys)
	for _, k := range keys {
		d.added[k] = append(d.added[k], h)
		if !slices.Contains(before, k) {
			d.dirty[k] = struct{}{}
		}
	}
	for _, k := range before {
		if !slices.Contains(keys, k) {
			d.dirty[k] = struct{}{}
		}
	}
}

// Mark makes k dirty. A law that reads more than the holders of a key marks
// the keys a change of its other input affects.
func (d *Delta) Mark(k Key) { d.dirty[k] = struct{}{} }

// Holders is the entities that contribute k once the write is applied.
func (d *Delta) Holders(k Key) []Holder {
	var out []Holder
	for _, h := range d.base.holders[k] {
		if _, replaced := d.keys[h]; !replaced {
			out = append(out, h)
		}
	}
	return append(out, d.added[k]...)
}

// All is every key of the index with the write applied, for a check of the
// whole state.
func (d *Delta) All() []Key {
	seen := map[Key]struct{}{}
	for k := range d.base.holders {
		seen[k] = struct{}{}
	}
	for k := range d.added {
		seen[k] = struct{}{}
	}
	for k := range d.dirty {
		seen[k] = struct{}{}
	}
	return sortKeys(seen)
}

// KeysOf is every key of one index with the write applied.
func (d *Delta) KeysOf(kind Kind) []Key {
	var out []Key
	for _, k := range d.All() {
		if k.Kind == kind && len(d.Holders(k)) > 0 {
			out = append(out, k)
		}
	}
	return out
}

// Dirty is the keys whose holders the write changes.
func (d *Delta) Dirty() []Key { return sortKeys(d.dirty) }

func sortKeys(keys map[Key]struct{}) []Key {
	out := make([]Key, 0, len(keys))
	for k := range keys {
		out = append(out, k)
	}
	slices.SortFunc(out, func(a, b Key) int {
		return cmp.Or(cmp.Compare(a.Kind, b.Kind), cmp.Compare(a.Type, b.Type), cmp.Compare(a.A, b.A), cmp.Compare(a.B, b.B), cmp.Compare(a.S, b.S))
	})
	return out
}

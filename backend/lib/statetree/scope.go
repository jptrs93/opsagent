package statetree

import (
	"maps"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// Scope is what a viewer takes of the trees: the paths it takes with
// everything under them, and the paths left out under those. The longest
// path that is a prefix of a leaf decides whether the viewer holds it.
type Scope struct {
	rules map[string]bool
	above map[string]struct{}
}

func NewScope() *Scope {
	return &Scope{rules: make(map[string]bool), above: make(map[string]struct{})}
}

func (s *Scope) Take(r Ref) {
	s.rules[r.key()] = true
	for i := range r.Path {
		s.above[Ref{Tree: r.Tree, Path: r.Path[:i]}.key()] = struct{}{}
	}
}

func (s *Scope) Except(r Ref) { s.rules[r.key()] = false }

// Covers reports whether the viewer holds a leaf at r.
func (s *Scope) Covers(r Ref) bool {
	for i := len(r.Path); i >= 0; i-- {
		if take, ok := s.rules[Ref{Tree: r.Tree, Path: r.Path[:i]}.key()]; ok {
			return take
		}
	}
	return false
}

// reaches reports whether the viewer holds anything at or under r.
func (s *Scope) reaches(r Ref) bool {
	if s.Covers(r) {
		return true
	}
	_, above := s.above[r.key()]
	return above
}

func (s *Scope) Equal(o *Scope) bool { return maps.Equal(s.rules, o.rules) }

func (s *Scope) takes() []Ref {
	var out []Ref
	for key, take := range s.rules {
		if take {
			out = append(out, refOf(key))
		}
	}
	slices.SortFunc(out, compareRefs)
	return out
}

// Paths lists the scope: the paths taken and the paths left out, each in
// tree then path order.
func (s *Scope) Paths() (takes, excepts []Ref) {
	for key, take := range s.rules {
		if take {
			takes = append(takes, refOf(key))
		} else {
			excepts = append(excepts, refOf(key))
		}
	}
	slices.SortFunc(takes, compareRefs)
	slices.SortFunc(excepts, compareRefs)
	return takes, excepts
}

func put(r Ref, leaf []byte) apigen.StateChange {
	return apigen.StateChange{Tree: r.Tree, Path: r.Path, Leaf: leaf}
}

func gone(r Ref) apigen.StateChange {
	return apigen.StateChange{Tree: r.Tree, Path: r.Path, Removed: true}
}

// Snapshot is every leaf the scope holds, as a viewer receives it.
func (f *Forest) Snapshot(s *Scope) []apigen.StateChange {
	out := []apigen.StateChange{}
	seen := make(map[string]struct{})
	for _, take := range s.takes() {
		f.Walk(take, func(r Ref, leaf []byte) {
			key := r.key()
			if _, dup := seen[key]; dup || !s.Covers(r) {
				return
			}
			seen[key] = struct{}{}
			out = append(out, put(r, PublicLeaf(leaf)))
		})
	}
	return out
}

// Within is the part of a commit's changes the scope holds. A removed path
// above a path the viewer takes is sent as it is: the viewer drops what it
// holds under it.
func Within(changes []Change, s *Scope) []apigen.StateChange {
	var out []apigen.StateChange
	for i := range changes {
		c := &changes[i]
		switch {
		case c.Removed:
			if s.reaches(c.Ref) {
				out = append(out, gone(c.Ref))
			}
		case s.Covers(c.Ref):
			out = append(out, put(c.Ref, c.Public))
		}
	}
	return out
}

// Rescope is what takes a viewer that holds old to next: a removal for what
// it no longer holds and the leaves of what it gained.
func (f *Forest) Rescope(old, next *Scope) []apigen.StateChange {
	var changed []Ref
	for key, take := range old.rules {
		if now, ok := next.rules[key]; !ok || now != take {
			changed = append(changed, refOf(key))
		}
	}
	for key := range next.rules {
		if _, ok := old.rules[key]; !ok {
			changed = append(changed, refOf(key))
		}
	}
	slices.SortFunc(changed, compareRefs)
	var out []apigen.StateChange
	var done []Ref
	for _, at := range changed {
		if slices.ContainsFunc(done, func(d Ref) bool { return d.Tree == at.Tree && at.Path.HasPrefix(d.Path) }) {
			continue
		}
		done = append(done, at)
		if !next.reaches(at) {
			if old.reaches(at) {
				out = append(out, gone(at))
			}
			continue
		}
		f.Walk(at, func(r Ref, leaf []byte) {
			was, is := old.Covers(r), next.Covers(r)
			switch {
			case is && !was:
				out = append(out, put(r, PublicLeaf(leaf)))
			case was && !is:
				out = append(out, gone(r))
			}
		})
	}
	return out
}

// Step is what takes a viewer that held old before a commit to next after
// it: the paths the commit removed that old reached, the change of scope,
// and the commit's changes within next.
func (f *Forest) Step(changes []Change, old, next *Scope) []apigen.StateChange {
	if old.Equal(next) {
		return Within(changes, next)
	}
	var out []apigen.StateChange
	for i := range changes {
		if c := &changes[i]; c.Removed && old.reaches(c.Ref) {
			out = append(out, gone(c.Ref))
		}
	}
	out = append(out, f.Rescope(old, next)...)
	return append(out, Within(changes, next)...)
}

// Element is the leaves the scope holds at or under r, after a removal of r
// itself when replace is set: a receipt of a write to an entity with a leaf
// for each version states the whole element. A nil scope holds every leaf.
func (f *Forest) Element(r Ref, s *Scope, replace bool) []apigen.StateChange {
	var out []apigen.StateChange
	if replace && (s == nil || s.reaches(r)) {
		out = append(out, gone(r))
	}
	f.Walk(r, func(at Ref, leaf []byte) {
		if s == nil || s.Covers(at) {
			out = append(out, put(at, PublicLeaf(leaf)))
		}
	})
	return out
}

// Held is the leaves a viewer holds, as it builds them from frames.
type Held map[string][]byte

func (h Held) Apply(frame *apigen.StateFrame) {
	if frame.Snapshot {
		clear(h)
	}
	for _, c := range frame.Changes {
		r := Ref{Tree: c.Tree, Path: c.Path}
		if !c.Removed {
			h[r.key()] = c.Leaf
			continue
		}
		for key := range h {
			if held := refOf(key); held.Tree == r.Tree && held.Path.HasPrefix(r.Path) {
				delete(h, key)
			}
		}
	}
}

// Each visits what the viewer holds in tree then path order.
func (h Held) Each(fn func(Ref, []byte)) {
	refs := make([]Ref, 0, len(h))
	for key := range h {
		refs = append(refs, refOf(key))
	}
	slices.SortFunc(refs, compareRefs)
	for _, r := range refs {
		fn(r, h[r.key()])
	}
}

func (h Held) Leaf(r Ref) ([]byte, bool) {
	leaf, ok := h[r.key()]
	return leaf, ok
}

// HeldOf is what a viewer with the scope holds of the trees as they are.
func (f *Forest) HeldOf(s *Scope) Held {
	h := make(Held)
	h.Apply(&apigen.StateFrame{Snapshot: true, Changes: f.Snapshot(s)})
	return h
}

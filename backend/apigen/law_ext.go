package apigen

import (
	"fmt"
	"slices"
)

// Law is the identity of a law of the data model. It is comparable, and
// law_table_ext.go holds a constant for each law.
type Law struct {
	Module uint32
	Level  LawLevel
	Owner  LawOwnerKind
	OwnerN uint32
	Kind   LawKind
	N      uint32
}

func (l Law) Identity() LawIdentity {
	return LawIdentity{Module: l.Module, Level: l.Level, Owner: l.Owner, OwnerN: l.OwnerN, Kind: l.Kind, N: l.N}
}

func (id LawIdentity) Law() Law {
	return Law{Module: id.Module, Level: id.Level, Owner: id.Owner, OwnerN: id.OwnerN, Kind: id.Kind, N: id.N}
}

// String is the identity as the data model writes it, or its numbers for a
// law this build has no constant for.
func (l Law) String() string {
	if s, ok := lawIdentities[l]; ok {
		return s
	}
	return fmt.Sprintf("law(%d.%d.%d@%d.%d.%d)", l.Module, l.Level, l.Owner, l.OwnerN, l.Kind, l.N)
}

// At is a place in the entity of a mutation, built a step at a time. A step
// returns a new place and leaves the receiver as it was.
type At struct {
	steps []PathStep
}

func (a At) step(s PathStep) At {
	return At{steps: append(slices.Clip(a.steps), s)}
}

// F is the field with the tag n.
func (a At) F(n uint64) At {
	return a.step(PathStep{Kind: PathStepKind_PATH_STEP_KIND_FIELD, N: n})
}

// I is the element at position i of a list.
func (a At) I(i int) At {
	return a.step(PathStep{Kind: PathStepKind_PATH_STEP_KIND_INDEX, N: uint64(i)})
}

// K is the value of a map at a string key.
func (a At) K(key string) At {
	return a.step(PathStep{Kind: PathStepKind_PATH_STEP_KIND_MAP_KEY, Key: []byte(key)})
}

// Alt is the alternative with the tag n of a union.
func (a At) Alt(n uint64) At {
	return a.step(PathStep{Kind: PathStepKind_PATH_STEP_KIND_ALTERNATIVE, N: n})
}

func (a At) Path() Path {
	return Path{Steps: slices.Clone(a.steps)}
}

// Violations collects the violations of one mutation.
type Violations []Violation

// Add states that the value at each place breaks the law. A law that is
// already listed gains the places.
func (vs *Violations) Add(l Law, at ...At) {
	paths := make([]Path, len(at))
	for i := range at {
		paths[i] = at[i].Path()
	}
	for i := range *vs {
		if (*vs)[i].Law.Law() == l {
			(*vs)[i].Paths = append((*vs)[i].Paths, paths...)
			return
		}
	}
	*vs = append(*vs, Violation{Law: l.Identity(), Paths: paths})
}

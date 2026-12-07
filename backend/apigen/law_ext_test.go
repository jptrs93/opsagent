package apigen

import (
	"reflect"
	"testing"
)

func TestLawIdentityAndName(t *testing.T) {
	if got := LawPortInRange.String(); got != "core.value.Port@S1.1" {
		t.Fatalf("LawPortInRange = %q", got)
	}
	if got := LawSpaceSpaceName.String(); got != "core.entity.Space@R8.1" {
		t.Fatalf("LawSpaceSpaceName = %q", got)
	}
	if LawSpaceSpaceName.OwnerN != uint32(CoreEntityType_CORE_ENTITY_SPACE) {
		t.Fatalf("the number of a root is not its CoreEntityType: %d", LawSpaceSpaceName.OwnerN)
	}
	for law, name := range lawIdentities {
		if back := law.Identity().Law(); back != law {
			t.Fatalf("%s does not survive its wire form: %+v", name, back)
		}
	}
	seen := map[string]bool{}
	for _, name := range lawIdentities {
		if seen[name] {
			t.Fatalf("%s is the identity of two constants", name)
		}
		seen[name] = true
	}
}

func TestAtLeavesItsReceiver(t *testing.T) {
	spec := At{}.F(4)
	a := spec.F(1).I(2)
	b := spec.F(1).K("PATH")
	want := []PathStep{
		{Kind: PathStepKind_PATH_STEP_KIND_FIELD, N: 4},
		{Kind: PathStepKind_PATH_STEP_KIND_FIELD, N: 1},
		{Kind: PathStepKind_PATH_STEP_KIND_INDEX, N: 2},
	}
	if !reflect.DeepEqual(a.Path().Steps, want) {
		t.Fatalf("a = %+v", a.Path().Steps)
	}
	if got := b.Path().Steps[2]; got.Kind != PathStepKind_PATH_STEP_KIND_MAP_KEY || string(got.Key) != "PATH" {
		t.Fatalf("b = %+v", got)
	}
	if len(spec.Path().Steps) != 1 {
		t.Fatalf("spec grew: %+v", spec.Path().Steps)
	}
}

func TestViolationsAddJoinsThePathsOfALaw(t *testing.T) {
	var vs Violations
	vs.Add(LawPortInRange, At{}.F(1))
	vs.Add(LawNameNotEmpty, At{}.F(2))
	vs.Add(LawPortInRange, At{}.F(3))
	if len(vs) != 2 || len(vs[0].Paths) != 2 || vs[0].Law.Law() != LawPortInRange {
		t.Fatalf("violations = %+v", vs)
	}
}

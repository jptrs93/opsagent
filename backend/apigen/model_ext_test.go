package apigen

import (
	"slices"
	"testing"
	"time"
)

func TestInstanceStatusBumpUpdatedAtUsesWallClock(t *testing.T) {
	previous := time.Now().Add(time.Hour)
	status := InstanceStatus{UpdatedAt: Some(previous)}

	status.BumpUpdatedAt()

	want := previous.Round(0).Add(time.Nanosecond)
	if !status.UpdatedAt.Value.Equal(want) {
		t.Fatalf("UpdatedAt = %v, want %v", status.UpdatedAt, want)
	}
	if status.UpdatedAt.Value != status.UpdatedAt.Value.Round(0) {
		t.Fatal("UpdatedAt retained a monotonic clock reading")
	}
}

// The rollup gates runner start, holds prepare-log streams open, and marks an
// instance quiescent. It is derived, so each stage pair must collapse to the
// PreparationStatus the rest of the engine expects.
func TestPreparerStatusRollup(t *testing.T) {
	cases := []struct {
		name   string
		status PreparerStatus
		want   PreparationStatus
	}{
		{"nothing started", PreparerStatus{}, PreparationStatus_PREPARATION_STATUS_UNSPECIFIED},
		{"resolving inputs", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_RESOLVING}, PreparationStatus_PREPARATION_STATUS_PREPARING},
		{"inputs failed", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_FAILED}, PreparationStatus_PREPARATION_STATUS_FAILED},
		{"between stages", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_READY}, PreparationStatus_PREPARATION_STATUS_PREPARING},
		{"building", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_READY, Image: Some(ImageStatus_IMAGE_STATUS_BUILDING)}, PreparationStatus_PREPARATION_STATUS_PREPARING},
		{"pulling", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_READY, Image: Some(ImageStatus_IMAGE_STATUS_PULLING)}, PreparationStatus_PREPARATION_STATUS_PULLING},
		{"downloading", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_READY, Image: Some(ImageStatus_IMAGE_STATUS_DOWNLOADING)}, PreparationStatus_PREPARATION_STATUS_DOWNLOADING},
		{"ready", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_READY, Image: Some(ImageStatus_IMAGE_STATUS_READY)}, PreparationStatus_PREPARATION_STATUS_READY},
		{"image failed", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_READY, Image: Some(ImageStatus_IMAGE_STATUS_FAILED)}, PreparationStatus_PREPARATION_STATUS_FAILED},
		// An input retry on an already-prepared instance must not demote the
		// rollup: the artifact is built and the runner gate reads the rollup.
		{"input retry keeps ready", PreparerStatus{Inputs: InputsStatus_INPUTS_STATUS_RESOLVING, Image: Some(ImageStatus_IMAGE_STATUS_READY)}, PreparationStatus_PREPARATION_STATUS_READY},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := tc.status.Rollup(); got != tc.want {
				t.Fatalf("Rollup() = %v, want %v", got, tc.want)
			}
		})
	}
}

func TestACloneMutationIsACreateWithASource(t *testing.T) {
	const typ = CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	entity := CoreEntity{Value: CoreEntityValueOneof{PlainValue: &PlainValue{ID: 9, SpaceID: 2, Fs: PlainValueFs{Key: "level"}, Value: "one"}}}
	clone := CloneMutationOf(typ, 9, 4, entity)
	if clone.Kind() != MutationKind_MUTATION_KIND_CLONE || clone.Verb() != AuthzVerb_AUTHZ_VERB_CREATE || clone.Type() != typ || clone.EntityID() != 9 {
		t.Fatalf("clone header: kind %v type %v id %d", clone.Kind(), clone.Type(), clone.EntityID())
	}
	if id, ok := clone.SourceID(); !ok || id != 4 {
		t.Fatalf("clone source = %d, %v", id, ok)
	}
	if e := clone.Entity(); e == nil || e.Value.PlainValue == nil || e.Value.PlainValue.Value != "one" {
		t.Fatalf("clone payload = %+v", e)
	}
	clone.Header.Version = 1
	decoded, err := DecodeMutation(clone.Encode())
	if err != nil {
		t.Fatal(err)
	}
	if id, ok := decoded.SourceID(); decoded.Kind() != MutationKind_MUTATION_KIND_CLONE || !ok || id != 4 || decoded.Verb() != AuthzVerb_AUTHZ_VERB_CREATE || decoded.Header.Version != 1 {
		t.Fatalf("decoded clone = %+v", decoded)
	}
	if err := decoded.Validate(); err != nil {
		t.Fatal(err)
	}
	if err := (&Mutation{Header: MutationHeader{EntityType: typ, EntityID: 9}, Body: MutationBody{Payload: Some(entity)}}).Validate(); err == nil {
		t.Fatal("a mutation whose header states no kind is valid")
	}
	for name, m := range map[string]Mutation{
		"create": CreateMutationOf(typ, 9, entity),
		"update": UpdateMutationOf(typ, 9, entity),
		"delete": DeleteMutationOf(typ, 9),
		"empty":  {},
	} {
		if id, ok := m.SourceID(); ok || id != 0 {
			t.Fatalf("%s names source %d", name, id)
		}
	}
	var none *Mutation
	if _, ok := none.SourceID(); ok {
		t.Fatal("a nil mutation names a source")
	}
	empty := &Mutation{}
	if empty.Kind() != MutationKind_MUTATION_KIND_UNSPECIFIED || empty.Entity() != nil {
		t.Fatalf("a mutation with no alternative reads as kind %v", empty.Kind())
	}
	updated, deleted := UpdateMutationOf(typ, 9, entity), DeleteMutationOf(typ, 9)
	if updated.Kind() != MutationKind_MUTATION_KIND_UPDATE || deleted.Kind() != MutationKind_MUTATION_KIND_DELETE {
		t.Fatal("update and delete lost their kind")
	}
}

func TestABlockYieldsCoreThenReportedMutations(t *testing.T) {
	status := CoreEntity{Value: CoreEntityValueOneof{NodeObservedStatus: &NodeObservedStatus{NodeID: 3}}}
	node := CoreEntity{Value: CoreEntityValueOneof{Node: &Node{ID: 3}}}
	b := &Block{
		BlockSeq: 5,
		Core: Some(StreamBlock{Events: []WriteEvent{
			{Header: UserAuthor(7).InUserSession(2).Header(10), Mutations: []Mutation{UpdateMutationOf(CoreEntityType_CORE_ENTITY_NODE, 3, node)}},
			{Header: NodeAuthor(1).Header(10), Mutations: []Mutation{DeleteMutationOf(CoreEntityType_CORE_ENTITY_INSTANCE, 8)}},
		}}),
		Reported: Some(StreamBlock{Events: []WriteEvent{
			{Header: NodeAuthor(3).Header(10), Mutations: []Mutation{UpdateMutationOf(CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, 3, status)}},
		}}),
	}
	var types []CoreEntityType
	for m := range b.Mutations() {
		types = append(types, m.Type())
	}
	want := []CoreEntityType{CoreEntityType_CORE_ENTITY_NODE, CoreEntityType_CORE_ENTITY_INSTANCE, CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS}
	if !slices.Equal(types, want) {
		t.Fatalf("mutations of the block = %v, want %v", types, want)
	}
	if !b.Has(CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS) || b.Has(CoreEntityType_CORE_ENTITY_DEPLOYMENT) {
		t.Fatal("Has does not report the types the block carries")
	}
	events := 0
	for e := range b.Events() {
		events++
		if author := e.Header.AuthorOf(); events == 1 && (author.User() != 7 || !author.Session.Present) {
			t.Fatalf("the first event is stated by %+v", author)
		}
	}
	if events != 3 {
		t.Fatalf("the block yields %d events, want 3", events)
	}
}

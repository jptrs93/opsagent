package apigen

import (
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

func TestACloneMutationReadsAsACreateWithASource(t *testing.T) {
	const typ = CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	entity := CoreEntity{Value: CoreEntityValueOneof{PlainValue: &PlainValue{ID: 9, SpaceID: 2, Fs: PlainValueFs{Key: "level"}, Value: "one"}}}
	clone := CloneMutationOf(typ, 9, 4, entity)
	if clone.Kind() != AuthzVerb_AUTHZ_VERB_CREATE || clone.Type() != typ || clone.EntityID() != 9 {
		t.Fatalf("clone envelope: kind %v type %v id %d", clone.Kind(), clone.Type(), clone.EntityID())
	}
	if id, ok := clone.SourceID(); !ok || id != 4 {
		t.Fatalf("clone source = %d, %v", id, ok)
	}
	if e := clone.Entity(); e == nil || e.Value.PlainValue == nil || e.Value.PlainValue.Value != "one" {
		t.Fatalf("clone payload = %+v", e)
	}
	if clone.Meta() != nil {
		t.Fatal("a clone carries meta before the reducer stamped it")
	}
	clone.SetMeta(EntityMeta{CreatedTime: 5, ValueVersion: 1})
	if meta := clone.Meta(); meta == nil || meta.CreatedTime != 5 || meta.ValueVersion != 1 {
		t.Fatalf("clone meta = %+v", meta)
	}
	decoded, err := DecodeCoreMutation(clone.Encode())
	if err != nil {
		t.Fatal(err)
	}
	if id, ok := decoded.SourceID(); decoded.Value.Clone == nil || !ok || id != 4 || decoded.Kind() != AuthzVerb_AUTHZ_VERB_CREATE || decoded.Meta() == nil {
		t.Fatalf("decoded clone = %+v", decoded)
	}
	if err := decoded.Validate(); err != nil {
		t.Fatal(err)
	}
	if err := (&CoreMutation{Value: CoreMutationValueOneof{Clone: &CloneMutation{EntityType: typ, EntityID: 9, Entity: entity}}}).Validate(); err == nil {
		t.Fatal("a clone that names no source is valid")
	}
	for name, m := range map[string]CoreMutation{
		"create": CreateMutationOf(typ, 9, entity),
		"update": UpdateMutationOf(typ, 9, entity),
		"delete": DeleteMutationOf(typ, 9),
		"empty":  {},
	} {
		if id, ok := m.SourceID(); ok || id != 0 {
			t.Fatalf("%s names source %d", name, id)
		}
	}
	var none *CoreMutation
	if _, ok := none.SourceID(); ok {
		t.Fatal("a nil mutation names a source")
	}
	empty := &CoreMutation{}
	if empty.Kind() != AuthzVerb_AUTHZ_VERB_UNSPECIFIED || empty.Entity() != nil || empty.Meta() != nil {
		t.Fatalf("a mutation with no alternative reads as kind %v", empty.Kind())
	}
	updated, deleted := UpdateMutationOf(typ, 9, entity), DeleteMutationOf(typ, 9)
	if updated.Kind() != AuthzVerb_AUTHZ_VERB_UPDATE || deleted.Kind() != AuthzVerb_AUTHZ_VERB_DELETE {
		t.Fatal("update and delete lost their kind")
	}
}

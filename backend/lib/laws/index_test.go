package laws

import (
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const deployment = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT

func TestADeltaLaysTheEntriesOfAWriteOverTheIndexAndLeavesItUntouched(t *testing.T) {
	x := NewIndex()
	volume := Key{Kind: Volume, A: 7}
	source, clone := Holder{deployment, 7}, Holder{deployment, 12}
	x.Set(source, []Key{volume, RefTo(apigen.CoreEntityType_CORE_ENTITY_SPACE, 2)})

	d := x.Delta()
	d.Set(clone, []Key{volume, RefTo(apigen.CoreEntityType_CORE_ENTITY_SPACE, 3)})
	d.Set(source, nil)

	if got := d.Holders(volume); !slices.Equal(got, []Holder{clone}) {
		t.Fatalf("holders of the volume in the delta = %v, want the clone alone", got)
	}
	if got := x.Holders(volume); !slices.Equal(got, []Holder{source}) {
		t.Fatalf("holders of the volume in the index = %v, want the source: the delta touched the index", got)
	}
	want := []Key{volume, RefTo(apigen.CoreEntityType_CORE_ENTITY_SPACE, 2), RefTo(apigen.CoreEntityType_CORE_ENTITY_SPACE, 3)}
	if got := d.Dirty(); !slices.Equal(got, want) {
		t.Fatalf("dirty keys = %v, want %v", got, want)
	}
}

func TestAnEntryThatAWriteKeepsIsNotDirty(t *testing.T) {
	x := NewIndex()
	h := Holder{deployment, 7}
	identity := Key{Kind: DeploymentIdentity, A: 1, B: 2, S: "api"}
	x.Set(h, []Key{identity, {Kind: Volume, A: 7}})
	d := x.Delta()
	d.Set(h, []Key{identity, {Kind: Volume, A: 7}})
	if got := d.Dirty(); len(got) != 0 {
		t.Fatalf("dirty keys = %v, want none", got)
	}
	if got := d.Holders(identity); !slices.Equal(got, []Holder{h}) {
		t.Fatalf("holders = %v, want the deployment once", got)
	}
}

func TestSetReplacesTheEntriesOfAHolder(t *testing.T) {
	x := NewIndex()
	h := Holder{deployment, 7}
	x.Set(h, []Key{{Kind: Volume, A: 7}})
	x.Set(h, []Key{{Kind: Volume, A: 9}})
	if got := x.Holders(Key{Kind: Volume, A: 7}); len(got) != 0 {
		t.Fatalf("holders of the old volume = %v, want none", got)
	}
	x.Set(h, nil)
	if len(x.holders) != 0 || len(x.keys) != 0 {
		t.Fatalf("index after the holder is removed = %v %v, want empty", x.holders, x.keys)
	}
}

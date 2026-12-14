package webuihandler

import (
	"path/filepath"
	"reflect"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestUserWritersPublishSequencedPersistedState(t *testing.T) {
	s := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	sub, unsub := state.SubscribeBlocks(s)
	defer unsub()
	check := func() {
		t.Helper()
		block := <-sub
		statetest.AssertBlockMatchesLog(t, s, block)
		live := statetest.Live(t, s.Queries(), apigen.CoreEntityType_CORE_ENTITY_USER)
		ms := slices.Collect(block.Mutations())
		if len(ms) != 1 || ms[0].Type() != apigen.CoreEntityType_CORE_ENTITY_USER {
			t.Fatalf("user publication must carry exactly one user mutation: %+v", ms)
		}
		if got := ms[0].Entity(); !reflect.DeepEqual(got, live[ms[0].EntityID()]) {
			t.Fatal("user publication differs from persisted public state")
		}
	}
	statetest.WriteUser(s, &apigen.User{ID: 1, Name: apigen.Some("user")})
	check()
	if err := users.UpdateMatching(s, func(u *apigen.User) bool { return u.ID == 1 }, func(u *apigen.User) { u.Name = apigen.Some("renamed") }); err != nil {
		t.Fatal(err)
	}
	check()
	if user, err := users.ByID(s.Queries(), 1); err != nil || user.Name.Value != "renamed" {
		t.Fatalf("user after update = %+v, %v", user, err)
	}
}

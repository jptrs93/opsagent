package apigen

import (
	"reflect"
	"testing"
)

func TestContextAuthor(t *testing.T) {
	cases := []struct {
		name string
		ctx  Context
		want Author
	}{
		{"no session", Context{}, RootKeyAuthor(0)},
		{"user session", Context{User: &User{ID: 7}, SessionEntityID: 4}, UserAuthor(7).InUserSession(4)},
		{"agent session", Context{User: &User{ID: 7}, Delegated: true, SessionEntityID: 9}, UserAuthor(7).InAgentSession(9)},
		{"user with no session entity", Context{User: &User{ID: 7}}, UserAuthor(7)},
	}
	for _, c := range cases {
		if got := c.ctx.Author(); !reflect.DeepEqual(got, c.want) {
			t.Errorf("%s: got %+v, want %+v", c.name, got, c.want)
		}
	}
}

func TestALockedUserReachesOnlyRoutesOpenToIt(t *testing.T) {
	locked := Context{User: &User{ID: 7, Status: UserStatus_USER_STATUS_UNAPPROVED_LOCKED}}
	active := Context{User: &User{ID: 7, Status: UserStatus_USER_STATUS_ACTIVE}}
	if !locked.Locked() || active.Locked() {
		t.Fatalf("locked = %v, active = %v", locked.Locked(), active.Locked())
	}
	full := AccessPolicy{PolicyType: AccessPolicyType_ANY_OF, Scopes: []string{"full"}}
	both := AccessPolicy{PolicyType: AccessPolicyType_ANY_OF, Scopes: []string{"full", "locked"}}
	if full.CanAccess(active.PolicyLabel()) != nil || both.CanAccess(active.PolicyLabel()) != nil {
		t.Fatal("an active user is refused a route")
	}
	if full.CanAccess(locked.PolicyLabel()) == nil {
		t.Fatal("a locked user reaches a route that is not open to it")
	}
	if err := both.CanAccess(locked.PolicyLabel()); err != nil {
		t.Fatalf("a locked user is refused a route open to it: %v", err)
	}
}

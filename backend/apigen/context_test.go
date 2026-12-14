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

func TestPolicyLabels(t *testing.T) {
	full := AccessPolicy{PolicyType: AccessPolicyType_ANY_OF, Scopes: []string{"full"}}
	user := Context{User: &User{ID: 7, Status: UserStatus_USER_STATUS_ACTIVE}}
	instance := Context{Account: &ServiceAccount{ID: 7}}
	if full.CanAccess(user.PolicyLabel()) != nil || full.CanAccess(instance.PolicyLabel()) == nil {
		t.Fatal("full routes admit users only")
	}
}

package webuihandler

import (
	"errors"
	"testing"

	"github.com/jptrs93/goutil/authu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/grants"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const testUserPassword = "correct horse battery"

// setupAuth wires authz and gives the test user a password.
func setupAuth(t *testing.T, h *Handler, user *apigen.User) {
	t.Helper()
	authzService, err := grants.Open(h.Store)
	if err != nil {
		t.Fatalf("grants.Open: %v", err)
	}
	h.Authz = authzService
	if user != nil {
		setPassword(t, h, user.ID, testUserPassword)
	}
}

func setPassword(t *testing.T, h *Handler, userID uint64, password string) {
	t.Helper()
	hash, err := authu.HashPassword(password)
	if err != nil {
		t.Fatalf("HashPassword: %v", err)
	}
	if _, err := users.Update(h.Store, userID, h.Store.Self(), func(u *apigen.User) error {
		u.PasswordHash = apigen.Some(hash)
		return nil
	}); err != nil {
		t.Fatalf("set password: %v", err)
	}
}

func setRequirePasskey(t *testing.T, h *Handler, on bool) {
	t.Helper()
	settings := h.SystemConfig.Snapshot().Settings
	settings.Auth.RequirePasskey = systemconfig.BoolLiteral(on)
	if err := h.SystemConfig.UpdateSettingsInternal(settings); err != nil {
		t.Fatalf("UpdateSettings: %v", err)
	}
}

func TestPasswordLoginUsesTheUsersOwnPassword(t *testing.T) {
	h, user := newAuthTestHandler(t)
	setupAuth(t, h, user)
	methods, err := h.GetV1AuthMethods(apigen.Context{})
	if err != nil || methods.RequirePasskey || methods.LocalCaAvailable {
		t.Fatalf("methods = %+v, err %v; want password sign-in on and no local CA", methods, err)
	}

	// Padded stored name, padded input: both sides trim.
	users.UpdateMatching(h.Store, func(u *apigen.User) bool { return u.ID == user.ID }, func(u *apigen.User) {
		u.Name = apigen.Some(" operator ")
	})
	res, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: " operator ", Password: testUserPassword})
	if err != nil {
		t.Fatalf("PostV1AuthPasswordLogin: %v", err)
	}
	if res.UserID != user.ID || res.Status != apigen.UserStatus_USER_STATUS_ACTIVE || res.Name != " operator " {
		t.Fatalf("login response = %+v, want a session of the active user %d", res, user.ID)
	}
	if _, err := h.verifyToken(res.Token); err != nil {
		t.Fatalf("issued token does not verify: %v", err)
	}
	if sessions, _ := users.ListUserSessions(h.Store.Queries(), user.ID); len(sessions) != 1 {
		t.Fatalf("user sessions = %d, want 1", len(sessions))
	}

	// Nothing is created on the fly any more, and a user without a password
	// cannot use the route.
	statetest.WriteUser(h.Store, &apigen.User{ID: 2, Name: apigen.Some("passkey-only")})
	for _, tc := range []struct {
		name, user, password string
		want                 error
	}{
		{"wrong password", "operator", "not the password", InvalidPasswordLoginErr},
		{"empty password", "operator", "", InvalidPasswordLoginErr},
		{"unknown user", "newcomer", testUserPassword, InvalidPasswordLoginErr},
		{"user without a password", "passkey-only", testUserPassword, InvalidPasswordLoginErr},
		{"empty username", "", testUserPassword, UsernameRequiredErr},
	} {
		_, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: tc.user, Password: tc.password})
		if !errors.Is(err, tc.want) {
			t.Fatalf("%s: err = %v, want %v", tc.name, err, tc.want)
		}
	}
	if _, err := users.ByName(h.Store.Queries(), "newcomer"); !errors.Is(err, users.ErrNotFound) {
		t.Fatalf("a failed login must not create a user: %v", err)
	}
}

func TestRequirePasskeyTurnsPasswordLoginOff(t *testing.T) {
	h, user := newAuthTestHandler(t)
	setupAuth(t, h, user)
	setRequirePasskey(t, h, true)
	methods, err := h.GetV1AuthMethods(apigen.Context{})
	if err != nil || !methods.RequirePasskey {
		t.Fatalf("methods = %+v, err %v; want require_passkey", methods, err)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "operator", Password: testUserPassword}); !errors.Is(err, PasskeyRequiredErr) {
		t.Fatalf("login err = %v, want PasskeyRequiredErr", err)
	}
	setRequirePasskey(t, h, false)
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "operator", Password: testUserPassword}); err != nil {
		t.Fatalf("login after turning the setting off: %v", err)
	}
}

func TestPasskeyEndpointsReportUnavailableWithoutService(t *testing.T) {
	h, user := newAuthTestHandler(t)
	methods, err := h.GetV1AuthMethods(apigen.Context{})
	if err != nil || methods.PasskeyLoginEnabled {
		t.Fatalf("methods = %+v, err %v; want passkeys reported unavailable when no service is wired", methods, err)
	}
	if _, err := h.PostV1AuthPasskeyLoginStart(apigen.Context{}); !errors.Is(err, PasskeysUnavailableErr) {
		t.Fatalf("login start err = %v, want PasskeysUnavailableErr", err)
	}
	if _, err := h.PostV1AuthPasskeyRegisterStart(apigen.Context{User: user}); !errors.Is(err, PasskeysUnavailableErr) {
		t.Fatalf("register start err = %v, want PasskeysUnavailableErr", err)
	}
}

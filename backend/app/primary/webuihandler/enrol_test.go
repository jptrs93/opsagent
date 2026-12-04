package webuihandler

import (
	"errors"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	unapproved = apigen.UserStatus_USER_STATUS_UNAPPROVED_LOCKED
	recovering = apigen.UserStatus_USER_STATUS_RECOVERING_LOCKED
	active     = apigen.UserStatus_USER_STATUS_ACTIVE
)

func adminGrantSource() apigen.AuthzGrantSource { return clusterAdminTemplate }

// newEnrolHandler is a handler with a root key, a cluster admin (user 1)
// and a user with no grant (user 2), each with a password.
func newEnrolHandler(t *testing.T) (h *Handler, rootKey string, admin, plain apigen.Context) {
	t.Helper()
	h, user := newAuthTestHandler(t)
	setupAuth(t, h, user)
	rootKey, err := h.Secrets.RotateRootKey(h.Store.Self())
	if err != nil {
		t.Fatalf("RotateRootKey: %v", err)
	}
	if _, err := seedGrant(h.Store, clusterAdminGrant(user.ID), h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	statetest.WriteUser(h.Store, &apigen.User{ID: 2, Name: apigen.Some("plain")})
	setPassword(t, h, 2, testUserPassword)
	return h, rootKey, h.operatorCtx(t, user), h.operatorCtx(t, &apigen.User{ID: 2})
}

// nextBlock is the next block the engine publishes, as its mutation types
// and the header of its one event of a user, an invite, a recovery or the
// root key.
func nextBlock(t *testing.T, sub <-chan *apigen.Block) ([]apigen.CoreEntityType, apigen.EventHeader) {
	t.Helper()
	select {
	case published := <-sub:
		var types []apigen.CoreEntityType
		for _, m := range slices.Collect(published.Mutations()) {
			types = append(types, m.Type())
		}
		events := slices.Collect(published.Events())
		if len(events) != 1 {
			t.Fatalf("the block holds %d events, want 1", len(events))
		}
		return types, events[0].Header
	case <-time.After(5 * time.Second):
		t.Fatal("no block was published")
		return nil, apigen.EventHeader{}
	}
}

func (h *Handler) mustInvite(t *testing.T, admin apigen.Context, req apigen.UserInviteCreateRequest) *apigen.UserLinkCreated {
	t.Helper()
	created, err := h.PostV1UserInvitesCreate(admin, &req)
	if err != nil {
		t.Fatalf("PostV1UserInvitesCreate: %v", err)
	}
	if !strings.HasPrefix(created.Token, inviteTokenKind) {
		t.Fatalf("token %q does not carry the invite prefix", created.Token)
	}
	return created
}

func (h *Handler) mustAccept(t *testing.T, token, name string) (*apigen.LoginResponse, apigen.Context) {
	t.Helper()
	res, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: token, Name: name, Password: apigen.Some(testUserPassword)})
	if err != nil {
		t.Fatalf("PostV1AuthInviteAccept: %v", err)
	}
	ctx, err := h.verifyToken(res.Token)
	if err != nil {
		t.Fatalf("the session of the invited user does not verify: %v", err)
	}
	return res, ctx
}

func heldUsers(t *testing.T, h *Handler, ctx apigen.Context) map[uint64]*apigen.CoreEntity {
	t.Helper()
	return visibleOpening(t, h, ctx)[apigen.CoreEntityType_CORE_ENTITY_USER]
}

func TestRootKeyCreatesAClusterAdminInOneWrite(t *testing.T) {
	h, user := newAuthTestHandler(t)
	setupAuth(t, h, user)
	create := func(key, name string, password apigen.Maybe[string]) (*apigen.LoginResponse, error) {
		return h.PostV1RootAdminsCreate(bg(), &apigen.RootAdminCreateRequest{RootKey: key, Name: name, Password: password})
	}
	if _, err := create("anything", "alice", apigen.Some(testUserPassword)); !errors.Is(err, NoRootKeyErr) {
		t.Fatalf("with no root key err = %v, want NoRootKeyErr", err)
	}
	rootKey, err := h.Secrets.RotateRootKey(h.Store.Self())
	if err != nil {
		t.Fatal(err)
	}
	if _, err := create(rootKey+"A", "alice", apigen.Some(testUserPassword)); !errors.Is(err, InvalidRootKeyErr) {
		t.Fatalf("wrong root key err = %v, want InvalidRootKeyErr", err)
	}
	if _, err := create(rootKey, "alice", apigen.Maybe[string]{}); !errors.Is(err, PasswordRequiredErr) {
		t.Fatalf("no password err = %v, want PasswordRequiredErr", err)
	}
	if _, err := create(rootKey, "  ", apigen.Some(testUserPassword)); !errors.Is(err, UsernameRequiredErr) {
		t.Fatalf("no name err = %v, want UsernameRequiredErr", err)
	}
	if _, err := create(rootKey, "operator", apigen.Some(testUserPassword)); !errors.Is(err, UserNameTakenErr) {
		t.Fatalf("taken name err = %v, want UserNameTakenErr", err)
	}

	sub, unsub := state.SubscribeBlocks(h.Store)
	defer unsub()
	res, err := create(strings.ToLower(rootKey), " alice ", apigen.Some(testUserPassword))
	if err != nil {
		t.Fatalf("PostV1RootAdminsCreate: %v", err)
	}
	types, header := nextBlock(t, sub)
	if !slices.Equal(types, []apigen.CoreEntityType{apigen.CoreEntityType_CORE_ENTITY_USER, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT}) {
		t.Fatalf("one block must carry the user and its grant, got %v", types)
	}
	if header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_ROOT_KEY || header.Session.Present {
		t.Fatalf("the write is stated by the root key with no session, got %+v", header)
	}
	if res.Status != active || res.Name != "alice" || !h.Authz.IsAdmin(res.UserID) {
		t.Fatalf("response = %+v, admin %v; want an active cluster admin", res, h.Authz.IsAdmin(res.UserID))
	}
	ctx, err := h.verifyToken(res.Token)
	if err != nil || ctx.Locked() || ctx.User.ID != res.UserID {
		t.Fatalf("the session of the new admin = %+v, %v", ctx, err)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "alice", Password: testUserPassword}); err != nil {
		t.Fatalf("the new admin signs in with its password: %v", err)
	}

	listed, err := h.PostV1RootAdminsList(bg(), &apigen.RootAdminListRequest{RootKey: rootKey})
	if err != nil || len(listed.Items) != 1 || listed.Items[0].UserID != res.UserID || listed.Items[0].Name != "alice" {
		t.Fatalf("admins = %+v, %v; want the one admin", listed, err)
	}
	if _, err := h.PostV1RootAdminsList(bg(), &apigen.RootAdminListRequest{RootKey: "no"}); !errors.Is(err, InvalidRootKeyErr) {
		t.Fatalf("list with a wrong key err = %v", err)
	}

	// With a passkey required the page registers one in the session, so no
	// password is asked for.
	setRequirePasskey(t, h, true)
	bob, err := create(rootKey, "bob", apigen.Maybe[string]{})
	if err != nil || bob.Status != active {
		t.Fatalf("create with a passkey required = %+v, %v", bob, err)
	}
}

func TestRootKeyRecoversOnlyAClusterAdmin(t *testing.T) {
	h, rootKey, admin, _ := newEnrolHandler(t)
	users.UpdateMatching(h.Store, func(u *apigen.User) bool { return u.ID == 1 }, func(u *apigen.User) {
		users.SetCredential(u, []byte("cred"), []byte("{}"), time.Now())
	})
	if err := h.agentSessions().InsertAgentSession(agentsessions.Record{ID: "held", UserID: 1, CreatedAt: time.Now(), ExpiresAt: time.Now().Add(time.Hour), Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED}, h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	recoverAs := func(userID uint64) (*apigen.LoginResponse, error) {
		return h.PostV1RootAdminsRecover(bg(), &apigen.RootAdminRecoverRequest{RootKey: rootKey, UserID: userID, Password: apigen.Some("a new password")})
	}
	for _, id := range []uint64{2, 999} {
		if _, err := recoverAs(id); !errors.Is(err, RootKeyNotAdminErr) {
			t.Fatalf("recover user %d err = %v, want RootKeyNotAdminErr", id, err)
		}
	}
	if _, err := h.PostV1RootAdminsRecover(bg(), &apigen.RootAdminRecoverRequest{RootKey: "wrong", UserID: 1, Password: apigen.Some("a new password")}); !errors.Is(err, InvalidRootKeyErr) {
		t.Fatalf("wrong key err = %v", err)
	}

	sub, unsub := state.SubscribeBlocks(h.Store)
	defer unsub()
	res, err := recoverAs(1)
	if err != nil {
		t.Fatalf("PostV1RootAdminsRecover: %v", err)
	}
	types, header := nextBlock(t, sub)
	if header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_ROOT_KEY || types[0] != apigen.CoreEntityType_CORE_ENTITY_USER ||
		!slices.Contains(types, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION) || !slices.Contains(types, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION) {
		t.Fatalf("the root key writes the user and ends its sessions in one block, got %v by %+v", types, header)
	}
	if res.Status != active || res.UserID != 1 {
		t.Fatalf("response = %+v, want an active session of the admin", res)
	}
	if _, err := h.verifyToken(admin.Token); !errors.Is(err, InvalidAuthTokenErr) {
		t.Fatalf("the session the admin held still verifies: %v", err)
	}
	if rec, err := h.agentSessions().FetchAgentSession("held"); err != nil || rec.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED {
		t.Fatalf("agent session after recovery = %+v, %v; want revoked", rec, err)
	}
	if u, _ := users.ByID(h.Store.Queries(), 1); len(u.Authentication.Credentials) != 0 {
		t.Fatalf("passkeys after recovery = %d, want none", len(u.Authentication.Credentials))
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "operator", Password: testUserPassword}); !errors.Is(err, InvalidPasswordLoginErr) {
		t.Fatalf("the old password still signs in: %v", err)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "operator", Password: "a new password"}); err != nil {
		t.Fatalf("the new password does not sign in: %v", err)
	}
}

func TestInviteMakesALockedUserUntilAnAdminApproves(t *testing.T) {
	h, _, admin, plain := newEnrolHandler(t)
	if _, err := h.PostV1UserInvitesCreate(plain, &apigen.UserInviteCreateRequest{}); !errors.Is(err, AdminOnlyErr) {
		t.Fatalf("a user who is no admin creates an invite: %v", err)
	}
	invite := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{Label: " new hires ", MaxUses: apigen.Some[uint32](1), Grants: []apigen.AuthzGrantSource{adminGrantSource()}})
	if until := time.Until(invite.ExpiresAt); until > 7*24*time.Hour || until < 7*24*time.Hour-time.Minute {
		t.Fatalf("expiry in %v, want about 7 days", until)
	}
	if info, err := h.PostV1AuthLinkInfo(bg(), &apigen.LinkInfoRequest{Token: invite.Token}); err != nil || info.UserName.Present {
		t.Fatalf("link info = %+v, %v", info, err)
	}

	sub, unsub := state.SubscribeBlocks(h.Store)
	defer unsub()
	res, carol := h.mustAccept(t, invite.Token, " carol ")
	types, header := nextBlock(t, sub)
	if !slices.Equal(types, []apigen.CoreEntityType{apigen.CoreEntityType_CORE_ENTITY_USER, apigen.CoreEntityType_CORE_ENTITY_USER_INVITE}) {
		t.Fatalf("one block must carry the user and the use of the invite, got %v", types)
	}
	if header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER_INVITE || header.Author != invite.ID || header.Session.Present {
		t.Fatalf("the write is stated by the invite, got %+v", header)
	}
	if res.Status != unapproved || res.Name != "carol" || !carol.Locked() {
		t.Fatalf("response = %+v, locked %v; want a locked user", res, carol.Locked())
	}
	if stored, _ := users.ByID(h.Store.Queries(), res.UserID); stored.Status != unapproved || stored.Invite.Value != invite.ID || !stored.PasswordHash.Present {
		t.Fatalf("stored user = %+v", stored)
	}
	if h.Authz.IsAdmin(res.UserID) {
		t.Fatal("the grants an invite offers were given before an approval")
	}

	if own, err := h.GetV1Account(admin); err != nil || !own.ClusterAdmin {
		t.Fatalf("account of the admin = %+v, %v; want it stated as a cluster admin", own, err)
	}
	if own, err := h.GetV1Account(plain); err != nil || own.ClusterAdmin {
		t.Fatalf("account of a user with no grant = %+v, %v", own, err)
	}
	// A locked user reaches its account and nothing else.
	if err := fullSessionPolicy.CanAccess(carol.Locked()); err == nil {
		t.Fatal("a locked user passed the policy of an ordinary route")
	}
	if view, err := h.GetV1Account(carol); err != nil || view.Status != unapproved || view.UserID != res.UserID {
		t.Fatalf("account of the locked user = %+v, %v", view, err)
	}
	if current, err := h.GetV1AuthCurrentSession(carol); err != nil || current.Status != unapproved {
		t.Fatalf("current session of the locked user = %+v, %v", current, err)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "carol", Password: testUserPassword}); err != nil {
		t.Fatalf("a locked user signs in to see that it waits: %v", err)
	}

	// The invite allowed one user.
	if _, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: invite.Token, Name: "dave", Password: apigen.Some(testUserPassword)}); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("a second use err = %v, want LinkInvalidErr", err)
	}
	if _, err := h.PostV1AuthLinkInfo(bg(), &apigen.LinkInfoRequest{Token: invite.Token}); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("link info of a used invite err = %v", err)
	}

	// Admins see the invite, with no token hash, and the locked user. The
	// others see neither.
	invites := visibleOpening(t, h, admin)[apigen.CoreEntityType_CORE_ENTITY_USER_INVITE]
	if held := invites[invite.ID]; held == nil || held.Value.UserInvite.TokenHash.Present || held.Value.UserInvite.Uses != 1 || held.Value.UserInvite.Label != "new hires" || len(held.Value.UserInvite.Grants) != 1 {
		t.Fatalf("the admin holds invite %+v", held)
	}
	if heldUsers(t, h, admin)[res.UserID] == nil {
		t.Fatal("the admin does not see the locked user")
	}
	opening := visibleOpening(t, h, plain)
	if len(opening[apigen.CoreEntityType_CORE_ENTITY_USER_INVITE]) != 0 || opening[apigen.CoreEntityType_CORE_ENTITY_USER][res.UserID] != nil {
		t.Fatal("a user who is no admin sees an invite or a locked user")
	}

	// The approver gives the grants; the invite only offered some.
	rule := ruleSource(allowRule(apigen.AuthzSelector{Permissions: exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW), Spaces: exactSpaces(0),
		EntityTypes: exactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER), EntityRefs: allEntityRefs()}))
	approve := &apigen.UserApproveRequest{UserID: res.UserID, Grants: []apigen.AuthzGrantSource{rule}}
	if _, err := h.PostV1UsersApprove(plain, approve); !errors.Is(err, AdminOnlyErr) {
		t.Fatalf("a user who is no admin approves: %v", err)
	}
	if _, err := h.PostV1UsersApprove(carol, approve); err == nil {
		t.Fatal("a locked user approved itself")
	}
	receipt, err := h.PostV1UsersApprove(admin, approve)
	if err != nil {
		t.Fatalf("PostV1UsersApprove: %v", err)
	}
	if u := writtenEntity(receipt, apigen.CoreEntityType_CORE_ENTITY_USER); u == nil || u.entity.Value.User.Status != active || u.meta.Authorship.User() != 1 {
		t.Fatalf("receipt = %+v, want the active user written by the admin", receipt)
	}
	var given int
	for _, g := range heldGrants(t, h, admin) {
		if slices.Contains(g.Users.ExactUsers.Value.Values, res.UserID) {
			given++
			if g.Grant.Value.Rule == nil {
				t.Fatalf("the user was given %+v, want the rule the approver chose", g.Grant)
			}
		}
	}
	if given != 1 || h.Authz.IsAdmin(res.UserID) {
		t.Fatalf("grants of the approved user = %d, admin %v", given, h.Authz.IsAdmin(res.UserID))
	}
	if again, err := h.verifyToken(res.Token); err != nil || again.Locked() {
		t.Fatalf("the session of the approved user = locked %v, %v", again.Locked(), err)
	}
	if heldUsers(t, h, plain)[res.UserID] == nil {
		t.Fatal("an approved user is not seen by the others")
	}
	if _, err := h.PostV1UsersApprove(admin, &apigen.UserApproveRequest{UserID: res.UserID}); !errors.Is(err, UserNotLockedErr) {
		t.Fatalf("approving an active user err = %v, want UserNotLockedErr", err)
	}
	if _, err := h.PostV1UsersApprove(admin, &apigen.UserApproveRequest{UserID: 999}); !errors.Is(err, UserNotFoundErr) {
		t.Fatalf("approving an unknown user err = %v", err)
	}
}

func TestInviteRefusals(t *testing.T) {
	h, _, admin, plain := newEnrolHandler(t)
	for _, bad := range []apigen.UserInviteCreateRequest{{ExpiresInDays: apigen.Some[uint32](0)}, {ExpiresInDays: apigen.Some[uint32](366)}} {
		if _, err := h.PostV1UserInvitesCreate(admin, &bad); !errors.Is(err, InviteExpiryErr) {
			t.Fatalf("invite lasting %d days err = %v", bad.ExpiresInDays.Value, err)
		}
	}
	if _, err := h.PostV1UserInvitesCreate(admin, &apigen.UserInviteCreateRequest{MaxUses: apigen.Some[uint32](0)}); !errors.Is(err, InviteMaxUsesErr) {
		t.Fatalf("invite for no user err = %v", err)
	}
	if _, err := h.PostV1UserInvitesCreate(admin, &apigen.UserInviteCreateRequest{Grants: []apigen.AuthzGrantSource{templateSource(999)}}); err == nil {
		t.Fatal("an invite offering a grant of an unknown role was created")
	}

	open := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{ExpiresInDays: apigen.Some[uint32](30)})
	if until := time.Until(open.ExpiresAt); until < 29*24*time.Hour {
		t.Fatalf("expiry in %v, want about 30 days", until)
	}
	accept := func(token, name string, password apigen.Maybe[string]) error {
		_, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: token, Name: name, Password: password})
		return err
	}
	if err := accept(open.Token, "plain", apigen.Some(testUserPassword)); !errors.Is(err, UserNameTakenErr) {
		t.Fatalf("taken name err = %v", err)
	}
	if err := accept(open.Token, "erin", apigen.Some("short")); !errors.Is(err, PasswordWeakErr) {
		t.Fatalf("short password err = %v", err)
	}
	if err := accept(open.Token, "erin", apigen.Maybe[string]{}); !errors.Is(err, PasswordRequiredErr) {
		t.Fatalf("no password err = %v", err)
	}
	if err := accept(open.Token+"x", "erin", apigen.Some(testUserPassword)); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("wrong secret err = %v", err)
	}
	for _, token := range []string{"", "i_", "i_999.secret", "i_x.secret", "u_1.secret", "r_1.secret"} {
		if err := accept(token, "erin", apigen.Some(testUserPassword)); !errors.Is(err, LinkInvalidErr) {
			t.Fatalf("token %q err = %v, want LinkInvalidErr", token, err)
		}
		if _, err := h.PostV1AuthLinkInfo(bg(), &apigen.LinkInfoRequest{Token: token}); !errors.Is(err, LinkInvalidErr) {
			t.Fatalf("link info of token %q err = %v", token, err)
		}
	}
	// An invite with no limit makes many users.
	for _, name := range []string{"erin", "frank"} {
		if err := accept(open.Token, name, apigen.Some(testUserPassword)); err != nil {
			t.Fatalf("accept as %s: %v", name, err)
		}
	}

	var expiredToken string
	hashOf, err := linkToken(inviteTokenKind, &expiredToken)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := users.CreateInvite(h.Store, admin.Author(), apigen.UserInvite{ExpiresAt: time.Now().Add(-time.Minute)}, hashOf); err != nil {
		t.Fatal(err)
	}
	if err := accept(expiredToken, "gina", apigen.Some(testUserPassword)); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("expired invite err = %v", err)
	}

	if _, err := h.PostV1UserInvitesRevoke(plain, &apigen.UserInviteRevokeRequest{InviteID: open.ID}); !errors.Is(err, AdminOnlyErr) {
		t.Fatalf("a user who is no admin revokes: %v", err)
	}
	if _, err := h.PostV1UserInvitesRevoke(admin, &apigen.UserInviteRevokeRequest{InviteID: 999}); !errors.Is(err, LinkNotFoundErr) {
		t.Fatalf("revoking an unknown invite err = %v", err)
	}
	receipt, err := h.PostV1UserInvitesRevoke(admin, &apigen.UserInviteRevokeRequest{InviteID: open.ID})
	if err != nil {
		t.Fatalf("PostV1UserInvitesRevoke: %v", err)
	}
	if held := writtenEntity(receipt, apigen.CoreEntityType_CORE_ENTITY_USER_INVITE); held == nil || !held.entity.Value.UserInvite.RevokedAt.Present || held.entity.Value.UserInvite.Uses != 2 {
		t.Fatalf("receipt = %+v, want the revoked invite with its two uses", receipt)
	}
	if err := accept(open.Token, "gina", apigen.Some(testUserPassword)); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("revoked invite err = %v", err)
	}
	// The users a revoked invite made stay.
	if _, err := users.ByName(h.Store.Queries(), "erin"); err != nil {
		t.Fatalf("a user of the revoked invite is gone: %v", err)
	}
}

func TestRejectDeletesAUserWhoWasNeverApproved(t *testing.T) {
	h, _, admin, plain := newEnrolHandler(t)
	invite := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{})
	res, carol := h.mustAccept(t, invite.Token, "carol")
	held, _ := h.mustAccept(t, invite.Token, "held")

	if err := h.PostV1UsersReject(plain, &apigen.UserRejectRequest{UserID: res.UserID}); !errors.Is(err, AdminOnlyErr) {
		t.Fatalf("a user who is no admin rejects: %v", err)
	}
	if err := h.PostV1UsersReject(admin, &apigen.UserRejectRequest{UserID: 2}); !errors.Is(err, UserNotInvitedErr) {
		t.Fatalf("rejecting an active user err = %v, want UserNotInvitedErr", err)
	}
	if err := h.PostV1UsersReject(admin, &apigen.UserRejectRequest{UserID: 999}); !errors.Is(err, UserNotFoundErr) {
		t.Fatalf("rejecting an unknown user err = %v", err)
	}
	if _, err := seedGrant(h.Store, clusterAdminGrant(held.UserID), admin.Author()); err != nil {
		t.Fatal(err)
	}
	if err := h.PostV1UsersReject(admin, &apigen.UserRejectRequest{UserID: held.UserID}); !errors.Is(err, UserHoldsGrantsErr) {
		t.Fatalf("rejecting a user a grant names err = %v, want UserHoldsGrantsErr", err)
	}

	if err := h.PostV1UsersReject(admin, &apigen.UserRejectRequest{UserID: res.UserID}); err != nil {
		t.Fatalf("PostV1UsersReject: %v", err)
	}
	if _, err := users.ByID(h.Store.Queries(), res.UserID); !errors.Is(err, users.ErrNotFound) {
		t.Fatalf("the rejected user remains: %v", err)
	}
	if _, err := h.verifyToken(carol.Token); !errors.Is(err, InvalidAuthTokenErr) {
		t.Fatalf("the session of the rejected user still verifies: %v", err)
	}
	if sessions, _ := users.ListUserSessions(h.Store.Queries(), res.UserID); len(sessions) != 0 {
		t.Fatalf("sessions of the rejected user = %d, want none", len(sessions))
	}
	// The name is free again.
	h.mustAccept(t, invite.Token, "carol")
}

func TestRecoverySetsNewCredentialsAndLocksUntilApproved(t *testing.T) {
	h, _, admin, plain := newEnrolHandler(t)
	if _, err := seedGrant(h.Store, ruleGrant(2, allowRule(apigen.AuthzSelector{Permissions: exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW), Spaces: exactSpaces(0),
		EntityTypes: exactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER), EntityRefs: allEntityRefs()})), h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	users.UpdateMatching(h.Store, func(u *apigen.User) bool { return u.ID == 2 }, func(u *apigen.User) {
		users.SetCredential(u, []byte("cred"), []byte("{}"), time.Now())
	})
	if err := h.agentSessions().InsertAgentSession(agentsessions.Record{ID: "held", UserID: 2, CreatedAt: time.Now(), ExpiresAt: time.Now().Add(time.Hour), Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED}, h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	invite := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{})
	waiting, _ := h.mustAccept(t, invite.Token, "waiting")

	if _, err := h.PostV1UserRecoveriesCreate(plain, &apigen.UserRecoveryCreateRequest{UserID: 2}); !errors.Is(err, AdminOnlyErr) {
		t.Fatalf("a user who is no admin creates a recovery: %v", err)
	}
	if _, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: 999}); !errors.Is(err, UserNotFoundErr) {
		t.Fatalf("recovery of an unknown user err = %v", err)
	}
	if _, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: waiting.UserID}); !errors.Is(err, UserUnapprovedErr) {
		t.Fatalf("recovery of a user who was never approved err = %v", err)
	}
	revoked, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: 2})
	if err != nil {
		t.Fatalf("PostV1UserRecoveriesCreate: %v", err)
	}
	if _, err := h.PostV1UserRecoveriesRevoke(admin, &apigen.UserRecoveryRevokeRequest{RecoveryID: revoked.ID}); err != nil {
		t.Fatalf("PostV1UserRecoveriesRevoke: %v", err)
	}
	redeem := func(token string) (*apigen.LoginResponse, error) {
		return h.PostV1AuthRecoveryRedeem(bg(), &apigen.RecoveryRedeemRequest{Token: token, Password: apigen.Some("a new password")})
	}
	if _, err := redeem(revoked.Token); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("a revoked recovery err = %v, want LinkInvalidErr", err)
	}

	recovery, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: 2})
	if err != nil || !strings.HasPrefix(recovery.Token, recoveryTokenKind) {
		t.Fatalf("recovery = %+v, %v", recovery, err)
	}
	if until := time.Until(recovery.ExpiresAt); until > recoveryTTL || until < recoveryTTL-time.Minute {
		t.Fatalf("expiry in %v, want about %v", until, recoveryTTL)
	}
	if info, err := h.PostV1AuthLinkInfo(bg(), &apigen.LinkInfoRequest{Token: recovery.Token}); err != nil || info.UserName.Value != "plain" {
		t.Fatalf("link info = %+v, %v; want the name of the user", info, err)
	}
	if held := visibleOpening(t, h, admin)[apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY][recovery.ID]; held == nil || held.Value.UserRecovery.TokenHash.Present || held.Value.UserRecovery.UserID != 2 {
		t.Fatalf("the admin holds recovery %+v", held)
	}
	if got := visibleOpening(t, h, plain)[apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY]; len(got) != 0 {
		t.Fatal("a user who is no admin sees a recovery, its own included")
	}
	if _, err := redeem(recovery.Token + "x"); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("wrong secret err = %v", err)
	}
	if _, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: recovery.Token, Name: "x", Password: apigen.Some(testUserPassword)}); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("a recovery token on the invite route err = %v", err)
	}

	sub, unsub := state.SubscribeBlocks(h.Store)
	defer unsub()
	res, err := redeem(recovery.Token)
	if err != nil {
		t.Fatalf("PostV1AuthRecoveryRedeem: %v", err)
	}
	types, header := nextBlock(t, sub)
	if header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER_RECOVERY || header.Author != recovery.ID || header.Session.Present {
		t.Fatalf("the write is stated by the recovery, got %+v", header)
	}
	for _, want := range []apigen.CoreEntityType{apigen.CoreEntityType_CORE_ENTITY_USER, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY} {
		if !slices.Contains(types, want) {
			t.Fatalf("the block lacks a write to %v: %v", want, types)
		}
	}
	if res.Status != recovering || res.UserID != 2 {
		t.Fatalf("response = %+v, want a locked session of the user", res)
	}
	if _, err := h.verifyToken(plain.Token); !errors.Is(err, InvalidAuthTokenErr) {
		t.Fatalf("the session the user held still verifies: %v", err)
	}
	if rec, err := h.agentSessions().FetchAgentSession("held"); err != nil || rec.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED {
		t.Fatalf("agent session after recovery = %+v, %v; want revoked", rec, err)
	}
	if u, _ := users.ByID(h.Store.Queries(), 2); len(u.Authentication.Credentials) != 0 || u.Status != recovering {
		t.Fatalf("user after recovery = %+v", u)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "plain", Password: testUserPassword}); !errors.Is(err, InvalidPasswordLoginErr) {
		t.Fatalf("the old password still signs in: %v", err)
	}
	if _, err := redeem(recovery.Token); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("a second redeem err = %v, want LinkInvalidErr", err)
	}
	locked, err := h.verifyToken(res.Token)
	if err != nil || !locked.Locked() {
		t.Fatalf("the session after recovery = locked %v, %v", locked.Locked(), err)
	}
	if heldUsers(t, h, admin)[2] == nil {
		t.Fatal("the admin does not see the recovering user")
	}

	// A recovering user keeps its grants and is not deleted by a reject.
	if err := h.PostV1UsersReject(admin, &apigen.UserRejectRequest{UserID: 2}); !errors.Is(err, UserNotInvitedErr) {
		t.Fatalf("rejecting a recovering user err = %v, want UserNotInvitedErr", err)
	}
	if _, err := h.PostV1UsersApprove(admin, &apigen.UserApproveRequest{UserID: 2, Grants: []apigen.AuthzGrantSource{adminGrantSource()}}); !errors.Is(err, RecoveryGrantsErr) {
		t.Fatalf("approving a recovering user with grants err = %v, want RecoveryGrantsErr", err)
	}
	// A second recovery is allowed while the user is locked.
	if _, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: 2}); err != nil {
		t.Fatalf("recovery of a recovering user: %v", err)
	}
	if _, err := h.PostV1UsersApprove(admin, &apigen.UserApproveRequest{UserID: 2}); err != nil {
		t.Fatalf("PostV1UsersApprove: %v", err)
	}
	again, err := h.verifyToken(res.Token)
	if err != nil || again.Locked() {
		t.Fatalf("the session after approval = locked %v, %v", again.Locked(), err)
	}
	if !h.Authz.HasAccess(2, authz.RequestedAccess{Verb: apigen.AuthzVerb_AUTHZ_VERB_VIEW, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER, EntityID: 1}) {
		t.Fatal("the recovered user lost the grant it held")
	}
}

func TestAccountRoutesKeepAWayIn(t *testing.T) {
	h, user := newAuthTestHandler(t)
	setupAuth(t, h, user)
	ctx := h.operatorCtx(t, user)

	view, err := h.GetV1Account(ctx)
	if err != nil || view.UserID != user.ID || !view.HasPassword || view.Name.Value != "operator" || len(view.Passkeys) != 0 {
		t.Fatalf("account = %+v, %v", view, err)
	}
	// Clearing the only password is refused; changing it needs the current
	// one.
	if err := h.PostV1AccountPassword(ctx, &apigen.AccountPasswordRequest{Current: apigen.Some(testUserPassword), Next: ""}); !errors.Is(err, LastWayInErr) {
		t.Fatalf("clear last password err = %v", err)
	}
	if err := h.PostV1AccountPassword(ctx, &apigen.AccountPasswordRequest{Next: "another password"}); !errors.Is(err, CurrentPasswordRequiredErr) {
		t.Fatalf("change without current err = %v", err)
	}
	if err := h.PostV1AccountPassword(ctx, &apigen.AccountPasswordRequest{Current: apigen.Some("wrong"), Next: "another password"}); !errors.Is(err, CurrentPasswordWrongErr) {
		t.Fatalf("change with wrong current err = %v", err)
	}
	if err := h.PostV1AccountPassword(ctx, &apigen.AccountPasswordRequest{Current: apigen.Some(testUserPassword), Next: "another password"}); err != nil {
		t.Fatalf("change password: %v", err)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "operator", Password: "another password"}); err != nil {
		t.Fatalf("login with the new password: %v", err)
	}

	// With a passkey, the password can go; then the passkey cannot.
	users.UpdateMatching(h.Store, func(u *apigen.User) bool { return u.ID == user.ID }, func(u *apigen.User) {
		users.SetCredential(u, []byte("cred"), []byte("{}"), time.Now())
	})
	if view, _ := h.GetV1Account(ctx); len(view.Passkeys) != 1 || view.Passkeys[0].Label != "Passkey" {
		t.Fatalf("account passkeys = %+v", view.Passkeys)
	}
	if err := h.PostV1AccountPassword(ctx, &apigen.AccountPasswordRequest{Current: apigen.Some("another password"), Next: ""}); err != nil {
		t.Fatalf("clear password with a passkey: %v", err)
	}
	if err := h.PostV1AccountPasskeysDelete(ctx, &apigen.AccountPasskeyDeleteRequest{ID: []byte("cred")}); !errors.Is(err, LastWayInErr) {
		t.Fatalf("delete last passkey err = %v", err)
	}
	if err := h.PostV1AccountPasskeysDelete(ctx, &apigen.AccountPasskeyDeleteRequest{ID: []byte("missing")}); !errors.Is(err, PasskeyNotFoundErr) {
		t.Fatalf("delete missing passkey err = %v", err)
	}
	if err := h.PostV1AccountPassword(ctx, &apigen.AccountPasswordRequest{Next: testUserPassword}); err != nil {
		t.Fatalf("set password without current when none exists: %v", err)
	}
	if err := h.PostV1AccountPasskeysDelete(ctx, &apigen.AccountPasskeyDeleteRequest{ID: []byte("cred")}); err != nil {
		t.Fatalf("delete passkey with a password: %v", err)
	}

	// Rename refuses a taken name, trimmed.
	statetest.WriteUser(h.Store, &apigen.User{ID: 2, Name: apigen.Some("taken")})
	if _, err := h.PostV1AccountRename(ctx, &apigen.AccountRenameRequest{Name: " taken "}); !errors.Is(err, UserNameTakenErr) {
		t.Fatalf("rename to taken err = %v", err)
	}
	if _, err := h.PostV1AccountRename(ctx, &apigen.AccountRenameRequest{Name: "renamed"}); err != nil {
		t.Fatalf("rename: %v", err)
	}
	if view, _ := h.GetV1Account(ctx); view.Name.Value != "renamed" {
		t.Fatalf("account after rename = %+v", view)
	}
}

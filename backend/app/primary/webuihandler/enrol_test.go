package webuihandler

import (
	"errors"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/lib/authz"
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
	if _, err := seedGrant(h.Store, clusterAdminGrant(user.ID)); err != nil {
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
	if req.MaxUses == 0 {
		req.MaxUses = 10
	}
	created, err := h.PostV1UserInvitesCreate(admin, &req)
	if err != nil {
		t.Fatalf("PostV1UserInvitesCreate: %v", err)
	}
	if !strings.HasPrefix(created.Token, inviteTokenKind) {
		t.Fatalf("token %q does not carry the invite prefix", created.Token)
	}
	return created
}

func (h *Handler) mustAccept(t *testing.T, token, name string) *apigen.PendingApproval {
	t.Helper()
	res, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: token, Name: name, Password: apigen.Some(testUserPassword)})
	if err != nil {
		t.Fatalf("PostV1AuthInviteAccept: %v", err)
	}
	return res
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
	rootKeyID, err := h.Secrets.VerifyRootKey(rootKey)
	if err != nil || rootKeyID == 0 {
		t.Fatalf("the root key verifies as RootKey %d, %v", rootKeyID, err)
	}
	if header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_ROOT_KEY || header.Author != rootKeyID || header.Session.Present {
		t.Fatalf("the write is stated by root key %d with no session, got %+v", rootKeyID, header)
	}
	if res.Status != active || res.Name != "alice" || !h.Authz.IsAdmin(res.UserID) {
		t.Fatalf("response = %+v, admin %v; want an active cluster admin", res, h.Authz.IsAdmin(res.UserID))
	}
	ctx, err := h.verifyToken(res.Token)
	if err != nil || ctx.User.Status != active || ctx.User.ID != res.UserID {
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
	if err := users.UpdateMatching(h.Store, func(u *apigen.User) bool { return u.ID == 1 }, func(u *apigen.User) {
		users.SetCredential(u, []byte("cred"), []byte("{}"), time.Now())
	}); err != nil {
		t.Fatal(err)
	}
	if err := h.agentSessions().InsertAgentSession(agentsessions.Record{ID: "held", UserID: 1, CreatedAt: time.Now(), ExpiresAt: time.Now().Add(time.Hour), Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED}, h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	adminsLink := statetest.AgentSessionInvite(h.Store, apigen.AgentSessionInvite{UserID: 1})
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
	rootKeyID, err := h.Secrets.VerifyRootKey(rootKey)
	if err != nil || rootKeyID == 0 {
		t.Fatalf("the root key verifies as RootKey %d, %v", rootKeyID, err)
	}
	if header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_ROOT_KEY || header.Author != rootKeyID || types[0] != apigen.CoreEntityType_CORE_ENTITY_USER ||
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
	if row, err := h.Store.Queries().GetAgentSessionInvite(bg(), adminsLink); err != nil || !row.Invite.RevokedAt.Present {
		t.Fatalf("agent session invite after recovery = %+v, %v; want revoked", row.Invite, err)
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
	invite := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{Label: " new hires ", MaxUses: 1, Grants: []apigen.AuthzGrantSource{adminGrantSource()}})
	if until := time.Until(invite.ExpiresAt); until > 7*24*time.Hour || until < 7*24*time.Hour-time.Minute {
		t.Fatalf("expiry in %v, want about 7 days", until)
	}
	if info, err := h.PostV1AuthLinkInfo(bg(), &apigen.LinkInfoRequest{Token: invite.Token}); err != nil || info.UserName.Present {
		t.Fatalf("link info = %+v, %v", info, err)
	}

	sub, unsub := state.SubscribeBlocks(h.Store)
	defer unsub()
	res := h.mustAccept(t, invite.Token, " carol ")
	types, header := nextBlock(t, sub)
	if !slices.Equal(types, []apigen.CoreEntityType{apigen.CoreEntityType_CORE_ENTITY_USER, apigen.CoreEntityType_CORE_ENTITY_USER_INVITE}) {
		t.Fatalf("one block must carry the user and the use of the invite, got %v", types)
	}
	if header.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER_INVITE || header.Author != invite.ID || header.Session.Present {
		t.Fatalf("the write is stated by the invite, got %+v", header)
	}
	if stored, _ := users.ByID(h.Store.Queries(), res.UserID); stored.Status != unapproved || stored.Name.Value != "carol" || stored.Invite.Value != invite.ID || !stored.PasswordHash.Present {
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
	login := &apigen.PasswordLoginRequest{Username: "carol", Password: testUserPassword}
	if _, err := h.PostV1AuthPasswordLogin(bg(), login); !errors.Is(err, InvalidPasswordLoginErr) {
		t.Fatalf("unapproved password login: %v", err)
	}
	if sessions, err := users.ListUserSessions(h.Store.Queries(), res.UserID); err != nil || len(sessions) != 0 {
		t.Fatalf("sessions while awaiting approval: %v, %v", sessions, err)
	}

	// The invite allowed one user.
	if _, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: invite.Token, Name: "dave", Password: apigen.Some(testUserPassword)}); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("a second use err = %v, want LinkInvalidErr", err)
	}
	if _, err := h.PostV1AuthLinkInfo(bg(), &apigen.LinkInfoRequest{Token: invite.Token}); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("link info of a used invite err = %v", err)
	}

	// Admins see the invite, with the key of its link, and the locked user.
	// The others see neither.
	invites := visibleOpening(t, h, admin)[apigen.CoreEntityType_CORE_ENTITY_USER_INVITE]
	if held := invites[invite.ID]; held == nil || linkToken(inviteTokenKind, invite.ID, held.Value.UserInvite.LinkKey) != invite.Token || held.Value.UserInvite.Uses != 1 || held.Value.UserInvite.Label != "new hires" || len(held.Value.UserInvite.Grants) != 1 {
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
	roster := authz.DefaultUserVisibilityRule()
	rule := ruleSource(&roster)
	approve := &userApproveRequest{UserID: res.UserID, Grants: []apigen.AuthzGrantSource{rule}}
	if _, err := h.usersApprove(plain, approve); !errors.Is(err, state.ErrUserNotFound) {
		t.Fatalf("a user who is no admin approves: %v, want ErrUserNotFound", err)
	}
	// Even a request carrying the locked user's identity cannot approve itself.
	carol := apigen.Context{Ctx: bg(), User: &apigen.User{ID: res.UserID, Status: unapproved}}
	for _, grants := range [][]apigen.AuthzGrantSource{{rule}, nil} {
		if _, err := h.usersApprove(carol, &userApproveRequest{UserID: res.UserID, Grants: grants}); !errors.Is(err, state.ErrDenied) {
			t.Fatalf("a locked user approved itself with %d grants: %v, want a refusal of access", len(grants), err)
		}
	}
	other := statetest.ViewedUpdate(h.Store, userEntityT, res.UserID, func(v *apigen.CoreEntityValueOneof) { v.User.Status = active })
	grant := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{
		AuthzGrant: &apigen.AuthzGrant{Users: authz.ExactUsers(2), Grant: rule},
	}})
	grant.Header.Version = 1
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: userApprovals, Mutations: []apigen.Mutation{other, grant}}); !errors.Is(err, state.ErrUserApprovalChangesMore) {
		t.Fatalf("an approval with a grant of another user: %v, want ErrUserApprovalChangesMore", err)
	}
	renamed := statetest.ViewedUpdate(h.Store, userEntityT, res.UserID, func(v *apigen.CoreEntityValueOneof) {
		v.User.Status, v.User.Name = active, apigen.Some("carolina")
	})
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: userApprovals, Mutations: []apigen.Mutation{renamed}}); !errors.Is(err, state.ErrUserApprovalChangesMore) {
		t.Fatalf("an approval that renames the user: %v, want ErrUserApprovalChangesMore", err)
	}
	receipt, err := h.usersApprove(admin, approve)
	if err != nil {
		t.Fatalf("the approval of a user: %v", err)
	}
	if u := writtenEntity(receipt, apigen.CoreEntityType_CORE_ENTITY_USER); u == nil || u.entity.Value.User.Status != active || u.meta.Authorship.User() != 1 {
		t.Fatalf("receipt = %+v, want the active user written by the admin", receipt)
	}
	var given int
	for _, g := range heldGrants(t, h, admin) {
		if slices.Contains(g.Users.ExactUsers.Value.Values, res.UserID) {
			given++
			if g.Grant.Value.Rules == nil {
				t.Fatalf("the user was given %+v, want the rule the approver chose", g.Grant)
			}
		}
	}
	if given != 1 || h.Authz.IsAdmin(res.UserID) {
		t.Fatalf("grants of the approved user = %d, admin %v", given, h.Authz.IsAdmin(res.UserID))
	}
	if session, err := h.PostV1AuthPasswordLogin(bg(), login); err != nil || session.UserID != res.UserID {
		t.Fatalf("login after approval: %v, %v", session, err)
	}
	if heldUsers(t, h, plain)[res.UserID] == nil {
		t.Fatal("an approved user is not seen by the others")
	}
	if _, err := h.usersApprove(admin, &userApproveRequest{UserID: res.UserID}); !errors.Is(err, state.ErrUnchanged) {
		t.Fatalf("approving an active user err = %v, want ErrUnchanged", err)
	}
	if _, err := h.usersApprove(admin, &userApproveRequest{UserID: res.UserID, Grants: []apigen.AuthzGrantSource{rule}}); !errors.Is(err, state.ErrUnchanged) {
		t.Fatalf("approving an active user with a grant err = %v, want ErrUnchanged", err)
	}
	if _, err := h.usersApprove(admin, &userApproveRequest{UserID: 999}); !errors.Is(err, state.ErrUserNotFound) {
		t.Fatalf("approving an unknown user err = %v", err)
	}
}

func TestInviteRefusals(t *testing.T) {
	h, _, admin, plain := newEnrolHandler(t)
	for _, bad := range []apigen.UserInviteCreateRequest{{MaxUses: 1, ExpiresInDays: apigen.Some[uint32](0)}, {MaxUses: 1, ExpiresInDays: apigen.Some[uint32](366)}} {
		if _, err := h.PostV1UserInvitesCreate(admin, &bad); !errors.Is(err, InviteExpiryErr) {
			t.Fatalf("invite lasting %d days err = %v", bad.ExpiresInDays.Value, err)
		}
	}
	for _, uses := range []uint32{0, 1001} {
		if _, err := h.PostV1UserInvitesCreate(admin, &apigen.UserInviteCreateRequest{MaxUses: uses}); !errors.Is(err, InviteMaxUsesErr) {
			t.Fatalf("invite for %d users err = %v", uses, err)
		}
	}
	if _, err := h.PostV1UserInvitesCreate(admin, &apigen.UserInviteCreateRequest{MaxUses: 1, Grants: []apigen.AuthzGrantSource{templateSource(999)}}); err == nil {
		t.Fatal("an invite offering a grant of an unknown role was created")
	}

	for _, src := range []apigen.AuthzGrantSource{
		templateSource(authz.SpaceAdminTemplateID, spaceBinding(1, 999)),
		ruleSource(deploymentAccess(0, 999, allowEffect(false), vView)),
	} {
		if _, err := h.PostV1UserInvitesCreate(admin, &apigen.UserInviteCreateRequest{MaxUses: 1, Grants: []apigen.AuthzGrantSource{src}}); !errors.Is(err, AccessNotFoundErr) {
			t.Fatalf("invite with a missing grant target: %v", err)
		}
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
	// An invite makes users up to its limit.
	for _, name := range []string{"erin", "frank"} {
		if err := accept(open.Token, name, apigen.Some(testUserPassword)); err != nil {
			t.Fatalf("accept as %s: %v", name, err)
		}
	}

	expiredKey := testLinkKey()
	expired, err := users.CreateInvite(h.Store, admin.Author(), apigen.UserInvite{ExpiresAt: time.Now().Add(-time.Minute), LinkKey: expiredKey})
	if err != nil {
		t.Fatal(err)
	}
	if err := accept(linkToken(inviteTokenKind, expired, expiredKey), "gina", apigen.Some(testUserPassword)); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("expired invite err = %v", err)
	}
	keyless, err := users.CreateInvite(h.Store, admin.Author(), apigen.UserInvite{ExpiresAt: time.Now().Add(time.Hour)})
	if err != nil {
		t.Fatal(err)
	}
	if err := accept(linkToken(inviteTokenKind, keyless, "x"), "gina", apigen.Some(testUserPassword)); !errors.Is(err, LinkInvalidErr) {
		t.Fatalf("an invite that holds no key err = %v", err)
	}

	if _, err := h.userInvitesRevoke(plain, open.ID); !errors.Is(err, state.ErrLinkNotFound) {
		t.Fatalf("a user who is no admin revokes: %v, want ErrLinkNotFound", err)
	}
	revoke := func(v *apigen.CoreEntityValueOneof) { v.UserInvite.RevokedAt = revokedNow() }
	if _, err := statetest.ViewedUpdateBy(h.Store, apigen.UserAuthor(1).InAgentSession(5), userInviteEntityT, open.ID, revoke); !errors.Is(err, state.ErrLinkNotFound) {
		t.Fatalf("an agent session of a cluster admin revokes: %v, want ErrLinkNotFound", err)
	}
	if _, err := h.userInvitesRevoke(admin, 999); !errors.Is(err, state.ErrLinkNotFound) {
		t.Fatalf("revoking an unknown invite err = %v", err)
	}
	stated := statetest.ViewedUpdate(h.Store, userInviteEntityT, open.ID, func(v *apigen.CoreEntityValueOneof) {
		v.UserInvite.RevokedAt, v.UserInvite.LinkKey = revokedNow(), testLinkKey()
	})
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: viewedUpdates, Mutations: []apigen.Mutation{stated}}); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a revoke that states another key: %v, want ErrViewedUpdateChangesMore", err)
	}
	receipt, err := h.userInvitesRevoke(admin, open.ID)
	if err != nil {
		t.Fatalf("the revoke of an invite: %v", err)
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

func TestRejectLeavesAUserWhoWasNeverApprovedRejected(t *testing.T) {
	h, _, admin, plain := newEnrolHandler(t)
	invite := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{})
	res := h.mustAccept(t, invite.Token, "carol")
	status := func(id uint64) apigen.UserStatus {
		t.Helper()
		user, err := h.Store.Queries().GetFullUser(t.Context(), id)
		if err != nil {
			t.Fatal(err)
		}
		return user.Status
	}

	if _, err := h.usersReject(plain, res.UserID); !errors.Is(err, state.ErrUserNotFound) {
		t.Fatalf("a user who is no admin rejects: %v, want ErrUserNotFound", err)
	}
	if _, err := h.usersReject(admin, 2); !errors.Is(err, state.ErrUserApprovalChangesMore) {
		t.Fatalf("rejecting an active user err = %v, want ErrUserApprovalChangesMore", err)
	}
	withGrant := []apigen.Mutation{statetest.ViewedUpdate(h.Store, userEntityT, res.UserID, func(v *apigen.CoreEntityValueOneof) {
		v.User.Status = apigen.UserStatus_USER_STATUS_REJECTED
	})}
	grant := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{
		AuthzGrant: &apigen.AuthzGrant{Users: authz.ExactUsers(res.UserID), Grant: adminGrantSource()},
	}})
	grant.Header.Version = 1
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: userApprovals, Mutations: append(withGrant, grant)}); !errors.Is(err, state.ErrUserApprovalChangesMore) {
		t.Fatalf("a rejection that gives a grant err = %v, want ErrUserApprovalChangesMore", err)
	}

	if _, err := h.usersReject(admin, res.UserID); err != nil {
		t.Fatalf("the rejection of a user who was not approved: %v", err)
	}
	if got := status(res.UserID); got != apigen.UserStatus_USER_STATUS_REJECTED {
		t.Fatalf("the status of the rejected user = %v", got)
	}
	statetest.AssertRebuildReproducesSnapshot(t, h.Store.Queries())
	if sessions, err := users.ListUserSessions(h.Store.Queries(), res.UserID); err != nil || len(sessions) != 0 {
		t.Fatalf("sessions of a rejected user: %v, %v", sessions, err)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "carol", Password: testUserPassword}); !errors.Is(err, InvalidPasswordLoginErr) {
		t.Fatalf("the sign-in of a rejected user err = %v, want InvalidPasswordLoginErr", err)
	}
	if heldUsers(t, h, admin)[res.UserID] == nil || heldUsers(t, h, plain)[res.UserID] != nil {
		t.Fatal("a rejected user is seen by a cluster admin and by no other user")
	}

	// The rejection is final.
	if _, err := h.usersApprove(admin, &userApproveRequest{UserID: res.UserID}); !errors.Is(err, state.ErrUserApprovalChangesMore) {
		t.Fatalf("approving a rejected user err = %v, want ErrUserApprovalChangesMore", err)
	}
	if _, err := h.usersReject(admin, res.UserID); !errors.Is(err, WriteUnchangedErr) {
		t.Fatalf("rejecting a rejected user err = %v, want WriteUnchangedErr", err)
	}
	if _, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: res.UserID}); !errors.Is(err, UserNotFoundErr) {
		t.Fatalf("a recovery of a rejected user err = %v, want UserNotFoundErr", err)
	}

	// The name is free for a rename, which the law index checks.
	for _, name := range []string{"carol", "plain"} {
		if _, err := h.PostV1AccountRename(plain, &apigen.AccountRenameRequest{Name: name}); err != nil {
			t.Fatalf("a rename to %q with a rejected user of the name carol: %v", name, err)
		}
	}

	// The name is free for an invite: another user takes it, is
	// rejected as well, and a third is approved under it.
	second := h.mustAccept(t, invite.Token, "carol")
	if found, err := users.ByName(h.Store.Queries(), "carol"); err != nil || found.ID != second.UserID {
		t.Fatalf("the user named carol = %+v, %v, want the one who took the name", found, err)
	}
	if _, err := h.PostV1AuthPasswordLogin(bg(), &apigen.PasswordLoginRequest{Username: "carol", Password: testUserPassword}); !errors.Is(err, InvalidPasswordLoginErr) {
		t.Fatalf("the sign-in of the user who took the name: %v", err)
	}
	if _, err := h.usersReject(admin, second.UserID); err != nil {
		t.Fatalf("a second rejected user under one name: %v", err)
	}
	third := h.mustAccept(t, invite.Token, "carol")
	if _, err := h.usersApprove(admin, &userApproveRequest{UserID: third.UserID}); err != nil {
		t.Fatalf("approving the user who took the name of two rejected users: %v", err)
	}
	if _, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: invite.Token, Name: "carol", Password: apigen.Some(testUserPassword)}); !errors.Is(err, UserNameTakenErr) {
		t.Fatalf("the name of an active user err = %v, want UserNameTakenErr", err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, h.Store.Queries())
}

func TestRecoverySetsNewCredentialsAndLocksUntilApproved(t *testing.T) {
	h, _, admin, plain := newEnrolHandler(t)
	roster := authz.DefaultUserVisibilityRule()
	if _, err := seedGrant(h.Store, ruleGrant(2, &roster)); err != nil {
		t.Fatal(err)
	}
	if err := users.UpdateMatching(h.Store, func(u *apigen.User) bool { return u.ID == 2 }, func(u *apigen.User) {
		users.SetCredential(u, []byte("cred"), []byte("{}"), time.Now())
	}); err != nil {
		t.Fatal(err)
	}
	if err := h.agentSessions().InsertAgentSession(agentsessions.Record{ID: "held", UserID: 2, CreatedAt: time.Now(), ExpiresAt: time.Now().Add(time.Hour), Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED}, h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	openLink := statetest.AgentSessionInvite(h.Store, apigen.AgentSessionInvite{UserID: 2})
	expiredLink := statetest.AgentSessionInvite(h.Store, apigen.AgentSessionInvite{UserID: 2, ExpiresAt: time.Now().Add(-time.Hour).Truncate(time.Second)})
	othersLink := statetest.AgentSessionInvite(h.Store, apigen.AgentSessionInvite{UserID: 1})
	invite := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{})
	waiting := h.mustAccept(t, invite.Token, "waiting")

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
	if _, err := h.userRecoveriesRevoke(admin, revoked.ID); err != nil {
		t.Fatalf("the revoke of a recovery: %v", err)
	}
	redeem := func(token string) (*apigen.PendingApproval, error) {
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
	if held := visibleOpening(t, h, admin)[apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY][recovery.ID]; held == nil || linkToken(recoveryTokenKind, recovery.ID, held.Value.UserRecovery.LinkKey) != recovery.Token || held.Value.UserRecovery.UserID != 2 {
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
	updates := startTestEventStream(t, h, 2)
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
	if res.UserID != 2 {
		t.Fatalf("response = %+v, want user 2", res)
	}
	if _, err := h.verifyToken(plain.Token); !errors.Is(err, InvalidAuthTokenErr) {
		t.Fatalf("the session the user held still verifies: %v", err)
	}
	if err := h.PostV1AccountPassword(plain, &apigen.AccountPasswordRequest{Next: "in-flight change"}); !errors.Is(err, InvalidAuthTokenErr) {
		t.Fatalf("password change racing with recovery: %v", err)
	}
	if rec, err := h.agentSessions().FetchAgentSession("held"); err != nil || rec.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED {
		t.Fatalf("agent session after recovery = %+v, %v; want revoked", rec, err)
	}
	for id, revoked := range map[uint64]bool{openLink: true, expiredLink: false, othersLink: false} {
		if row, err := h.Store.Queries().GetAgentSessionInvite(bg(), id); err != nil || row.Invite.RevokedAt.Present != revoked {
			t.Fatalf("agent session invite %d after recovery = %+v, %v; want revoked %v", id, row.Invite, err, revoked)
		}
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
	login := &apigen.PasswordLoginRequest{Username: "plain", Password: "a new password"}
	if _, err := h.PostV1AuthPasswordLogin(bg(), login); !errors.Is(err, InvalidPasswordLoginErr) {
		t.Fatalf("new password before recovery approval: %v", err)
	}
	if sessions, err := users.ListUserSessions(h.Store.Queries(), 2); err != nil || len(sessions) != 1 || sessions[0].RevokedAt.IsZero() {
		t.Fatalf("expected only the revoked session: %v, %v", sessions, err)
	}
	if heldUsers(t, h, admin)[2] == nil {
		t.Fatal("the admin does not see the recovering user")
	}

	// A recovering user keeps its grants and is not rejected.
	if _, err := h.usersReject(admin, 2); !errors.Is(err, state.ErrUserApprovalChangesMore) {
		t.Fatalf("rejecting a recovering user err = %v, want ErrUserApprovalChangesMore", err)
	}
	if _, err := h.usersApprove(admin, &userApproveRequest{UserID: 2, Grants: []apigen.AuthzGrantSource{adminGrantSource()}}); !errors.Is(err, state.ErrUserApprovalChangesMore) {
		t.Fatalf("approving a recovering user with grants err = %v, want ErrUserApprovalChangesMore", err)
	}
	// A second recovery is allowed while the user is locked.
	if _, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: 2}); err != nil {
		t.Fatalf("recovery of a recovering user: %v", err)
	}
	if _, err := h.usersApprove(admin, &userApproveRequest{UserID: 2}); err != nil {
		t.Fatalf("the approval of a recovering user: %v", err)
	}
	select {
	case msg, ok := <-updates:
		if ok {
			t.Fatalf("old stream received an update after recovery: %+v", msg)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("old stream remained open after recovery")
	}
	if session, err := h.PostV1AuthPasswordLogin(bg(), login); err != nil || session.UserID != 2 {
		t.Fatalf("login after recovery approval: %v, %v", session, err)
	}
	if !h.Authz.HasAccess(authz.User(2), authz.RequestedAccess{Verb: apigen.AuthzVerb_AUTHZ_VERB_VIEW, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER, EntityID: 1}) {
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
	if err := users.UpdateMatching(h.Store, func(u *apigen.User) bool { return u.ID == user.ID }, func(u *apigen.User) {
		users.SetCredential(u, []byte("cred"), []byte("{}"), time.Now())
	}); err != nil {
		t.Fatal(err)
	}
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

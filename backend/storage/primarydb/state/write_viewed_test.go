package state_test

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	userSessionT  = apigen.CoreEntityType_CORE_ENTITY_USER_SESSION
	agentSessionT = apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION
)

func viewedBy(store *state.Engine, author apigen.Author, t apigen.CoreEntityType, id uint64, change func(*apigen.CoreEntityValueOneof)) error {
	_, err := statetest.ViewedUpdateBy(store, author, t, id, change)
	return err
}

func named(name string) func(*apigen.CoreEntityValueOneof) {
	return func(v *apigen.CoreEntityValueOneof) { v.User.Name = apigen.Some(name) }
}

func wholeSecond() apigen.Maybe[time.Time] { return apigen.Some(time.Now().Truncate(time.Second)) }

func TestAUserRenamesItselfAndKeepsItsCredentials(t *testing.T) {
	_, store := open(t)
	statetest.WriteUser(store, &apigen.User{ID: 1, Name: apigen.Some("alice"), PasswordHash: apigen.Some("a hash")})
	statetest.WriteUser(store, &apigen.User{ID: 2, Name: apigen.Some("bob")})
	alice, bob := apigen.UserAuthor(1), apigen.UserAuthor(2)

	if err := viewedBy(store, bob, userT, 1, named("mallory")); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("a user renamed another: %v, want ErrDenied", err)
	}
	if err := viewedBy(store, alice.InAgentSession(7), userT, 1, named("mallory")); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("an agent session renamed its user: %v, want ErrDenied", err)
	}
	if err := viewedBy(store, alice, userT, 1, named("bob")); !errors.Is(err, laws.ErrUserNameTaken) {
		t.Fatalf("a rename to the name of another user: %v, want ErrUserNameTaken", err)
	}
	if err := viewedBy(store, alice, userT, 1, named(" alice2")); !errors.Is(err, state.ErrViewedUpdateForm) {
		t.Fatalf("a name with space around it: %v, want ErrViewedUpdateForm", err)
	}
	if err := viewedBy(store, alice, userT, 1, func(v *apigen.CoreEntityValueOneof) { v.User.PasswordHash = apigen.Some("another") }); !errors.Is(err, state.ErrViewedUpdatesShape) {
		t.Fatalf("an update that states a password hash: %v, want ErrViewedUpdatesShape", err)
	}
	if err := viewedBy(store, alice, userT, 1, func(v *apigen.CoreEntityValueOneof) {
		v.User.Name, v.User.Email = apigen.Some("alice2"), apigen.Some("a@example.com")
	}); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a rename that changes the email: %v, want ErrViewedUpdateChangesMore", err)
	}
	if err := viewedBy(store, alice, userT, 1, named("alice2")); err != nil {
		t.Fatalf("a user renames itself: %v", err)
	}
	held, err := store.Queries().GetFullUser(context.Background(), 1)
	if err != nil || held.Name.Value != "alice2" || held.PasswordHash.Value != "a hash" {
		t.Fatalf("the renamed user = %+v, %v, want the new name and the password hash it had", held, err)
	}
	md, err := store.Queries().MetadataOf(context.Background(), userT, 1)
	if err != nil || md.Authorship.User() != 1 || md.Authorship.Version != 2 {
		t.Fatalf("the rename is authored by %+v, %v, want the user 1 at version 2", md.Authorship, err)
	}
}

func TestAUserRevokesItsOwnSessionInWholeSeconds(t *testing.T) {
	_, store := open(t)
	statetest.WriteUser(store, &apigen.User{ID: 1, Name: apigen.Some("alice")})
	statetest.WriteUser(store, &apigen.User{ID: 2, Name: apigen.Some("bob")})
	if err := users.InsertUserSession(store, users.UserSession{ID: "s-1", UserID: 1, ExpiresAt: time.Now().Add(time.Hour).Truncate(time.Second), TokenHash: []byte("a token hash")}); err != nil {
		t.Fatal(err)
	}
	row, err := store.Queries().GetUserSession(context.Background(), "s-1")
	if err != nil {
		t.Fatal(err)
	}
	revoke := func(at apigen.Maybe[time.Time]) func(*apigen.CoreEntityValueOneof) {
		return func(v *apigen.CoreEntityValueOneof) { v.UserSession.RevokedAt = at }
	}
	if err := viewedBy(store, apigen.UserAuthor(2), userSessionT, row.ID, revoke(wholeSecond())); !errors.Is(err, state.ErrSessionNotFound) {
		t.Fatalf("a user revoked the session of another: %v, want ErrSessionNotFound", err)
	}
	if err := viewedBy(store, apigen.UserAuthor(1), userSessionT, row.ID, revoke(apigen.Some(time.Now().Truncate(time.Second).Add(time.Millisecond)))); !errors.Is(err, state.ErrViewedUpdateForm) {
		t.Fatalf("a revocation with a part of a second: %v, want ErrViewedUpdateForm", err)
	}
	if err := viewedBy(store, apigen.UserAuthor(1), userSessionT, row.ID, revoke(wholeSecond())); err != nil {
		t.Fatalf("a user revokes its session: %v", err)
	}
	row, err = store.Queries().GetUserSession(context.Background(), "s-1")
	if err != nil || row.RevokedAt == 0 || string(row.TokenHash) != "a token hash" {
		t.Fatalf("the revoked session = %+v, %v, want it revoked with the token hash it had", row, err)
	}
	if err := viewedBy(store, apigen.UserAuthor(1), userSessionT, row.ID, revoke(apigen.Some(time.Now().Add(time.Minute).Truncate(time.Second)))); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a second revocation: %v, want ErrViewedUpdateChangesMore", err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func TestAnAgentSessionIsApprovedByItsUserAndRevokesItself(t *testing.T) {
	_, store := open(t)
	statetest.WriteUser(store, &apigen.User{ID: 1, Name: apigen.Some("alice")})
	sessions := agentsessions.New(store)
	for _, id := range []string{"a-1", "a-2"} {
		if err := sessions.InsertAgentSession(agentsessions.Record{ID: id, UserID: 1, CreatedAt: time.Now(), Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING, ApprovalCode: "code"}, store.Self()); err != nil {
			t.Fatal(err)
		}
	}
	first, err := store.Queries().GetAgentSession(context.Background(), "a-1")
	if err != nil {
		t.Fatal(err)
	}
	second, err := store.Queries().GetAgentSession(context.Background(), "a-2")
	if err != nil {
		t.Fatal(err)
	}
	to := func(status apigen.AgentSessionStatus, at apigen.Maybe[time.Time]) func(*apigen.CoreEntityValueOneof) {
		return func(v *apigen.CoreEntityValueOneof) { v.AgentSession.Status, v.AgentSession.ApprovedAt = status, at }
	}
	approved, rejected, revoked := apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED, apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED, apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED
	user := apigen.UserAuthor(1)
	none := apigen.Maybe[time.Time]{}

	if err := viewedBy(store, user, agentSessionT, first.ID, to(revoked, none)); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a pending request revoked: %v, want ErrViewedUpdateChangesMore", err)
	}
	if err := viewedBy(store, user, agentSessionT, first.ID, to(approved, none)); err == nil {
		t.Fatal("an approval with no approval time was written")
	}
	at := wholeSecond()
	if err := viewedBy(store, user, agentSessionT, first.ID, to(approved, at)); err != nil {
		t.Fatalf("a user approves its agent session: %v", err)
	}
	agent := user.InAgentSession(first.ID)
	if err := viewedBy(store, agent, agentSessionT, second.ID, to(approved, wholeSecond())); !errors.Is(err, state.ErrSessionNotFound) {
		t.Fatalf("an agent session approved another: %v, want ErrSessionNotFound", err)
	}
	if err := viewedBy(store, agent, agentSessionT, second.ID, to(rejected, none)); !errors.Is(err, state.ErrSessionNotFound) {
		t.Fatalf("an agent session rejected another: %v, want ErrSessionNotFound", err)
	}
	if err := viewedBy(store, user, agentSessionT, second.ID, to(rejected, none)); err != nil {
		t.Fatalf("a user rejects a request: %v", err)
	}
	if err := viewedBy(store, agent, agentSessionT, first.ID, to(revoked, at)); err != nil {
		t.Fatalf("an agent session revokes itself: %v", err)
	}
	if err := viewedBy(store, user, agentSessionT, first.ID, to(approved, at)); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a revoked session approved again: %v, want ErrViewedUpdateChangesMore", err)
	}
	store.SetClock(func() time.Time { return time.Now().Add(-state.AgentSessionPendingTTL - time.Second) })
	if err := sessions.InsertAgentSession(agentsessions.Record{ID: "a-3", UserID: 1, Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING, ApprovalCode: "code"}, store.Self()); err != nil {
		t.Fatal(err)
	}
	store.SetClock(time.Now)
	old, err := store.Queries().GetAgentSession(context.Background(), "a-3")
	if err != nil {
		t.Fatal(err)
	}
	if err := viewedBy(store, user, agentSessionT, old.ID, to(approved, wholeSecond())); !errors.Is(err, state.ErrAgentSessionRequestExpired) {
		t.Fatalf("the approval of a request past its time limit: %v, want ErrAgentSessionRequestExpired", err)
	}
	if err := viewedBy(store, user, agentSessionT, old.ID, to(rejected, none)); err != nil {
		t.Fatalf("the rejection of a request past its time limit: %v", err)
	}
	held, err := store.Queries().GetAgentSession(context.Background(), "a-1")
	if err != nil || apigen.AgentSessionStatus(held.Status) != revoked || held.ApprovedAt != at.Value.Unix() {
		t.Fatalf("the session = %+v, %v, want it revoked with its approval time", held, err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

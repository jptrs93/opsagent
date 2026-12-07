package state_test

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	agentInviteT      = apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE
	agentRequestGroup = apigen.OperationGroup_OPERATION_GROUP_AGENT_SESSION_REQUEST
)

func agentRequestStore(t *testing.T) *state.Engine {
	t.Helper()
	_, store := open(t)
	statetest.WriteUser(store, &apigen.User{ID: 1, Name: apigen.Some("alice")})
	statetest.WriteUser(store, &apigen.User{ID: 2, Name: apigen.Some("bob")})
	return store
}

func wantAgentRequestRule(t *testing.T, err error, rule apigen.GroupRule) {
	t.Helper()
	got := rejectionOf(t, err)
	if got.Group == nil || got.Group.Group != agentRequestGroup || got.Group.Rule != rule {
		t.Fatalf("refusal = %+v (%v), want the rule %v of the group", got, err, rule)
	}
}

func agentInviteOf(t *testing.T, store *state.Engine, id uint64) apigen.AgentSessionInvite {
	t.Helper()
	row, err := store.Queries().GetAgentSessionInvite(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	return row.Invite
}

func agentSessionOf(t *testing.T, store *state.Engine, sessionID string) pq.AgentSession {
	t.Helper()
	row, err := store.Queries().GetAgentSession(context.Background(), sessionID)
	if err != nil {
		t.Fatal(err)
	}
	return row
}

func agentStatus(status apigen.AgentSessionStatus) func(*apigen.CoreEntityValueOneof) {
	return func(v *apigen.CoreEntityValueOneof) { v.AgentSession.Status = status }
}

func TestAgentSessionRequestCreatesAPendingSessionAndCountsTheInvite(t *testing.T) {
	store := agentRequestStore(t)
	invite := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1, Label: "laptop", MaxUses: apigen.Some(uint32(2))})
	before := store.Head().Block.BlockSeq

	receipt, err := statetest.RequestAgentSession(store, invite, 1, "pickup-1")
	if err != nil {
		t.Fatalf("request for an agent session: %v", err)
	}
	if receipt.BlockSeq != before+1 {
		t.Fatalf("the request is in block %d, want one block after %d", receipt.BlockSeq, before)
	}
	row := agentSessionOf(t, store, "pickup-1")
	if apigen.AgentSessionStatus(row.Status) != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING || row.UserID != 1 || row.Invite != invite || row.Collected() {
		t.Fatalf("session = %+v", row)
	}
	if a := row.Meta.Authorship; a.Version != 1 || a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_AGENT_SESSION_INVITE || a.Author != invite {
		t.Fatalf("the session is authored by %v %d at version %d, want the invite %d at version 1", a.AuthorKind, a.Author, a.Version, invite)
	}
	if got := agentInviteOf(t, store, invite); got.Uses != 1 || got.LinkKey == "" {
		t.Fatalf("the invite = %+v, want one request counted and its key kept", got)
	}

	blocks, err := store.Queries().Blocks(context.Background(), receipt.BlockSeq-1, receipt.BlockSeq)
	if err != nil || len(blocks) != 1 {
		t.Fatalf("reading block %d: %v", receipt.BlockSeq, err)
	}
	events := blocks[0].Core.Value.Events
	if len(events) != 2 {
		t.Fatalf("the block holds %d core events, want the event of the invite and the event of the primary", len(events))
	}
	if h := events[0].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_AGENT_SESSION_INVITE || h.Author != invite || h.OperationGroupID != agentRequestGroup ||
		len(events[0].Mutations) != 1 || events[0].Mutations[0].Type() != agentSessionT {
		t.Fatalf("the first event = %+v", events[0])
	}
	if h := events[1].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || h.Author != store.Self().ID ||
		len(events[1].Mutations) != 1 || events[1].Mutations[0].Type() != agentInviteT {
		t.Fatalf("the second event = %+v", events[1])
	}

	store.View(func() {
		trees := store.Trees()
		for _, ref := range []statetree.Ref{statetree.AgentSession(1, row.ID), statetree.AgentSessionInvite(1, invite), statetree.SessionUserID(1)} {
			if _, ok := trees.Forest.Leaf(ref); !ok {
				t.Fatalf("the core tree holds no leaf at %v", ref)
			}
		}
	})
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func TestAgentSessionRequestIsRefusedOnceTheInviteIsClosed(t *testing.T) {
	store := agentRequestStore(t)
	user := apigen.UserAuthor(1)
	rejected := agentStatus(apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED)

	limited := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1, MaxUses: apigen.Some(uint32(1))})
	if _, err := statetest.RequestAgentSession(store, limited, 1, "pickup-1"); err != nil {
		t.Fatal(err)
	}
	if err := viewedBy(store, user, agentSessionT, agentSessionOf(t, store, "pickup-1").ID, rejected); err != nil {
		t.Fatal(err)
	}
	_, err := statetest.RequestAgentSession(store, limited, 1, "pickup-2")
	wantAgentRequestRule(t, err, apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_INVITE_CLOSED)
	if !errors.Is(err, state.ErrAgentSessionInviteClosed) {
		t.Fatalf("a request with a used up invite: %v, want ErrAgentSessionInviteClosed", err)
	}
	if got := agentInviteOf(t, store, limited); got.Uses != 1 {
		t.Fatalf("the invite counts %d requests, want 1", got.Uses)
	}

	expired := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1, ExpiresAt: time.Now().Add(-time.Minute).Truncate(time.Second)})
	_, err = statetest.RequestAgentSession(store, expired, 1, "pickup-3")
	wantAgentRequestRule(t, err, apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_INVITE_CLOSED)

	revoked := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1})
	if err := viewedBy(store, user, agentInviteT, revoked, func(v *apigen.CoreEntityValueOneof) { v.AgentSessionInvite.RevokedAt = wholeSecond() }); err != nil {
		t.Fatalf("a user revokes its agent session invite: %v", err)
	}
	_, err = statetest.RequestAgentSession(store, revoked, 1, "pickup-4")
	wantAgentRequestRule(t, err, apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_INVITE_CLOSED)

	open := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1})
	if _, err := statetest.RequestAgentSession(store, open, 1, "pickup-5"); err != nil {
		t.Fatalf("a request with an open invite: %v", err)
	}
	if _, err := store.Queries().GetAgentSession(context.Background(), "pickup-3"); err == nil {
		t.Fatal("a refused request left a session")
	}
}

func TestAgentSessionRequestShapeAndForm(t *testing.T) {
	store := agentRequestStore(t)
	ctx := context.Background()
	invite := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1})
	other := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1})
	submit := func(op state.Operation) error {
		_, err := store.Submit(ctx, op).Wait(ctx)
		return err
	}
	request := func(change func(*apigen.AgentSession)) state.Operation {
		s := statetest.AgentSessionRequest(invite, 1, "pickup-1")
		change(&s)
		return statetest.AgentSessionRequestOperation(invite, s)
	}

	two := request(func(*apigen.AgentSession) {})
	two.Mutations = append(two.Mutations, two.Mutations[0])
	wantAgentRequestRule(t, submit(two), apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_SHAPE)

	update := request(func(*apigen.AgentSession) {})
	update.Mutations[0].Header.Kind = pq.Update
	wantAgentRequestRule(t, submit(update), apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_SHAPE)

	link := apigen.AgentSessionInvite{UserID: 1, ExpiresAt: time.Now().Add(time.Hour).Truncate(time.Second)}
	wrongType := request(func(*apigen.AgentSession) {})
	wrongType.Mutations[0] = apigen.CreateMutationOf(agentInviteT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSessionInvite: &link}})
	wantAgentRequestRule(t, submit(wrongType), apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_SHAPE)

	for name, change := range map[string]func(*apigen.AgentSession){
		"an approved session":      func(s *apigen.AgentSession) { s.Status = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED },
		"no session id":            func(s *apigen.AgentSession) { s.SessionID = "" },
		"no approval code":         func(s *apigen.AgentSession) { s.ApprovalCode = apigen.Maybe[string]{} },
		"an approval time":         func(s *apigen.AgentSession) { s.ApprovedAt = wholeSecond() },
		"a token":                  func(s *apigen.AgentSession) { s.Token = apigen.Some(apigen.AgentToken{Prefix: "a_"}) },
		"no invite":                func(s *apigen.AgentSession) { s.Invite = apigen.Maybe[uint64]{} },
		"another invite":           func(s *apigen.AgentSession) { s.Invite = apigen.Some(other) },
		"no user":                  func(s *apigen.AgentSession) { s.UserID = 0 },
		"a user the invite is not": func(s *apigen.AgentSession) { s.UserID = 2 },
	} {
		err := submit(request(change))
		if err == nil {
			t.Fatalf("%s: the request was written", name)
		}
		wantAgentRequestRule(t, err, apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_FORM)
	}

	stated := request(func(*apigen.AgentSession) {})
	stated.Mutations[0].Header.EntityID = 9
	if got := rejectionOf(t, submit(stated)); got.Malformed == nil {
		t.Fatalf("a request that states an id: refusal = %+v, want a malformed write", got)
	}
	if rows, err := store.Queries().ListAllAgentSessions(ctx); err != nil || len(rows) != 0 {
		t.Fatalf("refused requests left the sessions %+v, %v", rows, err)
	}
	if got := agentInviteOf(t, store, invite); got.Uses != 0 {
		t.Fatalf("refused requests were counted: %d", got.Uses)
	}

	if err := submit(request(func(*apigen.AgentSession) {})); err != nil {
		t.Fatalf("a request in its normal form: %v", err)
	}
	if err := viewedBy(store, apigen.UserAuthor(1), agentSessionT, agentSessionOf(t, store, "pickup-1").ID, agentStatus(apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED)); err != nil {
		t.Fatal(err)
	}
	wantLaw(t, submit(request(func(*apigen.AgentSession) {})), apigen.LawAgentSessionAgentSessionId)
}

func TestAgentSessionRequestIsWrittenByAnAgentSessionInviteAlone(t *testing.T) {
	store := agentRequestStore(t)
	ctx := context.Background()
	invite := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1})
	for name, author := range map[string]apigen.Author{
		"a user":        apigen.UserAuthor(invite),
		"the primary":   store.Self(),
		"a node invite": apigen.NodeInviteAuthor(invite),
	} {
		op := statetest.AgentSessionRequestOperation(invite, statetest.AgentSessionRequest(invite, 1, "pickup-1"))
		op.Author = author
		_, err := store.Submit(ctx, op).Wait(ctx)
		if err == nil {
			t.Fatalf("%s wrote a request for an agent session", name)
		}
		if got := rejectionOf(t, err); got.Access == nil {
			t.Fatalf("%s: refusal = %+v (%v), want an access refusal", name, got, err)
		}
	}
	_, err := statetest.RequestAgentSession(store, invite+5, 1, "pickup-1")
	if err == nil {
		t.Fatal("an invite that does not exist wrote a request for an agent session")
	}
	if got := rejectionOf(t, err); got.Access == nil {
		t.Fatalf("refusal = %+v (%v), want an access refusal", got, err)
	}
}

func TestASecondRequestIsRefusedWhileOneWaitsAndAnExpiredOneIsRejectedInTheBlockOfTheNext(t *testing.T) {
	store := agentRequestStore(t)
	ctx := context.Background()
	first := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1})
	second := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 1})
	bobs := statetest.AgentSessionInvite(store, apigen.AgentSessionInvite{UserID: 2})

	if _, err := statetest.RequestAgentSession(store, first, 1, "pickup-1"); err != nil {
		t.Fatal(err)
	}
	for _, invite := range []uint64{first, second} {
		_, err := statetest.RequestAgentSession(store, invite, 1, "pickup-2")
		wantAgentRequestRule(t, err, apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_PENDING)
		if !errors.Is(err, state.ErrAgentSessionRequestPending) {
			t.Fatalf("a second request: %v, want ErrAgentSessionRequestPending", err)
		}
	}
	if _, err := statetest.RequestAgentSession(store, bobs, 2, "pickup-bob"); err != nil {
		t.Fatalf("the request of another user while one waits: %v", err)
	}

	store.SetClock(func() time.Time { return time.Now().Add(state.AgentSessionPendingTTL + time.Second) })
	t.Cleanup(func() { store.SetClock(time.Now) })
	receipt, err := statetest.RequestAgentSession(store, second, 1, "pickup-2")
	if err != nil {
		t.Fatalf("a request after the one that waited expired: %v", err)
	}
	if stale := agentSessionOf(t, store, "pickup-1"); apigen.AgentSessionStatus(stale.Status) != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING || stale.Meta.BlockSeq() == receipt.BlockSeq {
		t.Fatalf("the expired request = %+v, want it left as it was written", stale)
	}
	if fresh := agentSessionOf(t, store, "pickup-2"); apigen.AgentSessionStatus(fresh.Status) != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING {
		t.Fatalf("the new request = %+v, want it pending", fresh)
	}
	if bob := agentSessionOf(t, store, "pickup-bob"); apigen.AgentSessionStatus(bob.Status) != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING {
		t.Fatalf("the request of another user = %+v, want it left pending", bob)
	}
	if got := agentInviteOf(t, store, second); got.Uses != 1 {
		t.Fatalf("the invite counts %d requests, want 1", got.Uses)
	}
	blocks, err := store.Queries().Blocks(ctx, receipt.BlockSeq-1, receipt.BlockSeq)
	if err != nil || len(blocks) != 1 {
		t.Fatalf("reading block %d: %v", receipt.BlockSeq, err)
	}
	events := blocks[0].Core.Value.Events
	if len(events) != 2 || len(events[0].Mutations) != 1 || len(events[1].Mutations) != 1 {
		t.Fatalf("the block holds the events %+v, want the request and then the count by the primary", events)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func agentInviteCreate(invite apigen.AgentSessionInvite) apigen.Mutation {
	if invite.LinkKey == "" {
		invite.LinkKey = statetest.LinkKey(1)
	}
	if !invite.MaxUses.Present {
		invite.MaxUses = apigen.Some(uint32(10))
	}
	if invite.ExpiresAt.IsZero() {
		invite.ExpiresAt = time.Now().Add(time.Hour).Truncate(time.Second)
	}
	return mutation(pq.Create, agentInviteT, 0, 1, apigen.CoreEntityValueOneof{AgentSessionInvite: &invite})
}

func TestAUserCreatesAnAgentSessionInviteForItselfAlone(t *testing.T) {
	store := agentRequestStore(t)
	ctx := context.Background()
	create := func(author apigen.Author, invite apigen.AgentSessionInvite) (*state.Receipt, error) {
		return statetest.WriteEntities(store, author, agentInviteCreate(invite))
	}
	alice := apigen.UserAuthor(1)

	for name, author := range map[string]apigen.Author{
		"another user":                 apigen.UserAuthor(2),
		"an agent session of the user": alice.InAgentSession(4),
		"a service account":            apigen.ServiceAccountAuthor(1).InInstanceSession(7),
		"a node":                       apigen.NodeAuthor(77),
	} {
		if _, err := create(author, apigen.AgentSessionInvite{UserID: 1}); !errors.Is(err, state.ErrDenied) {
			t.Fatalf("%s created an agent session invite of the user: %v, want ErrDenied", name, err)
		}
	}
	if _, err := create(alice, apigen.AgentSessionInvite{}); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("an invite that names no user: %v, want ErrDenied", err)
	}

	for name, invite := range map[string]apigen.AgentSessionInvite{
		"a short key":          {UserID: 1, LinkKey: "short"},
		"a key with a dot":     {UserID: 1, LinkKey: "a.key.of.the.length.of.a.key.and.with.dots"},
		"a limit above 1000":   {UserID: 1, MaxUses: apigen.Some(uint32(1001))},
		"a use":                {UserID: 1, Uses: 1},
		"a revocation":         {UserID: 1, RevokedAt: wholeSecond()},
		"a label with a space": {UserID: 1, Label: " laptop"},
	} {
		if _, err := create(alice, invite); !errors.Is(err, laws.ErrAgentSessionInviteForm) {
			t.Fatalf("%s: %v, want ErrAgentSessionInviteForm", name, err)
		}
	}
	late := time.Now().Add(state.AgentSessionInviteMaxTTL + time.Hour).Truncate(time.Second)
	if _, err := create(alice, apigen.AgentSessionInvite{UserID: 1, ExpiresAt: late}); !errors.Is(err, laws.ErrAgentSessionInviteForm) {
		t.Fatalf("an expiry beyond the longest an invite stays open: %v, want ErrAgentSessionInviteForm", err)
	}
	noLimit := agentInviteCreate(apigen.AgentSessionInvite{UserID: 1})
	noLimit.Entity().Value.AgentSessionInvite.MaxUses = apigen.Maybe[uint32]{}
	if _, err := statetest.WriteEntities(store, alice, noLimit); !errors.Is(err, laws.ErrAgentSessionInviteForm) {
		t.Fatalf("an invite that states no limit: %v, want ErrAgentSessionInviteForm", err)
	}
	noKey := agentInviteCreate(apigen.AgentSessionInvite{UserID: 1})
	noKey.Entity().Value.AgentSessionInvite.LinkKey = ""
	if _, err := statetest.WriteEntities(store, alice, noKey); !errors.Is(err, laws.ErrAgentSessionInviteForm) {
		t.Fatalf("an invite that states no key: %v, want ErrAgentSessionInviteForm", err)
	}
	noExpiry := agentInviteCreate(apigen.AgentSessionInvite{UserID: 1})
	noExpiry.Entity().Value.AgentSessionInvite.ExpiresAt = time.Time{}
	_, err := statetest.WriteEntities(store, alice, noExpiry)
	wantLaw(t, err, apigen.LawAgentSessionInviteStatesItsExpiry)
	_, err = create(alice, apigen.AgentSessionInvite{UserID: 1, MaxUses: apigen.Some(uint32(0))})
	wantLaw(t, err, apigen.LawPositiveU32Positive)
	if rows, err := store.Queries().ListAgentSessionInvites(ctx); err != nil || len(rows) != 0 {
		t.Fatalf("refused creates left the invites %+v, %v", rows, err)
	}

	receipt, err := create(alice, apigen.AgentSessionInvite{UserID: 1, Label: "laptop", MaxUses: apigen.Some(uint32(3)), ExpiresAt: time.Now().Add(365 * 24 * time.Hour).Truncate(time.Second)})
	if err != nil {
		t.Fatalf("a user creates an agent session invite for itself: %v", err)
	}
	id := receipt.Applied[0].Mutation.EntityID()
	got := agentInviteOf(t, store, id)
	if got.UserID != 1 || got.Label != "laptop" || got.MaxUses.Value != 3 || got.Uses != 0 || got.LinkKey != statetest.LinkKey(1) {
		t.Fatalf("the invite = %+v", got)
	}
	if _, err := statetest.RequestAgentSession(store, id, 1, "pickup-1"); err != nil {
		t.Fatalf("a request with the invite a user created: %v", err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func TestAUserRevokesItsOwnAgentSessionInviteAndTheKeyIsKept(t *testing.T) {
	store := agentRequestStore(t)
	receipt, err := statetest.WriteEntities(store, apigen.UserAuthor(1), agentInviteCreate(apigen.AgentSessionInvite{UserID: 1}))
	if err != nil {
		t.Fatal(err)
	}
	id := receipt.Applied[0].Mutation.EntityID()
	key := agentInviteOf(t, store, id).LinkKey
	alice := apigen.UserAuthor(1)
	revoke := func(v *apigen.CoreEntityValueOneof) { v.AgentSessionInvite.RevokedAt = wholeSecond() }

	if err := viewedBy(store, apigen.UserAuthor(2), agentInviteT, id, revoke); !errors.Is(err, state.ErrAgentSessionInviteNotFound) {
		t.Fatalf("another user revoked the invite: %v, want ErrAgentSessionInviteNotFound", err)
	}
	if err := viewedBy(store, apigen.ServiceAccountAuthor(1).InInstanceSession(7), agentInviteT, id, revoke); !errors.Is(err, state.ErrAgentSessionInviteNotFound) {
		t.Fatalf("a service account revoked the invite: %v, want ErrAgentSessionInviteNotFound", err)
	}
	if err := viewedBy(store, alice.InAgentSession(4), agentInviteT, id, revoke); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("an agent session of the user revoked the invite: %v, want ErrDenied", err)
	}
	for name, change := range map[string]func(*apigen.CoreEntityValueOneof){
		"another count of uses": func(v *apigen.CoreEntityValueOneof) { revoke(v); v.AgentSessionInvite.Uses = 4 },
		"another user":          func(v *apigen.CoreEntityValueOneof) { revoke(v); v.AgentSessionInvite.UserID = 2 },
		"another expiry": func(v *apigen.CoreEntityValueOneof) {
			revoke(v)
			v.AgentSessionInvite.ExpiresAt = v.AgentSessionInvite.ExpiresAt.Add(time.Hour)
		},
		"another limit": func(v *apigen.CoreEntityValueOneof) { revoke(v); v.AgentSessionInvite.MaxUses = apigen.Some(uint32(9)) },
		"another key":   func(v *apigen.CoreEntityValueOneof) { revoke(v); v.AgentSessionInvite.LinkKey = statetest.LinkKey(2) },
		"no key":        func(v *apigen.CoreEntityValueOneof) { revoke(v); v.AgentSessionInvite.LinkKey = "" },
		"no revocation": func(v *apigen.CoreEntityValueOneof) { v.AgentSessionInvite.Label = "renamed" },
	} {
		if err := viewedBy(store, alice, agentInviteT, id, change); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
			t.Fatalf("a revoke that states %s: %v, want ErrViewedUpdateChangesMore", name, err)
		}
	}
	if err := viewedBy(store, alice, agentInviteT, id, revoke); err != nil {
		t.Fatalf("a user revokes its agent session invite: %v", err)
	}
	got := agentInviteOf(t, store, id)
	if !got.RevokedAt.Present || got.LinkKey != key {
		t.Fatalf("the revoked invite = %+v, want it revoked with its key", got)
	}
	again := func(v *apigen.CoreEntityValueOneof) {
		v.AgentSessionInvite.RevokedAt = apigen.Some(time.Now().Add(time.Minute).Truncate(time.Second))
	}
	if err := viewedBy(store, alice, agentInviteT, id, again); !errors.Is(err, state.ErrViewedUpdateChangesMore) {
		t.Fatalf("a second revoke: %v, want ErrViewedUpdateChangesMore", err)
	}
	_, err = statetest.RequestAgentSession(store, id, 1, "pickup-1")
	wantAgentRequestRule(t, err, apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_INVITE_CLOSED)
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

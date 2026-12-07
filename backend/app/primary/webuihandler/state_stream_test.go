package webuihandler

import (
	"context"
	"fmt"
	"reflect"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/goutil/pubsubu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/backup"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func lastBlockSeq(t *testing.T, h *Handler) int64 {
	t.Helper()
	return erru.Must(h.Store.Queries().LastBlockSeq(context.Background()))
}

func recvMsg(t *testing.T, msgs <-chan *apigen.EventStreamMsg) *apigen.EventStreamMsg {
	t.Helper()
	deadline := time.After(3 * time.Second)
	for {
		select {
		case m, ok := <-msgs:
			if !ok {
				t.Fatal("stream closed unexpectedly")
			}
			if m.Heartbeat {
				continue
			}
			return m
		case <-deadline:
			t.Fatal("timed out waiting for a stream message")
		}
	}
}

// The first message on a stream is the sidecar statuses, not the snapshot.
func openTestEventStream(t *testing.T, h *Handler, userID uint64) (<-chan *apigen.EventStreamMsg, *apigen.EventStreamMsg) {
	t.Helper()
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	out := make(chan *apigen.EventStreamMsg, 4096)
	go func() {
		defer close(out)
		for msg, err := range h.PostV1GlobalEventStream(apigen.Context{Ctx: ctx, User: &apigen.User{ID: userID}}, &apigen.EventStreamRequest{}) {
			if err != nil {
				return
			}
			select {
			case out <- msg:
			case <-ctx.Done():
				return
			}
		}
	}()
	side := recvMsg(t, out)
	if !side.SecretsStatus.Present || !side.BackupStatus.Present || !side.IngressDiagnostics.Present || hasFrames(side) {
		t.Fatalf("first message is not the sidecar statuses: %+v", side)
	}
	opening := recvMsg(t, out)
	if !hasFrames(opening) || !opening.NodeAccess.Present {
		t.Fatalf("second message is not the snapshot with the node access list: %+v", opening)
	}
	return out, opening
}

func startTestEventStream(t *testing.T, h *Handler, userID uint64) <-chan *apigen.EventStreamMsg {
	t.Helper()
	out, _ := openTestEventStream(t, h, userID)
	return out
}

func TestBackupStatusIsIndependentOfCoreSequenceAndMutex(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	h.BackupStatus = &backup.StatusPublisher{}
	updates := startTestEventStream(t, h, 1)
	before := lastBlockSeq(t, h)
	status := apigen.BackupStatus{AssetPending: 2}
	published := make(chan struct{})
	h.Store.Mu.Lock()
	go func() { h.BackupStatus.Publish(status); close(published) }()
	select {
	case <-published:
	case <-time.After(time.Second):
		t.Error("backup publication waited for the core mutex")
	}
	h.Store.Mu.Unlock()
	msg := recvMsg(t, updates)
	if hasFrames(msg) || msg.BlockSeq != 0 || !msg.BackupStatus.Present || !reflect.DeepEqual(msg.BackupStatus.Value, status) {
		t.Fatalf("backup status was sequenced or lost: %+v", msg)
	}
	if lastBlockSeq(t, h) != before {
		t.Fatal("backup publication dirtied the database")
	}
}

func TestSidecarValuesAreFrozen(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	h.secretsUpdates.Notify(apigen.SecretsStatusResponse{Unlocked: true})
	before, err := h.PostV1GlobalEvents(enforceCtx(1, false), &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatal(err)
	}
	h.secretsUpdates.Notify(apigen.SecretsStatusResponse{Unlocked: false})
	if !before.SecretsStatus.Value.Unlocked {
		t.Fatal("later publication changed an earlier message")
	}
}

func TestTheStreamSendsTheFrameOfACommit(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	updates, opening := openTestEventStream(t, h, 1)
	if opening.BlockSeq != lastBlockSeq(t, h) {
		t.Fatalf("the snapshot is at block %d and the store at %d", opening.BlockSeq, lastBlockSeq(t, h))
	}
	created, err := seedPlainValue(h.Store, "marker", 1, 0, "ready")
	if err != nil {
		t.Fatal(err)
	}
	msg := recvMsg(t, updates)
	if !hasFrames(msg) || msg.BlockSeq != created.Meta.BlockSeq() || foldMsg(msg, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)[created.PlainValueID] == nil {
		t.Fatalf("the commit did not arrive as one frame at its block: %+v", msg)
	}
}

func TestObservedStatusIsOneSequencedFrame(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	node := ensureTestNode(h.Store, "primary", "primary")
	f := followUser(t, h, 1)
	before := lastBlockSeq(t, h)
	nodes.Connected(h.Store, node.ID, "", time.Now())
	msgs := f.drain()
	element := statetree.NodeObservedStatus(node.ID)
	counted := statetree.Counts(statetree.Reported, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS)
	if len(msgs) != 1 || sentOf(frameOf(msgs[0])).Len() != 4 || !frameOf(msgs[0]).Core.Present {
		t.Fatalf("observation was lost or mixed with other leaves: %+v", msgs)
	}
	status := foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS)[node.ID]
	if status == nil || !status.Value.NodeObservedStatus.IsConnected {
		t.Fatalf("the frame does not hold the status: %+v", msgs[0])
	}
	changes := frameOf(msgs[0]).Reported.Value.Changes
	leaf, err := apigen.DecodeStateLeaf(changes[1].Leaf)
	if err != nil || !slices.Equal(changes[1].Path, statetree.StatusVersionsDescriptor(element).Path) || leaf.Value.List == nil || leaf.Value.List.Count != 1 {
		t.Fatalf("the frame does not hold the descriptor of the statuses the node had: %+v, %v", changes[1], err)
	}
	if !slices.Equal(changes[0].Path, statetree.StatusID(element).Path) || !slices.Equal(changes[2].Path, statetree.StatusVersion(element, 1).Path) || !slices.Equal(changes[3].Path, counted.Path) {
		t.Fatalf("the frame does not hold the id of the node, the status as version 1 and the count of the statuses: %+v", changes)
	}
	if msgs[0].BlockSeq != before+1 || lastBlockSeq(t, h) != before+1 {
		t.Fatal("observation did not write exactly one block")
	}
	nodes.Disconnected(h.Store, node.ID)
	changes = frameOf(f.drain()[0]).Reported.Value.Changes
	if len(changes) != 4 || !slices.Equal(changes[0].Path, statetree.StatusVersionsDescriptor(element).Path) ||
		!changes[1].Removed || !slices.Equal(changes[1].Path, statetree.StatusVersion(element, 1).Path) ||
		changes[2].Removed || !slices.Equal(changes[2].Path, statetree.StatusVersion(element, 2).Path) {
		t.Fatalf("the next status is not the descriptor, the removal of version 1 and version 2: %+v", changes)
	}
	leaf, err = apigen.DecodeStateLeaf(changes[3].Leaf)
	if err != nil || !slices.Equal(changes[3].Path, counted.Path) || !reflect.DeepEqual(*leaf.Value.NodeStatusCounts, apigen.NodeStatusCounts{Total: 2, Latest: 1}) {
		t.Fatalf("the count of the statuses of nodes is not two with one the latest: %+v, %v", leaf.Value.NodeStatusCounts, err)
	}
}

func TestCreatingCoreArrivesWithItsObservation(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	f := followUser(t, h, 1)
	ctx := context.Background()
	if err := state.Write(h.Store, h.Store.Self(), func(q *pq.Queries, b *state.Block) error {
		row, err := q.NewNode(ctx, apigen.Node{
			Status:   apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED,
			Operator: apigen.NodeOperator{Name: "worker", Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}},
			Reported: apigen.NodeReported{Identifier: "worker", UnderlayAddress: mustAddr("192.0.2.2"), HostAddresses: []apigen.IpAddress{}},
		})
		if err != nil {
			return err
		}
		status := &apigen.NodeObservedStatus{NodeID: row.Event.NodeID, RemoteAddress: "192.0.2.2"}
		status.BumpUpdatedAt()
		b.Apply(ctx, pq.NodeMutation(pq.Create, &row.Event.Value), pq.NodeObservedStatusMutation(1, status))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	msgs := f.drain()
	if len(msgs) != 1 || len(foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_NODE)) != 1 || len(foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS)) != 1 {
		t.Fatalf("creating core and observation were not one frame: %+v", msgs)
	}
	if !msgs[0].NodeAccess.Present || len(msgs[0].NodeAccess.Value.Items) != 2 {
		t.Fatalf("a new node did not arrive with the node access list: %+v", msgs[0].NodeAccess)
	}
	f.assertCurrent("after the create of a node with its status")
}

func TestSessionUpdatesReachOnlyTheirOwner(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	a, b := followUser(t, h, 1), followUser(t, h, 2)
	before := lastBlockSeq(t, h)
	for _, userID := range []uint64{1, 2} {
		if err := h.agentSessions().InsertAgentSession(agentsessions.Record{ID: fmt.Sprint(userID), UserID: userID, CreatedAt: time.Now(), Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING}, h.Store.Self()); err != nil {
			t.Fatal(err)
		}
		if err := users.InsertUserSession(h.Store, users.UserSession{ID: "u" + fmt.Sprint(userID), UserID: userID, CreatedAt: time.Now(), ExpiresAt: time.Now().Add(time.Hour), TokenHash: []byte{1}}); err != nil {
			t.Fatal(err)
		}
	}
	for i, f := range []*testFollower{a, b} {
		owner := uint64(i + 1)
		all := f.drain()
		if want := map[uint64]int{1: 4, 2: 2}[owner]; len(all) != want {
			t.Fatalf("user %d received %d messages for the four session writes, want %d: a cluster admin receives every block, and another user the blocks that change what it holds", owner, len(all), want)
		}
		msgs := slices.DeleteFunc(all, func(m *apigen.EventStreamMsg) bool {
			return len(foldMsg(m, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION))+len(foldMsg(m, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION)) == 0
		})
		if len(msgs) != 2 {
			t.Fatalf("user %d received %d messages with a session for its two session writes: %s", owner, len(msgs), frameText(msgs...))
		}
		agents, sessions := foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION), foldMsg(msgs[1], apigen.CoreEntityType_CORE_ENTITY_USER_SESSION)
		if len(agents) != 1 || len(sessions) != 1 || len(foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_USER_SESSION)) != 0 {
			t.Fatalf("session frames of user %d: %+v", owner, msgs)
		}
		for _, e := range agents {
			if e.Value.AgentSession.UserID != owner || e.Value.AgentSession.Token.Value.Hash.Present {
				t.Fatalf("agent session reached the wrong owner or carries its hash: %+v", e.Value.AgentSession)
			}
		}
		for _, e := range sessions {
			if e.Value.UserSession.UserID != owner || e.Value.UserSession.TokenHash.Present {
				t.Fatalf("user session reached the wrong owner or carries its hash: %+v", e.Value.UserSession)
			}
		}
		if msgs[0].BlockSeq <= before || msgs[1].BlockSeq <= msgs[0].BlockSeq {
			t.Fatalf("session commits were not sequenced in order: %d %d after %d", msgs[0].BlockSeq, msgs[1].BlockSeq, before)
		}
		f.assertCurrent("after the session writes")
	}
	if lastBlockSeq(t, h) != before+4 {
		t.Fatal("each session write must be one block")
	}
	opening := visibleOpening(t, h, enforceCtx(1, false))
	agents, sessions := opening[apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION], opening[apigen.CoreEntityType_CORE_ENTITY_USER_SESSION]
	if len(agents) != 1 || len(sessions) != 1 {
		t.Fatalf("bootstrap leaked another user's sessions: %+v %+v", agents, sessions)
	}
	for _, e := range agents {
		if e.Value.AgentSession.UserID != 1 {
			t.Fatalf("bootstrap leaked agent session %+v", e.Value.AgentSession)
		}
	}
	for _, e := range sessions {
		if e.Value.UserSession.UserID != 1 {
			t.Fatalf("bootstrap leaked user session %+v", e.Value.UserSession)
		}
	}
}

// A grant changes the scope of the user it selects in the frame of its own
// commit, with no snapshot, and sends nothing to a user it does not select.
func TestAGrantChangesTheScopeOfTheUserItSelectsAndNoOther(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	hidden, err := seedPlainValue(h.Store, "staging-only", staging.ID, 0, "value")
	if err != nil {
		t.Fatal(err)
	}
	a, b := followUser(t, h, 2), followUser(t, h, 3)
	if a.holds(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, hidden.PlainValueID) || a.holds(apigen.CoreEntityType_CORE_ENTITY_SPACE, staging.ID) {
		t.Fatal("user 2 holds the staging space before the grant")
	}
	grant, err := seedGrant(h.Store, clusterAdminGrant(2))
	if err != nil {
		t.Fatal(err)
	}
	msgs := a.drain()
	if len(msgs) != 1 || foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)[hidden.PlainValueID] == nil ||
		foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)[grant.ID] == nil || foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_SPACE)[staging.ID] == nil {
		t.Fatalf("the grant did not arrive with what it reveals, in one frame: %+v", msgs)
	}
	a.assertCurrent("after the grant")
	if msgs := b.drain(); len(msgs) != 0 {
		t.Fatalf("a grant for user 2 reached user 3: %s", frameText(msgs...))
	}
	if err := seedGrantDelete(h.Store, grant.ID); err != nil {
		t.Fatal(err)
	}
	msgs = a.drain()
	if len(msgs) != 1 || len(foldOpening(msgs[0])) != 0 {
		t.Fatalf("a revocation is one frame of removals: %+v", msgs)
	}
	if a.holds(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, hidden.PlainValueID) || a.holds(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, grant.ID) || a.holds(apigen.CoreEntityType_CORE_ENTITY_SPACE, staging.ID) {
		t.Fatal("user 2 still holds what the revoked grant revealed")
	}
	a.assertCurrent("after the revocation")
	if msgs := b.drain(); len(msgs) != 0 {
		t.Fatalf("a revocation for user 2 reached user 3: %+v", msgs)
	}
}

func TestSubscriberOverflowEndsStreamAndReconnectBootstraps(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	ready, release, done := make(chan struct{}), make(chan struct{}), make(chan struct{})
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	go func() {
		defer close(done)
		for msg, err := range h.PostV1GlobalEventStream(apigen.Context{Ctx: ctx, User: &apigen.User{ID: 1}}, &apigen.EventStreamRequest{}) {
			if err != nil {
				return
			}
			if hasFrames(msg) {
				close(ready)
				<-release
			}
		}
	}()
	<-ready
	for i := 0; i <= pubsubu.DefaultChanBuffer; i++ {
		h.secretsUpdates.Notify(apigen.SecretsStatusResponse{Unlocked: i%2 == 0})
	}
	close(release)
	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatal("closed subscriber did not end stream")
	}
	// A fresh connection always repairs the gap with a snapshot.
	startTestEventStream(t, h, 1)
}

func TestAStateSubscriberThatOverflowsIsClosed(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	f := followUser(t, h, 1)
	for i := 0; i <= state.SubscriberBuffer; i++ {
		if _, err := seedPlainValue(h.Store, fmt.Sprintf("v%d", i), 1, 0, "x"); err != nil {
			t.Fatal(err)
		}
	}
	open := 0
	for range f.updates {
		open++
	}
	if open != state.SubscriberBuffer {
		t.Fatalf("a subscriber that fell %d commits behind kept %d messages and was not closed", state.SubscriberBuffer+1, open)
	}
}

func TestACommitOutsideTheScopeSendsNothing(t *testing.T) {
	h, hidden := newEnforcementTestHandler(t)
	f := followUser(t, h, 3)
	if _, err := seedPlainValue(h.Store, "hidden", hidden.ID, 0, "private"); err != nil {
		t.Fatal(err)
	}
	if msgs := f.drain(); len(msgs) != 0 {
		t.Fatalf("a commit in a space the viewer does not take was sent: %+v", msgs)
	}
	visible, err := seedPlainValue(h.Store, "visible", 1, 0, "public")
	if err != nil {
		t.Fatal(err)
	}
	if msgs := f.drain(); len(msgs) != 1 || msgs[0].BlockSeq != visible.Meta.BlockSeq() || foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)[visible.PlainValueID] == nil {
		t.Fatalf("the next commit inside the scope did not arrive at its block: %+v", msgs)
	}
	f.assertCurrent("after both writes")
}

func TestANetworkPolicyLeavesAndEntersAScopeWithItsPeers(t *testing.T) {
	h, hidden := newEnforcementTestHandler(t)
	policy := func(space uint64) *apigen.NetworkPolicy {
		return &apigen.NetworkPolicy{Action: apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW, Source: spacePeer(space), Destination: spacePeer(space)}
	}
	created := writeNetworkPolicyForTest(t, h.Store, 0, policy(1))
	limited, admin := followUser(t, h, 2), followUser(t, h, 1)
	kind := apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY
	if !limited.holds(kind, created.NetworkPolicyID) {
		t.Fatal("a policy between spaces the viewer sees is not in its snapshot")
	}
	changed := writeNetworkPolicyForTest(t, h.Store, created.NetworkPolicyID, policy(hidden.ID))
	msgs := limited.drain()
	if len(msgs) != 1 || !slices.Equal(limited.lost(kind), []uint64{created.NetworkPolicyID}) || len(foldMsg(msgs[0], kind)) != 0 {
		t.Fatalf("a policy that moved to a hidden space was not removed: %s", frameText(msgs...))
	}
	if msgs := admin.drain(); len(msgs) != 1 || len(foldMsg(msgs[0], kind)) != 1 || len(admin.lost(kind)) != 0 {
		t.Fatalf("the admin did not receive the changed policy: %s", frameText(msgs...))
	}
	writeNetworkPolicyForTest(t, h.Store, changed.NetworkPolicyID, policy(1))
	if msgs := limited.drain(); len(msgs) != 1 || foldMsg(msgs[0], kind)[created.NetworkPolicyID] == nil {
		t.Fatalf("a policy that came back into view did not arrive: %+v", msgs)
	}
	limited.assertCurrent("after the policy came back")
	admin.assertCurrent("after the policy came back")
}

func TestAGrantDeleteIsARemovalForWhoHeldIt(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	hidden, err := seedPlainValue(h.Store, "staging-only", staging.ID, 0, "value")
	if err != nil {
		t.Fatal(err)
	}
	grant, err := seedGrant(h.Store, clusterAdminGrant(2))
	if err != nil {
		t.Fatal(err)
	}
	if plainValues := visibleOpening(t, h, enforceCtx(2, false))[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE]; len(plainValues) != 1 || plainValues[hidden.PlainValueID] == nil {
		t.Fatal("grant did not reveal the staging config")
	}
	admin, affected, other := followUser(t, h, 1), followUser(t, h, 2), followUser(t, h, 3)
	if err := seedGrantDelete(h.Store, grant.ID); err != nil {
		t.Fatal(err)
	}
	kind := apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT
	msgs := admin.drain()
	if len(msgs) != 1 || sentOf(frameOf(msgs[0])).Len() != 2 || !slices.Equal(admin.lost(kind), []uint64{grant.ID}) {
		t.Fatalf("admin did not receive the removal of the grant and the count of the grants alone: %s", frameText(msgs...))
	}
	affected.drain()
	if affected.holds(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, hidden.PlainValueID) || affected.holds(kind, grant.ID) {
		t.Fatal("revocation did not remove the grant and the formerly visible config")
	}
	for id, e := range affected.fold()[kind] {
		if id == grant.ID || !authz.GrantSelects(e.Value.AuthzGrant, authz.User(2)) {
			t.Fatal("the user holds the revoked grant or another user's grant")
		}
	}
	affected.assertCurrent("after the revocation")
	if msgs := other.drain(); len(msgs) != 0 {
		t.Fatalf("grant revocation reached another user: %+v", msgs)
	}
}

func writeNetworkPolicyForTest(t *testing.T, s *state.Engine, id uint64, policy *apigen.NetworkPolicy) *pq.NetworkPolicyEvent {
	t.Helper()
	ctx := context.Background()
	var event *pq.NetworkPolicyEvent
	if err := state.Write(s, apigen.UserAuthor(1), func(q *pq.Queries, b *state.Block) error {
		value := *policy
		event = &pq.NetworkPolicyEvent{Value: value}
		kind := pq.Create
		if id == 0 {
			next, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
			if err != nil {
				return err
			}
			event.NetworkPolicyID = next
		} else {
			if _, err := q.GetNetworkPolicy(ctx, id); err != nil {
				return err
			}
			event.NetworkPolicyID, kind = id, pq.Update
		}
		event.Meta = b.Apply(ctx, pq.NetworkPolicyMutation(kind, event.NetworkPolicyID, value))[0].Metadata
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return event
}

func TestGrantSelectorDecidesWhoHoldsTheGrant(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	sel := anySelector()
	sel.Permissions = exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW)
	sel.Spaces = exactSpaces(staging.ID)
	admin, two, three := followUser(t, h, 1), followUser(t, h, 2), followUser(t, h, 3)
	kind := apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT
	check := func(step string, id uint64, adminRemoved, twoHolds, threeHolds bool) {
		t.Helper()
		msgs := admin.drain()
		want := 1
		if step == "create" || step == "delete" {
			want = 2
		}
		if len(msgs) != 1 || sentOf(frameOf(msgs[0])).Len() != want {
			t.Fatalf("%s: a cluster admin the grant does not select received %s, want the grant, and the count of the grants when it changes", step, frameText(msgs...))
		}
		if removed := slices.Equal(admin.lost(kind), []uint64{id}); removed != adminRemoved || (!adminRemoved && foldMsg(msgs[0], kind)[id] == nil) {
			t.Fatalf("%s: the access manager's frame is not the grant: %s", step, frameText(msgs...))
		}
		for user, f := range map[uint64]*testFollower{2: two, 3: three} {
			want := twoHolds
			if user == 3 {
				want = threeHolds
			}
			if got := f.holds(kind, id); got != want {
				t.Fatalf("%s: user %d holds the grant = %v, want %v", step, user, got, want)
			}
			if got := f.holds(apigen.CoreEntityType_CORE_ENTITY_SPACE, staging.ID); got != want {
				t.Fatalf("%s: user %d holds the staging space = %v, want %v", step, user, got, want)
			}
			f.assertCurrent(step)
		}
	}

	grant, err := seedGrant(h.Store, &apigen.AuthzGrant{Name: apigen.Some("staging_view"), Users: authz.AllUsersExcluding(1, 3), Grant: ruleSource(allowRule(sel))})
	if err != nil {
		t.Fatal(err)
	}
	check("create", grant.ID, false, true, false)

	grant.Users = authz.AllUsersExcluding(1)
	if _, err := seedGrantUpdate(h.Store, grant.ID, grant); err != nil {
		t.Fatal(err)
	}
	check("widen", grant.ID, false, true, true)

	grant.Users = authz.ExactUsers(2)
	if _, err := seedGrantUpdate(h.Store, grant.ID, grant); err != nil {
		t.Fatal(err)
	}
	check("narrow", grant.ID, false, true, false)

	if err := seedGrantDelete(h.Store, grant.ID); err != nil {
		t.Fatal(err)
	}
	check("delete", grant.ID, true, false, false)
}

func TestTheCountsAndEveryBlockFrameGoToAClusterAdminAlone(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin, other := followUser(t, h, 1), followUser(t, h, 2)
	counts := func(f *testFollower) int {
		n := 0
		f.held.Each(func(r statetree.Ref, _ []byte) {
			if len(r.Path) == 2 && r.Path[0] == statetree.AllCounts(r.Tree).Path[0] {
				n++
			}
		})
		return n
	}
	types := len(pq.ReducedTypes())
	if counts(admin) != types || counts(other) != 0 {
		t.Fatalf("the cluster admin opens with %d counts and another user with %d, want %d and none", counts(admin), counts(other), types)
	}
	hidden := func() {
		t.Helper()
		if _, err := seedPlainValue(h.Store, fmt.Sprint("staging-only-", lastBlockSeq(t, h)), staging.ID, 0, "value"); err != nil {
			t.Fatal(err)
		}
	}
	everyBlock := func(f *testFollower, who string) {
		t.Helper()
		msgs := f.drain()
		if len(msgs) != 1 {
			t.Fatalf("%s received %d messages for one block", who, len(msgs))
		}
		var head state.Head
		h.Store.View(func() { head = h.Store.Head() })
		frame := frameOf(msgs[0])
		if !reflect.DeepEqual(frame.Block, head.Block) || head.Block.Time == 0 || !frame.Core.Present ||
			!frame.Reported.Present || len(frame.Reported.Value.Changes) != 0 {
			t.Fatalf("%s did not receive the block with both frames at the last block, the reported one with no change: %s", who, frameText(msgs...))
		}
		if head.LogBytes == 0 || frame.LogSizeBytes != uint64(head.LogBytes) {
			t.Fatalf("%s was sent a log of %d bytes at a block where it is %d", who, frame.LogSizeBytes, head.LogBytes)
		}
	}
	opensWith := func(userID uint64) uint64 {
		t.Helper()
		msg, err := h.PostV1GlobalEvents(apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: userID}}, &apigen.EventStreamRequest{})
		if err != nil {
			t.Fatal(err)
		}
		return msg.Block.Value.LogSizeBytes
	}
	if size := opensWith(1); size == 0 || size != uint64(h.Store.Head().LogBytes) {
		t.Fatalf("the cluster admin opens with a log of %d bytes, and it is %d", size, h.Store.Head().LogBytes)
	}
	if size := opensWith(2); size != 0 {
		t.Fatalf("a user who is no cluster admin opens with the size of the log, %d bytes", size)
	}
	hidden()
	everyBlock(admin, "the cluster admin")
	if msgs := other.drain(); len(msgs) != 0 {
		t.Fatalf("a user was sent a block that changes nothing it holds: %s", frameText(msgs...))
	}
	grant, err := seedGrant(h.Store, clusterAdminGrant(2))
	if err != nil {
		t.Fatal(err)
	}
	admin.drain()
	other.drain()
	if counts(other) != types {
		t.Fatalf("a user made a cluster admin holds %d counts, want %d", counts(other), types)
	}
	hidden()
	everyBlock(other, "the user made a cluster admin")
	other.assertCurrent("as a cluster admin")
	admin.drain()
	if err := seedGrantDelete(h.Store, grant.ID); err != nil {
		t.Fatal(err)
	}
	other.drain()
	if counts(other) != 0 {
		t.Fatalf("a user who is no longer a cluster admin holds %d counts", counts(other))
	}
	hidden()
	if msgs := other.drain(); len(msgs) != 0 {
		t.Fatalf("a user who is no longer a cluster admin was sent a block that changes nothing it holds: %s", frameText(msgs...))
	}
	other.assertCurrent("after the grant was deleted")
}

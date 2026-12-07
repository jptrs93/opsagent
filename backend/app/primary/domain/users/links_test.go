package users_test

import (
	"context"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestLinksWithoutAKeyAreRevokedOnceAndTheOthersAreLeft(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { store.Close() })
	store.OnFatal = func(_ context.Context, err error) { panic(err) }
	ctx := context.Background()
	statetest.WriteUser(store, &apigen.User{ID: 1, Name: apigen.Some("alice"), Status: apigen.UserStatus_USER_STATUS_ACTIVE})
	later := time.Now().Add(time.Hour).Truncate(time.Second)
	before := apigen.Some(time.Now().Add(-time.Hour).Truncate(time.Second))

	ids := map[string]uint64{}
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		next := func(name string, t apigen.CoreEntityType) uint64 {
			id, err := q.NextEntityID(ctx, t)
			if err != nil {
				panic(err)
			}
			ids[name] = id
			return id
		}
		for name, invite := range map[string]apigen.UserInvite{
			"user invite":         {ExpiresAt: later},
			"keyed user invite":   {ExpiresAt: later, LinkKey: statetest.LinkKey(1)},
			"revoked user invite": {ExpiresAt: later, RevokedAt: before},
		} {
			b.Apply(ctx, pq.UserInviteMutation(pq.Create, next(name, apigen.CoreEntityType_CORE_ENTITY_USER_INVITE), invite))
		}
		for name, recovery := range map[string]apigen.UserRecovery{
			"recovery":          {UserID: 1, ExpiresAt: later},
			"keyed recovery":    {UserID: 1, ExpiresAt: later, LinkKey: statetest.LinkKey(2)},
			"redeemed recovery": {UserID: 1, ExpiresAt: later, RedeemedAt: before},
		} {
			b.Apply(ctx, pq.UserRecoveryMutation(pq.Create, next(name, apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY), recovery))
		}
		for name, invite := range map[string]apigen.NodeInvite{
			"node invite":       {},
			"keyed node invite": {LinkKey: statetest.LinkKey(3)},
		} {
			b.Apply(ctx, pq.NodeInviteMutation(pq.Create, next(name, apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE), invite))
		}
		for name, invite := range map[string]apigen.AgentSessionInvite{
			"agent invite":       {UserID: 1, ExpiresAt: later},
			"keyed agent invite": {UserID: 1, ExpiresAt: later, LinkKey: statetest.LinkKey(4)},
		} {
			b.Apply(ctx, pq.AgentSessionInviteMutation(pq.Create, next(name, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE), invite))
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}

	if n, err := users.RevokeLinksWithoutKey(store); err != nil || n != 4 {
		t.Fatalf("RevokeLinksWithoutKey = %d, %v, want the 4 open links that hold no key", n, err)
	}
	q := store.Queries()
	revoked := map[string]apigen.Maybe[time.Time]{}
	for name, id := range ids {
		switch name {
		case "user invite", "keyed user invite", "revoked user invite":
			row, err := q.GetUserInvite(ctx, id)
			if err != nil {
				t.Fatal(err)
			}
			revoked[name] = row.Invite.RevokedAt
		case "recovery", "keyed recovery", "redeemed recovery":
			row, err := q.GetUserRecovery(ctx, id)
			if err != nil {
				t.Fatal(err)
			}
			revoked[name] = row.Recovery.RevokedAt
		case "node invite", "keyed node invite":
			row, err := q.GetNodeInvite(ctx, id)
			if err != nil {
				t.Fatal(err)
			}
			revoked[name] = row.Invite.RevokedAt
		default:
			row, err := q.GetAgentSessionInvite(ctx, id)
			if err != nil {
				t.Fatal(err)
			}
			revoked[name] = row.Invite.RevokedAt
		}
	}
	for name, at := range revoked {
		switch name {
		case "user invite", "recovery", "node invite", "agent invite":
			if !at.Present {
				t.Fatalf("the %s that holds no key is not revoked", name)
			}
		case "revoked user invite":
			if !at.Present || !at.Value.Equal(before.Value) {
				t.Fatalf("the invite that was revoked is revoked at %v, want the time it had", at)
			}
		default:
			if at.Present {
				t.Fatalf("the %s is revoked", name)
			}
		}
	}

	head := store.Head().Block.BlockSeq
	if n, err := users.RevokeLinksWithoutKey(store); err != nil || n != 0 {
		t.Fatalf("a second RevokeLinksWithoutKey = %d, %v, want nothing left to revoke", n, err)
	}
	if got := store.Head().Block.BlockSeq; got != head {
		t.Fatalf("a run that revokes nothing wrote block %d after %d", got, head)
	}
	statetest.AssertRebuildReproducesSnapshot(t, q)
}

package statetest

import (
	"context"
	"crypto/sha256"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// AgentSessionInvite writes an agent session invite as the primary and
// returns its id. An invite that states no expiry expires in an hour.
func AgentSessionInvite(s *state.Engine, invite apigen.AgentSessionInvite) uint64 {
	ctx := context.Background()
	var id uint64
	err := state.Write(s, s.Self(), func(q *pq.Queries, b *state.Block) error {
		var err error
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE); err != nil {
			return err
		}
		if !invite.TokenHash.Present {
			sum := sha256.Sum256(fmt.Appendf(nil, "agent session invite %d", id))
			invite.TokenHash = apigen.Some(sum[:])
		}
		if invite.ExpiresAt.IsZero() {
			invite.ExpiresAt = b.Now().Add(time.Hour).Truncate(time.Second)
		}
		b.Apply(ctx, pq.AgentSessionInviteMutation(pq.Create, id, invite))
		return nil
	})
	if err != nil {
		panic(fmt.Sprintf("agent session invite: %v", err))
	}
	return id
}

// AgentSessionRequest is the request of an agent for a session of the user
// in its normal form, as the invite states it.
func AgentSessionRequest(invite, user uint64, sessionID string) apigen.AgentSession {
	return apigen.AgentSession{
		SessionID:    sessionID,
		UserID:       user,
		Status:       apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING,
		ApprovalCode: apigen.Some("K7M-4QP2"),
		Invite:       apigen.Some(invite),
	}
}

// AgentSessionRequestOperation is the request for the agent session, as
// the invite authors it.
func AgentSessionRequestOperation(invite uint64, session apigen.AgentSession) state.Operation {
	m := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSession: &session}})
	m.Header.Version = 1
	return state.Operation{
		Author:    apigen.AgentSessionInviteAuthor(invite),
		Group:     apigen.OperationGroup_OPERATION_GROUP_AGENT_SESSION_REQUEST,
		Mutations: []apigen.Mutation{m},
	}
}

// RequestAgentSession submits the request of an agent for a session of the
// user with the invite.
func RequestAgentSession(s *state.Engine, invite, user uint64, sessionID string) (*state.Receipt, error) {
	ctx := context.Background()
	return s.Submit(ctx, AgentSessionRequestOperation(invite, AgentSessionRequest(invite, user, sessionID))).Wait(ctx)
}

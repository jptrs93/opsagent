package agentsessions

import (
	"context"
	"database/sql"
	"errors"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var ErrNotFound = errors.New("agent session not found")

// Service writes agent sessions. A write that changed nothing writes no
// block.
type Service struct {
	store *state.Engine
}

func New(store *state.Engine) *Service { return &Service{store: store} }

// Record is a stored agent session. TokenHash is the SHA-256 of the
// issued token; the plaintext is never persisted. A session that is still a
// pending request has no token at all: TokenHash, TokenPrefix, and ExpiresAt
// stay zero until it is approved and collected.
type Record struct {
	ID                string
	EntityID          uint64
	UserID            uint64
	CreatedAt         time.Time
	ExpiresAt         time.Time
	TokenHash         []byte
	TokenPrefix       string
	Status            apigen.AgentSessionStatus
	RequestingAddress string
	ApprovalCode      string
	ApprovedAt        time.Time
}

// Collected reports whether this session's token has been minted. Approval on
// its own does not mint one, so this is what separates a session waiting to be
// picked up from a live one.
func (r Record) Collected() bool { return len(r.TokenHash) > 0 }

func (s *Service) InsertAgentSession(rec Record, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION)
		if err != nil {
			return err
		}
		doc := ToProto(rec)
		if doc.Token.Present {
			doc.Token.Value.Hash = apigen.Some(rec.TokenHash)
		}
		b.Apply(ctx, pq.AgentSessionMutation(pq.Create, id, doc))
		return nil
	})
}

// FetchAgentSession returns ErrNotFound when no session carries the id.
func (s *Service) FetchAgentSession(id string) (Record, error) {
	row, err := s.store.Queries().GetAgentSession(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return Record{}, ErrNotFound
	}
	if err != nil {
		return Record{}, err
	}
	return agentSessionRowToRecord(row), nil
}

func (s *Service) ListAgentSessionsForUser(userID uint64) ([]Record, error) {
	rows, err := s.store.Queries().ListAgentSessionsForUser(context.Background(), userID)
	if err != nil {
		return nil, err
	}
	out := make([]Record, 0, len(rows))
	for _, row := range rows {
		out = append(out, agentSessionRowToRecord(row))
	}
	return out, nil
}

// appendTransition applies change to the live row and publishes the result
// as an update; a change that returns false writes nothing.
func (s *Service) appendTransition(id string, author apigen.Author, change func(row *pq.AgentSession) bool) (bool, error) {
	ctx := context.Background()
	var changed bool
	err := state.Write(s.store, author, func(q *pq.Queries, b *state.Block) error {
		row, err := q.GetAgentSession(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		}
		if err != nil {
			return err
		}
		if !change(&row) {
			return nil
		}
		changed = true
		b.Apply(ctx, pq.AgentSessionMutation(pq.Update, row.ID, row.Entity()))
		return nil
	})
	return changed, err
}

// ClaimAgentSessionToken records a freshly minted token against an approved
// session and reports whether this caller was the one that claimed it. A false
// return means another request got there first; the caller must discard the
// token it minted rather than hand out a second working credential.
func (s *Service) ClaimAgentSessionToken(id string, tokenHash []byte, tokenPrefix string, expiresAt time.Time) (bool, error) {
	return s.appendTransition(id, s.store.Self(), func(row *pq.AgentSession) bool {
		if row.Status != int64(apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED) || len(row.TokenHash) != 0 {
			return false
		}
		row.TokenHash, row.TokenPrefix, row.ExpiresAt = tokenHash, tokenPrefix, unixOrZero(expiresAt)
		return true
	})
}

func unixOrZero(t time.Time) int64 {
	if t.IsZero() {
		return 0
	}
	return t.Unix()
}
func timeOrZero(unix int64) time.Time {
	if unix == 0 {
		return time.Time{}
	}
	return time.Unix(unix, 0)
}

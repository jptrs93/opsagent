package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// AgentSessionInviteRow is one agent session invite with its token hash and
// the envelope of its last write.
type AgentSessionInviteRow struct {
	Invite apigen.AgentSessionInvite
	Meta   apigen.WriteMetadata
}

func scanAgentSessionInviteRow(row scanner) (AgentSessionInviteRow, error) {
	var r AgentSessionInviteRow
	var blob []byte
	if err := row.Scan(&blob, metadataInto(&r.Meta)); err != nil {
		return r, err
	}
	invite, err := apigen.DecodeAgentSessionInvite(blob)
	if err != nil {
		return r, fmt.Errorf("agent session invite: %w", err)
	}
	r.Invite = *invite
	return r, nil
}

// GetAgentSessionInvite returns the invite, or sql.ErrNoRows.
func (q *Queries) GetAgentSessionInvite(ctx context.Context, id uint64) (AgentSessionInviteRow, error) {
	return scanAgentSessionInviteRow(q.db.QueryRowContext(ctx, `SELECT data_blob, metadata FROM agent_session_invites WHERE id = ?`, id))
}

func (q *Queries) listAgentSessionInvites(ctx context.Context, where string, args ...any) ([]AgentSessionInviteRow, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT data_blob, metadata FROM agent_session_invites `+where, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []AgentSessionInviteRow
	for rows.Next() {
		r, err := scanAgentSessionInviteRow(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

func (q *Queries) ListAgentSessionInvites(ctx context.Context) ([]AgentSessionInviteRow, error) {
	return q.listAgentSessionInvites(ctx, `ORDER BY id`)
}

func (q *Queries) ListAgentSessionInvitesForUser(ctx context.Context, userID uint64) ([]AgentSessionInviteRow, error) {
	return q.listAgentSessionInvites(ctx, `WHERE user_id = ? ORDER BY id`, userID)
}

func (q *Queries) reduceAgentSessionInvite(ctx context.Context, md *apigen.WriteMetadata, id uint64, invite *apigen.AgentSessionInvite) error {
	if invite == nil {
		return fmt.Errorf("payload has no invite")
	}
	if !invite.TokenHash.Present {
		return fmt.Errorf("payload has no token hash")
	}
	value := *invite
	value.ID = id
	return q.exec(ctx, `INSERT INTO agent_session_invites (id, user_id, data_blob, metadata) VALUES (?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET user_id = excluded.user_id, data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, value.UserID, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteAgentSessionInviteRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM agent_session_invites WHERE id = ?`, id)
	return err
}

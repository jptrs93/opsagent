package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// UserInviteRow is one invite with its token hash and the envelope of its
// last write.
type UserInviteRow struct {
	Invite apigen.UserInvite
	Meta   apigen.WriteMetadata
}

// UserRecoveryRow is one recovery with its token hash and the envelope of
// its last write.
type UserRecoveryRow struct {
	Recovery apigen.UserRecovery
	Meta     apigen.WriteMetadata
}

func scanUserInviteRow(row scanner) (UserInviteRow, error) {
	var r UserInviteRow
	var blob []byte
	if err := row.Scan(&blob, metadataInto(&r.Meta)); err != nil {
		return r, err
	}
	invite, err := apigen.DecodeUserInvite(blob)
	if err != nil {
		return r, fmt.Errorf("user invite: %w", err)
	}
	r.Invite = *invite
	return r, nil
}

func scanUserRecoveryRow(row scanner) (UserRecoveryRow, error) {
	var r UserRecoveryRow
	var blob []byte
	if err := row.Scan(&blob, metadataInto(&r.Meta)); err != nil {
		return r, err
	}
	recovery, err := apigen.DecodeUserRecovery(blob)
	if err != nil {
		return r, fmt.Errorf("user recovery: %w", err)
	}
	r.Recovery = *recovery
	return r, nil
}

// GetUserInvite returns the invite, or sql.ErrNoRows.
func (q *Queries) GetUserInvite(ctx context.Context, id uint64) (UserInviteRow, error) {
	return scanUserInviteRow(q.db.QueryRowContext(ctx, `SELECT data_blob, metadata FROM user_invites WHERE id = ?`, id))
}

func (q *Queries) ListUserInvites(ctx context.Context) ([]UserInviteRow, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT data_blob, metadata FROM user_invites ORDER BY id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []UserInviteRow
	for rows.Next() {
		r, err := scanUserInviteRow(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// GetUserRecovery returns the recovery, or sql.ErrNoRows.
func (q *Queries) GetUserRecovery(ctx context.Context, id uint64) (UserRecoveryRow, error) {
	return scanUserRecoveryRow(q.db.QueryRowContext(ctx, `SELECT data_blob, metadata FROM user_recoveries WHERE id = ?`, id))
}

func (q *Queries) listUserRecoveries(ctx context.Context, where string, args ...any) ([]UserRecoveryRow, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT data_blob, metadata FROM user_recoveries `+where+` ORDER BY id`, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []UserRecoveryRow
	for rows.Next() {
		r, err := scanUserRecoveryRow(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

func (q *Queries) ListUserRecoveries(ctx context.Context) ([]UserRecoveryRow, error) {
	return q.listUserRecoveries(ctx, ``)
}

func (q *Queries) ListUserRecoveriesOfUser(ctx context.Context, userID uint64) ([]UserRecoveryRow, error) {
	return q.listUserRecoveries(ctx, `WHERE user_id = ?`, userID)
}

func (q *Queries) reduceUserInvite(ctx context.Context, md *apigen.WriteMetadata, id uint64, invite *apigen.UserInvite) error {
	if invite == nil {
		return fmt.Errorf("payload has no invite")
	}
	if !invite.TokenHash.Present {
		return fmt.Errorf("payload has no token hash")
	}
	value := *invite
	value.ID = id
	return q.exec(ctx, `INSERT INTO user_invites (id, data_blob, metadata) VALUES (?, ?, ?)
ON CONFLICT (id) DO UPDATE SET data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteUserInviteRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM user_invites WHERE id = ?`, id)
	return err
}

func (q *Queries) reduceUserRecovery(ctx context.Context, md *apigen.WriteMetadata, id uint64, recovery *apigen.UserRecovery) error {
	if recovery == nil {
		return fmt.Errorf("payload has no recovery")
	}
	if !recovery.TokenHash.Present {
		return fmt.Errorf("payload has no token hash")
	}
	value := *recovery
	value.ID = id
	return q.exec(ctx, `INSERT INTO user_recoveries (id, user_id, data_blob, metadata) VALUES (?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET user_id = excluded.user_id, data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, value.UserID, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteUserRecoveryRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM user_recoveries WHERE id = ?`, id)
	return err
}

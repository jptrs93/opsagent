package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// NodeInviteRow is one node invite with its token hash and the envelope of
// its last write.
type NodeInviteRow struct {
	Invite apigen.NodeInvite
	Meta   apigen.WriteMetadata
}

func scanNodeInviteRow(row scanner) (NodeInviteRow, error) {
	var r NodeInviteRow
	var blob []byte
	if err := row.Scan(&blob, metadataInto(&r.Meta)); err != nil {
		return r, err
	}
	invite, err := apigen.DecodeNodeInvite(blob)
	if err != nil {
		return r, fmt.Errorf("node invite: %w", err)
	}
	r.Invite = *invite
	return r, nil
}

// GetNodeInvite returns the invite, or sql.ErrNoRows.
func (q *Queries) GetNodeInvite(ctx context.Context, id uint64) (NodeInviteRow, error) {
	return scanNodeInviteRow(q.db.QueryRowContext(ctx, `SELECT data_blob, metadata FROM node_invites WHERE id = ?`, id))
}

func (q *Queries) ListNodeInvites(ctx context.Context) ([]NodeInviteRow, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT data_blob, metadata FROM node_invites ORDER BY id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []NodeInviteRow
	for rows.Next() {
		r, err := scanNodeInviteRow(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

func (q *Queries) reduceNodeInvite(ctx context.Context, md *apigen.WriteMetadata, id uint64, invite *apigen.NodeInvite) error {
	if invite == nil {
		return fmt.Errorf("payload has no invite")
	}
	if !invite.TokenHash.Present {
		return fmt.Errorf("payload has no token hash")
	}
	value := *invite
	value.ID = id
	return q.exec(ctx, `INSERT INTO node_invites (id, data_blob, metadata) VALUES (?, ?, ?)
ON CONFLICT (id) DO UPDATE SET data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteNodeInviteRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM node_invites WHERE id = ?`, id)
	return err
}

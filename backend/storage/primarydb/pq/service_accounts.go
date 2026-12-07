package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const serviceAccountColumns = `id, data_blob, metadata`

func scanServiceAccount(row scanner) (*ServiceAccountEvent, error) {
	var e ServiceAccountEvent
	var blob []byte
	if err := row.Scan(&e.ServiceAccountID, &blob, metadataInto(&e.Meta)); err != nil {
		return nil, err
	}
	value, err := apigen.DecodeServiceAccount(blob)
	if err != nil {
		return nil, err
	}
	e.Value = *value
	e.Value.ID = e.ServiceAccountID
	return &e, nil
}

func (q *Queries) GetServiceAccount(ctx context.Context, id uint64) (*ServiceAccountEvent, error) {
	return scanServiceAccount(q.db.QueryRowContext(ctx, `SELECT `+serviceAccountColumns+` FROM service_accounts WHERE id = ?`, id))
}

func (q *Queries) ListServiceAccounts(ctx context.Context) ([]*ServiceAccountEvent, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+serviceAccountColumns+` FROM service_accounts ORDER BY id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*ServiceAccountEvent
	for rows.Next() {
		e, err := scanServiceAccount(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, e)
	}
	return out, rows.Err()
}

func (q *Queries) reduceServiceAccount(ctx context.Context, md *apigen.WriteMetadata, id uint64, a *apigen.ServiceAccount) error {
	if a == nil {
		return fmt.Errorf("payload has no service account")
	}
	value := *a
	value.ID = 0
	return q.exec(ctx, `INSERT INTO service_accounts (id, data_blob, metadata) VALUES (?, ?, ?)
ON CONFLICT (id) DO UPDATE SET data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteServiceAccountRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM service_accounts WHERE id = ?`, id)
	return err
}

func scanInstanceSession(row scanner) (*InstanceSessionEvent, error) {
	var e InstanceSessionEvent
	var blob []byte
	if err := row.Scan(&e.SessionID, &blob, metadataInto(&e.Meta)); err != nil {
		return nil, err
	}
	value, err := apigen.DecodeInstanceSession(blob)
	if err != nil {
		return nil, err
	}
	e.Value = *value
	e.Value.ID = e.SessionID
	return &e, nil
}

func (q *Queries) GetInstanceSession(ctx context.Context, id uint64) (*InstanceSessionEvent, error) {
	return scanInstanceSession(q.db.QueryRowContext(ctx, `SELECT id, data_blob, metadata FROM instance_sessions WHERE id = ?`, id))
}

func (q *Queries) ListInstanceSessions(ctx context.Context) ([]*InstanceSessionEvent, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT id, data_blob, metadata FROM instance_sessions ORDER BY id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*InstanceSessionEvent
	for rows.Next() {
		e, err := scanInstanceSession(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, e)
	}
	return out, rows.Err()
}

func (q *Queries) reduceInstanceSession(ctx context.Context, md *apigen.WriteMetadata, id uint64, s *apigen.InstanceSession) error {
	if s == nil {
		return fmt.Errorf("payload has no instance session")
	}
	value := *s
	value.ID = 0
	return q.exec(ctx, `INSERT INTO instance_sessions (id, data_blob, metadata) VALUES (?, ?, ?)`, id, notNullBlob(value.Encode()), metadataBlob(md))
}

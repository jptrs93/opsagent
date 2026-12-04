package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const spaceDomainPolicyColumns = `id, data_blob, metadata`

func scanSpaceDomainPolicy(row scanner) (*SpaceDomainPolicyEvent, error) {
	var e SpaceDomainPolicyEvent
	var blob []byte
	if err := row.Scan(&e.SpaceDomainPolicyID, &blob, metadataInto(&e.Meta)); err != nil {
		return nil, err
	}
	value, err := apigen.DecodeSpaceDomainPolicy(blob)
	if err != nil {
		return nil, err
	}
	e.Value = *value
	e.Value.ID = e.SpaceDomainPolicyID
	return &e, nil
}

// GetSpaceDomainPolicy returns the live policy, or sql.ErrNoRows.
func (q *Queries) GetSpaceDomainPolicy(ctx context.Context, id uint64) (*SpaceDomainPolicyEvent, error) {
	return scanSpaceDomainPolicy(q.db.QueryRowContext(ctx, `SELECT `+spaceDomainPolicyColumns+` FROM space_domain_policies WHERE id = ?`, id))
}

func (q *Queries) ListSpaceDomainPolicies(ctx context.Context) ([]*SpaceDomainPolicyEvent, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+spaceDomainPolicyColumns+` FROM space_domain_policies ORDER BY id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*SpaceDomainPolicyEvent
	for rows.Next() {
		e, err := scanSpaceDomainPolicy(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, e)
	}
	return out, rows.Err()
}

func (q *Queries) reduceSpaceDomainPolicy(ctx context.Context, md *apigen.WriteMetadata, id uint64, p *apigen.SpaceDomainPolicy) error {
	if p == nil {
		return fmt.Errorf("payload has no policy")
	}
	value := *p
	value.ID = 0
	return q.exec(ctx, `INSERT INTO space_domain_policies (id, data_blob, metadata) VALUES (?, ?, ?)
ON CONFLICT (id) DO UPDATE SET data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteSpaceDomainPolicyRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM space_domain_policies WHERE id = ?`, id)
	return err
}

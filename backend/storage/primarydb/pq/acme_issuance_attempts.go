package pq

import (
	"context"
	"database/sql"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const acmeIssuanceAttemptColumns = `id, data_blob, created_time, seq, event_time, author`

func scanAcmeIssuanceAttempt(row scanner) (*AcmeIssuanceAttemptEvent, error) {
	var e AcmeIssuanceAttemptEvent
	var blob []byte
	if err := row.Scan(&e.AttemptID, &blob, &e.CreatedTime, &e.Seq, &e.EventTime, &e.Author); err != nil {
		return nil, err
	}
	value, err := apigen.DecodeAcmeIssuanceAttempt(blob)
	if err != nil {
		return nil, err
	}
	e.Value = *value
	e.Value.ID = e.AttemptID
	return &e, nil
}

func (q *Queries) GetAcmeIssuanceAttempt(ctx context.Context, id uint64) (*AcmeIssuanceAttemptEvent, error) {
	return scanAcmeIssuanceAttempt(q.db.QueryRowContext(ctx, `SELECT `+acmeIssuanceAttemptColumns+` FROM acme_issuance_attempts WHERE id = ?`, id))
}

func (q *Queries) ListAcmeIssuanceAttempts(ctx context.Context) ([]*AcmeIssuanceAttemptEvent, error) {
	return q.queryAcmeIssuanceAttempts(ctx, `SELECT `+acmeIssuanceAttemptColumns+` FROM acme_issuance_attempts ORDER BY id`)
}

func (q *Queries) AcmeIssuanceAttemptsOfHostname(ctx context.Context, hostname string) ([]*AcmeIssuanceAttemptEvent, error) {
	return q.queryAcmeIssuanceAttempts(ctx, `SELECT `+acmeIssuanceAttemptColumns+` FROM acme_issuance_attempts WHERE hostname = ? ORDER BY id`, hostname)
}

func (q *Queries) OpenAcmeIssuanceAttempts(ctx context.Context) ([]*AcmeIssuanceAttemptEvent, error) {
	return q.queryAcmeIssuanceAttempts(ctx, `SELECT `+acmeIssuanceAttemptColumns+` FROM acme_issuance_attempts WHERE open = 1 ORDER BY id`)
}

func (q *Queries) OpenAcmeIssuanceAttemptOfHostname(ctx context.Context, hostname string) (*AcmeIssuanceAttemptEvent, bool, error) {
	e, err := scanAcmeIssuanceAttempt(q.db.QueryRowContext(ctx, `SELECT `+acmeIssuanceAttemptColumns+` FROM acme_issuance_attempts WHERE hostname = ? AND open = 1`, hostname))
	if err == sql.ErrNoRows {
		return nil, false, nil
	}
	if err != nil {
		return nil, false, err
	}
	return e, true, nil
}

func (q *Queries) queryAcmeIssuanceAttempts(ctx context.Context, query string, args ...any) ([]*AcmeIssuanceAttemptEvent, error) {
	rows, err := q.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*AcmeIssuanceAttemptEvent
	for rows.Next() {
		e, err := scanAcmeIssuanceAttempt(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, e)
	}
	return out, rows.Err()
}

func (q *Queries) reduceAcmeIssuanceAttempt(ctx context.Context, env rowEnvelope, meta *apigen.EntityMeta, id uint64, a *apigen.AcmeIssuanceAttempt) error {
	if a == nil {
		return fmt.Errorf("payload has no attempt")
	}
	value := *a
	value.ID = 0
	open := 0
	if a.State.Open() {
		open = 1
	}
	return q.upsert(ctx, meta, `INSERT INTO acme_issuance_attempts (id, hostname, open, data_blob, created_time, seq, event_time, author) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET hostname = excluded.hostname, open = excluded.open, data_blob = excluded.data_blob, seq = excluded.seq, event_time = excluded.event_time, author = excluded.author
RETURNING created_time`,
		id, a.Hostname, open, notNullBlob(value.Encode()), env.EventTime, env.Seq, env.EventTime, env.Author)
}

func (q *Queries) deleteAcmeIssuanceAttemptRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM acme_issuance_attempts WHERE id = ?`, id)
	return err
}

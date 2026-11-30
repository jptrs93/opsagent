package pq

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// SecretRow is a live secret identity: its placement, key, newest value
// version, and the envelope of its last write. DirectoryID 0 is the space
// root.
type SecretRow struct {
	ID           uint64
	SpaceID      uint64
	DirectoryID  uint64
	Key          string
	ValueVersion uint32
	Seq          int64
	EventTime    int64
	Author       int64
	CreatedTime  int64
}

// SecretVersionRow is one sealed value of a live secret with the envelope of
// the write that produced it.
type SecretVersionRow struct {
	SecretID     uint64
	ValueVersion uint32
	Seq          int64
	EventTime    int64
	Author       int64
	SmkVersion   uint32
	Ciphertext   []byte
	Nonce        []byte
}

type PlainValueRow struct {
	ID           uint64
	SpaceID      uint64
	DirectoryID  uint64
	Key          string
	ValueVersion uint32
	Seq          int64
	EventTime    int64
	Author       int64
	CreatedTime  int64
}

type PlainValueVersionRow struct {
	PlainValueID uint64
	ValueVersion uint32
	Seq          int64
	EventTime    int64
	Author       int64
	Value        string
}

// ValueKey is one entry of the values namespace: the path component of a
// directory, secret, or plain value under its parent.
type ValueKey struct {
	SpaceID  uint64
	ParentID uint64
	Key      string
	Kind     apigen.CoreEntityType
	ID       uint64
}

const secretColumns = `id, space_id, directory_id, key, value_version, seq, event_time, author, created_time`
const secretVersionColumns = `secret_id, value_version, seq, event_time, author, smk_version, ciphertext, nonce`
const plainValueColumns = `id, space_id, directory_id, key, value_version, seq, event_time, author, created_time`
const plainValueVersionColumns = `config_id, value_version, seq, event_time, author, value`

func scanSecretRow(row scanner) (SecretRow, error) {
	var r SecretRow
	err := row.Scan(&r.ID, &r.SpaceID, &r.DirectoryID, &r.Key, &r.ValueVersion, &r.Seq, &r.EventTime, &r.Author, &r.CreatedTime)
	return r, err
}

func scanSecretVersionRow(row scanner) (SecretVersionRow, error) {
	var r SecretVersionRow
	err := row.Scan(&r.SecretID, &r.ValueVersion, &r.Seq, &r.EventTime, &r.Author, &r.SmkVersion, &r.Ciphertext, &r.Nonce)
	return r, err
}

func scanPlainValueRow(row scanner) (PlainValueRow, error) {
	var r PlainValueRow
	err := row.Scan(&r.ID, &r.SpaceID, &r.DirectoryID, &r.Key, &r.ValueVersion, &r.Seq, &r.EventTime, &r.Author, &r.CreatedTime)
	return r, err
}

func scanPlainValueVersionRow(row scanner) (PlainValueVersionRow, error) {
	var r PlainValueVersionRow
	err := row.Scan(&r.PlainValueID, &r.ValueVersion, &r.Seq, &r.EventTime, &r.Author, &r.Value)
	return r, err
}

func listRows[T any](ctx context.Context, q *Queries, scan func(scanner) (T, error), query string, args ...any) ([]T, error) {
	rows, err := q.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []T{}
	for rows.Next() {
		r, err := scan(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

func (q *Queries) GetSecretRowByID(ctx context.Context, id uint64) (SecretRow, error) {
	return scanSecretRow(q.db.QueryRowContext(ctx, `SELECT `+secretColumns+` FROM secrets WHERE id = ?`, id))
}

func (q *Queries) ListSecretRows(ctx context.Context) ([]SecretRow, error) {
	return listRows(ctx, q, scanSecretRow, `SELECT `+secretColumns+` FROM secrets ORDER BY key, id`)
}

func (q *Queries) GetSecretVersion(ctx context.Context, ref apigen.ValueRef) (SecretVersionRow, error) {
	return scanSecretVersionRow(q.db.QueryRowContext(ctx, `SELECT `+secretVersionColumns+` FROM secret_versions WHERE secret_id = ? AND value_version = ?`, ref.ID, ref.Version))
}

func (q *Queries) ListSecretVersions(ctx context.Context) ([]SecretVersionRow, error) {
	return listRows(ctx, q, scanSecretVersionRow, `SELECT `+secretVersionColumns+` FROM secret_versions ORDER BY secret_id, value_version`)
}

// SecretVersionJoined is one sealed value with its owning identity.
type SecretVersionJoined struct {
	Secret  SecretRow
	Version SecretVersionRow
}

func (q *Queries) GetSecretVersionJoined(ctx context.Context, ref apigen.ValueRef) (SecretVersionJoined, error) {
	var j SecretVersionJoined
	var err error
	if j.Version, err = q.GetSecretVersion(ctx, ref); err != nil {
		return j, err
	}
	j.Secret, err = q.GetSecretRowByID(ctx, ref.ID)
	return j, err
}

// ListSecretVersionJoined returns every sealed value of every live secret
// with its identity, ordered by secret then version.
func (q *Queries) ListSecretVersionJoined(ctx context.Context) ([]SecretVersionJoined, error) {
	secrets, err := q.ListSecretRows(ctx)
	if err != nil {
		return nil, err
	}
	byID := make(map[uint64]SecretRow, len(secrets))
	for _, s := range secrets {
		byID[s.ID] = s
	}
	versions, err := q.ListSecretVersions(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]SecretVersionJoined, 0, len(versions))
	for _, v := range versions {
		out = append(out, SecretVersionJoined{Secret: byID[v.SecretID], Version: v})
	}
	return out, nil
}

func (q *Queries) GetPlainValueRowByID(ctx context.Context, id uint64) (PlainValueRow, error) {
	return scanPlainValueRow(q.db.QueryRowContext(ctx, `SELECT `+plainValueColumns+` FROM configs WHERE id = ?`, id))
}

func (q *Queries) ListPlainValueRows(ctx context.Context) ([]PlainValueRow, error) {
	return listRows(ctx, q, scanPlainValueRow, `SELECT `+plainValueColumns+` FROM configs ORDER BY key, id`)
}

func (q *Queries) GetPlainValueVersion(ctx context.Context, ref apigen.ValueRef) (PlainValueVersionRow, error) {
	return scanPlainValueVersionRow(q.db.QueryRowContext(ctx, `SELECT `+plainValueVersionColumns+` FROM config_versions WHERE config_id = ? AND value_version = ?`, ref.ID, ref.Version))
}

func (q *Queries) ListPlainValueVersions(ctx context.Context) ([]PlainValueVersionRow, error) {
	return listRows(ctx, q, scanPlainValueVersionRow, `SELECT `+plainValueVersionColumns+` FROM config_versions ORDER BY config_id, value_version`)
}

type PlainValueVersionJoined struct {
	PlainValue PlainValueRow
	Version    PlainValueVersionRow
}

func (q *Queries) GetPlainValueVersionJoined(ctx context.Context, ref apigen.ValueRef) (PlainValueVersionJoined, error) {
	var j PlainValueVersionJoined
	var err error
	if j.Version, err = q.GetPlainValueVersion(ctx, ref); err != nil {
		return j, err
	}
	j.PlainValue, err = q.GetPlainValueRowByID(ctx, ref.ID)
	return j, err
}

// LookupValueKey resolves one path component under a directory to the
// entity that holds it, or sql.ErrNoRows when the key is free. parentID 0 is
// the space root.
func (q *Queries) LookupValueKey(ctx context.Context, spaceID, parentID uint64, key string) (ValueKey, error) {
	k := ValueKey{SpaceID: spaceID, ParentID: parentID, Key: key}
	var kind int64
	err := q.db.QueryRowContext(ctx, `SELECT kind, id FROM value_keys WHERE space_id = ? AND parent_id = ? AND key = ?`, spaceID, parentID, key).Scan(&kind, &k.ID)
	k.Kind = apigen.CoreEntityType(kind)
	return k, err
}

// ValueKeyTaken reports whether a key under a directory belongs to an
// entity other than the one given.
func (q *Queries) ValueKeyTaken(ctx context.Context, spaceID, parentID uint64, key string, self apigen.CoreEntityType, selfID uint64) (bool, error) {
	k, err := q.LookupValueKey(ctx, spaceID, parentID, key)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return k.Kind != self || k.ID != selfID, nil
}

func (q *Queries) CountValueKeysUnder(ctx context.Context, directoryID uint64) (int64, error) {
	var n int64
	err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM value_keys WHERE parent_id = ?`, directoryID).Scan(&n)
	return n, err
}

// SecretEntity is the stream payload of one secret version under its
// current identity, sealed bytes included.
func SecretEntity(s SecretRow, v SecretVersionRow) apigen.Secret {
	return apigen.Secret{
		ID: s.ID, Fs: apigen.SecretFs{Key: s.Key, DirectoryID: directoryRef(s.DirectoryID)}, SpaceID: s.SpaceID,
		Sealed: apigen.Some(apigen.SealedSecret{SmkVersion: v.SmkVersion, Ciphertext: v.Ciphertext, Nonce: v.Nonce}),
	}
}

// SecretEventOf is the API view of a live secret: the identity's envelope and
// newest value version, never the sealed bytes.
func SecretEventOf(s SecretRow) *SecretEvent {
	return &SecretEvent{
		SecretID: s.ID, Seq: s.Seq, Author: s.Author, CreatedTime: s.CreatedTime, EventTime: s.EventTime, ValueVersion: s.ValueVersion,
		Value: apigen.Secret{ID: s.ID, Fs: apigen.SecretFs{Key: s.Key, DirectoryID: directoryRef(s.DirectoryID)}, SpaceID: s.SpaceID},
	}
}

// SecretVersionEventOf is the API view of one value version: the version's
// envelope under the identity's current key, directory, and space.
func SecretVersionEventOf(j SecretVersionJoined) *SecretEvent {
	e := SecretEventOf(j.Secret)
	e.Seq, e.Author, e.EventTime, e.ValueVersion = j.Version.Seq, j.Version.Author, j.Version.EventTime, j.Version.ValueVersion
	return e
}

func PlainValueEntity(c PlainValueRow, v PlainValueVersionRow) apigen.PlainValue {
	return apigen.PlainValue{
		ID: c.ID, Fs: apigen.PlainValueFs{Key: c.Key, DirectoryID: directoryRef(c.DirectoryID)}, SpaceID: c.SpaceID,
		Value: v.Value,
	}
}

func PlainValueEventOf(j PlainValueVersionJoined) *PlainValueEvent {
	c, v := j.PlainValue, j.Version
	seq, author, eventTime := c.Seq, c.Author, c.EventTime
	if v.ValueVersion != c.ValueVersion {
		seq, author, eventTime = v.Seq, v.Author, v.EventTime
	}
	return &PlainValueEvent{
		PlainValueID: c.ID, Seq: seq, Author: author, CreatedTime: c.CreatedTime, EventTime: eventTime, ValueVersion: v.ValueVersion,
		Value: PlainValueEntity(c, v),
	}
}

// GetPlainValueEvent is the API view of a live plain value at its newest version.
func (q *Queries) GetPlainValueEvent(ctx context.Context, id uint64) (*PlainValueEvent, error) {
	c, err := q.GetPlainValueRowByID(ctx, id)
	if err != nil {
		return nil, err
	}
	v, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: c.ID, Version: c.ValueVersion})
	if err != nil {
		return nil, err
	}
	return PlainValueEventOf(PlainValueVersionJoined{PlainValue: c, Version: v}), nil
}

func (q *Queries) ListPlainValueEvents(ctx context.Context) ([]*PlainValueEvent, error) {
	plainValues, err := q.ListPlainValueRows(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]*PlainValueEvent, 0, len(plainValues))
	for _, c := range plainValues {
		v, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: c.ID, Version: c.ValueVersion})
		if err != nil {
			return nil, err
		}
		out = append(out, PlainValueEventOf(PlainValueVersionJoined{PlainValue: c, Version: v}))
	}
	return out, nil
}

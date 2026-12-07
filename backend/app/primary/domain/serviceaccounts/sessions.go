// Package serviceaccounts reads the sessions the instances hold of the
// service accounts.
package serviceaccounts

import (
	"context"
	"crypto/subtle"
	"database/sql"
	"errors"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/instancesession"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// ErrInvalidSession is a token that is of no valid session.
var ErrInvalidSession = errors.New("the session of the instance is not valid")

// Session is the service account of the session with the id, and when the
// session ends, for a token with the secret. A session is valid for
// instancesession.Lifetime from its creation on the clock of the primary,
// and while the state holds what its create was taken for: the instance on
// the node of the session, not final, on a version of its deployment that
// names the account (state.InstanceAccount).
func Session(ctx context.Context, q *pq.Queries, id uint64, secret string, now time.Time) (*apigen.ServiceAccount, time.Time, error) {
	row, err := q.GetInstanceSession(ctx, id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, time.Time{}, ErrInvalidSession
	}
	if err != nil {
		return nil, time.Time{}, err
	}
	session := &row.Value
	expires := time.UnixMilli(row.Meta.CreatedTime).Add(instancesession.Lifetime)
	if !now.Before(expires) || subtle.ConstantTimeCompare(session.SecretHash, instancesession.SecretHash(secret)) != 1 {
		return nil, time.Time{}, ErrInvalidSession
	}
	account, ok, err := state.InstanceAccount(ctx, q, session.InstanceID, session.NodeID)
	if err != nil {
		return nil, time.Time{}, err
	}
	if !ok || account != session.ServiceAccountID {
		return nil, time.Time{}, ErrInvalidSession
	}
	held, err := q.GetServiceAccount(ctx, account)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, time.Time{}, ErrInvalidSession
	}
	if err != nil {
		return nil, time.Time{}, err
	}
	return &held.Value, expires, nil
}

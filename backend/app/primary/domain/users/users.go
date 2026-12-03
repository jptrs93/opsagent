package users

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var ErrNotFound = errors.New("not found")
var ErrNameTaken = errors.New("username already in use")

func userMutation(ctx context.Context, q *pq.Queries, user *apigen.User) (pq.Mutation, error) {
	kind := pq.Update
	_, err := q.GetUserRow(ctx, user.ID)
	switch {
	case errors.Is(err, sql.ErrNoRows):
		kind = pq.Create
	case err != nil:
		return pq.Mutation{}, err
	}
	return pq.UserMutation(kind, *user), nil
}

// Write stores the account, allocating its id when it has none, as a write
// of the primary. An account that states no status is active.
func Write(store *state.Engine, user *apigen.User) {
	ctx := context.Background()
	if user.Status == apigen.UserStatus_USER_STATUS_UNSPECIFIED {
		user.Status = apigen.UserStatus_USER_STATUS_ACTIVE
	}
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		if user.ID == 0 {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER)
			if err != nil {
				return err
			}
			user.ID = id
		}
		m, err := userMutation(ctx, q, user)
		if err != nil {
			return err
		}
		b.Apply(ctx, m)
		return nil
	}); err != nil {
		panic(err)
	}
}

// Create writes a new account and whatever extra mutations the caller
// builds for its id (its grants) in one write, as the given author. The
// name, when set, must be free. It returns the user mutation for the
// write receipt.
func Create(store *state.Engine, user *apigen.User, author apigen.Author, extra func(q *pq.Queries, userID uint64) ([]pq.Mutation, error)) (pq.Mutation, error) {
	ctx := context.Background()
	var userM pq.Mutation
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if user.Name.Present {
			taken, err := nameTaken(ctx, q, user.Name.Value, 0)
			if err != nil {
				return err
			}
			if taken {
				return ErrNameTaken
			}
		}
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER)
		if err != nil {
			return err
		}
		user.ID = id
		userM = pq.UserMutation(pq.Create, *user)
		ms := []pq.Mutation{userM}
		if extra != nil {
			more, err := extra(q, id)
			if err != nil {
				return err
			}
			ms = append(ms, more...)
		}
		b.Apply(ctx, ms...)
		return nil
	})
	return userM, err
}

// Update applies f to the live account and writes it as the given author.
// f returning an error abandons the write. It returns the mutation for the
// write receipt.
func Update(store *state.Engine, id uint64, author apigen.Author, f func(*apigen.User) error) (pq.Mutation, error) {
	ctx := context.Background()
	var m pq.Mutation
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		user, err := q.GetFullUser(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		if err != nil {
			return err
		}
		if err := f(user); err != nil {
			return err
		}
		m, err = userMutation(ctx, q, user)
		if err != nil {
			return err
		}
		b.Apply(ctx, m)
		return nil
	})
	return m, err
}

// Rename sets the account's name, refusing one another account holds.
func Rename(store *state.Engine, id uint64, author apigen.Author, name string) (pq.Mutation, error) {
	ctx := context.Background()
	var m pq.Mutation
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		taken, err := nameTaken(ctx, q, name, id)
		if err != nil {
			return err
		}
		if taken {
			return ErrNameTaken
		}
		user, err := q.GetFullUser(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		if err != nil {
			return err
		}
		user.Name = apigen.Some(name)
		m, err = userMutation(ctx, q, user)
		if err != nil {
			return err
		}
		b.Apply(ctx, m)
		return nil
	})
	return m, err
}

func nameTaken(ctx context.Context, q *pq.Queries, name string, exceptID uint64) (bool, error) {
	rows, err := q.ListUserRows(ctx)
	if err != nil {
		return false, err
	}
	want := strings.TrimSpace(name)
	for _, r := range rows {
		if r.ID != exceptID && strings.TrimSpace(r.Name) == want {
			return true, nil
		}
	}
	return false, nil
}

// NameTaken reports whether an account other than exceptID holds the name,
// compared trimmed on both sides.
func NameTaken(q *pq.Queries, name string, exceptID uint64) (bool, error) {
	return nameTaken(context.Background(), q, name, exceptID)
}

// ByName finds the account with this name, compared trimmed on both sides.
func ByName(q *pq.Queries, name string) (*apigen.User, error) {
	want := strings.TrimSpace(name)
	return Matching(q, func(u *apigen.User) bool {
		return u.Name.Present && strings.TrimSpace(u.Name.Value) == want
	})
}

// SetCredential stores a passkey by credential id. The library hands back the
// same credential after every login with a fresh sign counter and flags, so
// an existing entry is replaced in place and stamped as used; a new entry
// records when it was registered.
func SetCredential(u *apigen.User, id, data []byte, now time.Time) {
	creds := u.Authentication.Credentials
	for i := range creds {
		if bytes.Equal(creds[i].ID, id) {
			creds[i].Data = data
			creds[i].LastUsedAt = apigen.Some(now)
			return
		}
	}
	u.Authentication.Credentials = append(creds, apigen.WebAuthnCredential{ID: id, Data: data, CreatedAt: now, Label: defaultCredentialLabel(len(creds) + 1)})
}

func defaultCredentialLabel(n int) string {
	if n == 1 {
		return "Passkey"
	}
	return "Passkey " + itoa(n)
}

func itoa(n int) string {
	if n == 0 {
		return "0"
	}
	var b [20]byte
	i := len(b)
	for n > 0 {
		i--
		b[i] = byte('0' + n%10)
		n /= 10
	}
	return string(b[i:])
}

// RemoveCredential drops the passkey with this id; false when none matched.
func RemoveCredential(u *apigen.User, id []byte) bool {
	creds := u.Authentication.Credentials
	for i := range creds {
		if bytes.Equal(creds[i].ID, id) {
			u.Authentication.Credentials = append(creds[:i:i], creds[i+1:]...)
			return true
		}
	}
	return false
}

// HasWayIn reports whether the account would still be able to sign in: a
// password, or at least one passkey.
func HasWayIn(u *apigen.User) bool {
	return u.PasswordHash.Present || len(u.Authentication.Credentials) > 0
}

func ByID(q *pq.Queries, id uint64) (*apigen.User, error) {
	row, err := q.GetFullUser(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, ErrNotFound
	}
	if err != nil {
		return nil, err
	}
	return row, nil
}

func matching(ctx context.Context, q *pq.Queries, predicate func(*apigen.User) bool) (*apigen.User, error) {
	rows, err := q.ListFullUsers(ctx)
	if err != nil {
		return nil, err
	}
	for _, u := range rows {
		if predicate(u) {
			return u, nil
		}
	}
	return nil, ErrNotFound
}

func Matching(q *pq.Queries, predicate func(*apigen.User) bool) (*apigen.User, error) {
	return matching(context.Background(), q, predicate)
}

// UpdateMatching applies f to the first account the predicate picks and
// writes it as that user. Storage failure is a crash: the callers are the
// passkey library's persistence hooks, where there is no one to report to.
func UpdateMatching(store *state.Engine, predicate func(*apigen.User) bool, f func(*apigen.User)) {
	ctx := context.Background()
	picked, err := matching(ctx, store.Queries(), predicate)
	if err != nil {
		panic(err)
	}
	if err := state.Write(store, apigen.UserAuthor(picked.ID), func(q *pq.Queries, b *state.Block) error {
		user, err := matching(ctx, q, predicate)
		if err != nil {
			return err
		}
		f(user)
		m, err := userMutation(ctx, q, user)
		if err != nil {
			return err
		}
		b.Apply(ctx, m)
		return nil
	}); err != nil {
		panic(err)
	}
}

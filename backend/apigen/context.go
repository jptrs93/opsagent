package apigen

import (
	"context"
	"time"
)

type Context struct {
	Ctx   context.Context
	User  *User
	Token string
	// Delegated is set while a request is verified under an agent-session
	// token: the session acts with its owner's authority but is attributed
	// and authorised as a delegate.
	Delegated bool
	// SessionID and SessionExpiresAt describe the session row the bearer token
	// resolved to. Empty when the route needed no auth.
	SessionID        string
	SessionExpiresAt time.Time
	// SessionEntityID is the id of the session entity the token resolved to:
	// an agent session under Delegated, a user session otherwise.
	SessionEntityID uint64
}

// Locked reports whether the user of the request is locked: it reaches the
// routes of its own account and no other.
func (c Context) Locked() bool {
	return c.User != nil && c.User.Status != UserStatus_USER_STATUS_ACTIVE
}

// Author is who a write of this request is stated by: the user in the
// session of the token, and the root key for a request that carries no
// session, which is the only way a request with no user writes. The engine
// reads the permissions of a write from its author, so a delegated request
// always states an agent session.
func (c Context) Author() Author {
	if c.User == nil {
		return RootKeyAuthor()
	}
	author := UserAuthor(c.User.ID)
	switch {
	case c.Delegated:
		author = author.InAgentSession(c.SessionEntityID)
	case c.SessionEntityID != 0:
		author = author.InUserSession(c.SessionEntityID)
	}
	return author
}

func (c Context) Deadline() (deadline time.Time, ok bool) {
	if c.Ctx == nil {
		return
	}
	return c.Ctx.Deadline()
}

func (c Context) Done() <-chan struct{} {
	if c.Ctx == nil {
		return nil
	}
	return c.Ctx.Done()
}

func (c Context) Err() error {
	if c.Ctx == nil {
		return nil
	}
	return c.Ctx.Err()
}

func (c Context) Value(key any) any {
	if c.Ctx == nil {
		return nil
	}
	return c.Ctx.Value(key)
}

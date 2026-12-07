package apigen

import (
	"context"
	"time"
)

type Context struct {
	Ctx  context.Context
	User *User
	// Account is the service account of a request made in the session of
	// an instance. Such a request has no user.
	Account *ServiceAccount
	Token   string
	// Delegated is set while a request is verified under an agent-session
	// token: the session acts with its owner's authority but is attributed
	// and authorised as a delegate.
	Delegated bool
	// SessionID and SessionExpiresAt describe the session row the bearer token
	// resolved to. Empty when the route needed no auth.
	SessionID        string
	SessionExpiresAt time.Time
	// SessionEntityID is the id of the session entity the token resolved to:
	// an agent session under Delegated, the session of an instance for a
	// service account, a user session otherwise.
	SessionEntityID uint64
}

// Locked reports whether the user of the request is locked: it reaches the
// routes of its own account and no other.
func (c Context) Locked() bool {
	return c.User != nil && c.User.Status != UserStatus_USER_STATUS_ACTIVE
}

// PolicyLabel is the name a route policy uses for the session of the
// request: a route lists the labels it takes.
func (c Context) PolicyLabel() string {
	switch {
	case c.Account != nil:
		return "account"
	case c.Locked():
		return "locked"
	}
	return "full"
}

// Author is who a write of this request is stated by: the user or the
// service account in the session of the token, and the root key for a
// request that carries no session, which is the only way a request with no
// user and no service account writes. The engine reads the permissions of a
// write from its author, so a delegated request always states an agent
// session.
func (c Context) Author() Author {
	if c.Account != nil {
		return ServiceAccountAuthor(c.Account.ID).InInstanceSession(c.SessionEntityID)
	}
	if c.User == nil {
		return RootKeyAuthor(0)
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

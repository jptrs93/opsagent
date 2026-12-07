package webuihandler

import (
	"crypto/sha256"
	"strings"

	"github.com/jptrs93/goutil/authu"
	"github.com/jptrs93/opsagent/backend/lib/enrollment"
	"github.com/jptrs93/opsagent/backend/lib/instancesession"
)

// A bearer token is "<kind><session id>.<secret>": the kind picks the table,
// the id is the indexed lookup, and only sha256(token) is stored, so the row
// binds to exactly one token and a copy of the database holds no credential.
// The token of an invite or of a recovery has the same shape, with the id of
// its entity and the key its entity holds in the clear, and is never
// accepted as a bearer: its own endpoints take it.
const (
	userTokenKind  = "u_"
	agentTokenKind = "a_"
	// instanceTokenKind is the token of the session of an instance, which
	// its container makes: "s_<id of the session>.<secret>", with the
	// SHA-256 of the secret alone held by the session.
	instanceTokenKind = instancesession.TokenKind
	inviteTokenKind   = "i_"
	recoveryTokenKind = "r_"
	// nodeInviteTokenKind is the token of a node invite, which a machine
	// states with its request for enrolment.
	nodeInviteTokenKind = enrollment.InviteTokenKind
	// agentInviteTokenKind is the token of an agent session invite, which
	// an agent states with its request for a session.
	agentInviteTokenKind = "ai_"
)

// tokenDisplayPrefixLen is how much of a token is kept in the clear so an
// operator can tell two sessions apart in the list. Short enough to be useless
// on its own.
const tokenDisplayPrefixLen = 12

func mintToken(kind, sessionID string) (string, error) {
	secret, err := authu.GenerateRandomToken(32)
	if err != nil {
		return "", err
	}
	return kind + sessionID + "." + secret, nil
}

func splitToken(token string) (kind, sessionID string, ok bool) {
	for _, k := range []string{userTokenKind, agentTokenKind, instanceTokenKind, inviteTokenKind, recoveryTokenKind, nodeInviteTokenKind, agentInviteTokenKind} {
		rest, found := strings.CutPrefix(token, k)
		if !found {
			continue
		}
		id, secret, found := strings.Cut(rest, ".")
		if !found || id == "" || secret == "" {
			return "", "", false
		}
		return k, id, true
	}
	return "", "", false
}

func hashToken(token string) []byte {
	sum := sha256.Sum256([]byte(token))
	return sum[:]
}

func tokenDisplayPrefix(token string) string {
	if len(token) <= tokenDisplayPrefixLen {
		return token
	}
	return token[:tokenDisplayPrefixLen]
}

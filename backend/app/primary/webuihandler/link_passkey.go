package webuihandler

import (
	"encoding/json"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
)

// Registration for a link has no signed-in user. Hold only the ceremony
// until the link holder submits the credentials with the final request.
type linkPasskeys struct {
	verifier *webauthn.WebAuthn
	mu       sync.Mutex
	pending  map[string]linkRegistration
}

type linkRegistration struct {
	linkKind string
	linkID   uint64
	name     string
	session  *webauthn.SessionData
}

var invalidRegistration = apigen.NewApiErr("Passkey registration failed. Please try again.", "invalid_registration", http.StatusBadRequest)

// PasskeyAlgorithmErr refuses a passkey the next storage format cannot hold.
var PasskeyAlgorithmErr = apigen.NewApiErr("This passkey is not an ES256 key. Use an authenticator that makes one.", "passkey_algorithm", http.StatusBadRequest)
var registrationRequired = apigen.NewApiErr("Register a passkey to continue", "registration_required", http.StatusBadRequest)

func (h *Handler) PostV1AuthLinkPasskeyStart(ctx apigen.Context, req *apigen.LinkPasskeyStartRequest) (*apigen.WebAuthNOptionsResponse, error) {
	if h.PasskeyService == nil {
		return nil, PasskeysUnavailableErr
	}
	id, user, err := h.openLink(req.Token)
	if err != nil {
		return nil, err
	}
	reg := linkRegistration{linkID: id}
	if user == nil {
		user, err = newUser(req.Name)
		if err != nil {
			return nil, err
		}
		reg.linkKind, reg.name = inviteTokenKind, user.Name.Value
	} else {
		reg.linkKind = recoveryTokenKind
	}

	options, session, err := h.linkPasskeys.verifier.BeginRegistration(user,
		webauthn.WithResidentKeyRequirement(protocol.ResidentKeyRequirementRequired),
		webauthn.WithExtensions(map[string]any{"credProps": true}))
	if err != nil {
		return nil, err
	}
	payload, err := json.Marshal(options)
	if err != nil {
		return nil, err
	}
	reg.session = session
	p := &h.linkPasskeys
	p.mu.Lock()
	now := time.Now()
	for id, pending := range p.pending {
		if now.After(pending.session.Expires) {
			delete(p.pending, id)
		}
	}
	p.pending[session.Challenge] = reg
	p.mu.Unlock()
	return &apigen.WebAuthNOptionsResponse{SessionID: session.Challenge, OptionsJson: payload}, nil
}

// The writer rechecks the link key, expiry and remaining uses when storing
// these credentials. No separate registration write can outlive the link.
func (h *Handler) linkCredentials(kind string, id uint64, name string, password apigen.Maybe[string], passkey apigen.Maybe[apigen.WebAuthNFinishRequest]) (*apigen.User, error) {
	if !passkey.Present && h.requirePasskey() {
		return nil, registrationRequired
	}
	hash, err := h.newPasswordHash(password)
	if err != nil {
		return nil, err
	}
	if !passkey.Present {
		if kind == recoveryTokenKind {
			return &apigen.User{PasswordHash: hash}, nil
		}
		user, err := newUser(name)
		if err != nil {
			return nil, err
		}
		user.PasswordHash = hash
		return user, nil
	}

	p := &h.linkPasskeys
	finish := passkey.Value
	p.mu.Lock()
	reg, ok := p.pending[finish.SessionID]
	delete(p.pending, finish.SessionID)
	p.mu.Unlock()
	if !ok || reg.linkKind != kind || reg.linkID != id || reg.name != strings.TrimSpace(name) {
		return nil, invalidRegistration
	}
	user := &apigen.User{PasswordHash: hash, Authentication: apigen.UserAuthentication{WebAuthnID: reg.session.UserID}}
	if kind == inviteTokenKind {
		user.Name = apigen.Some(reg.name)
	}
	parsed, err := protocol.ParseCredentialCreationResponseBytes(finish.CredentialJson)
	if err != nil {
		return nil, invalidRegistration
	}
	credential, err := p.verifier.CreateCredential(user, *reg.session, parsed)
	if err != nil {
		return nil, invalidRegistration
	}
	if !migration.ES256(credential) {
		return nil, PasskeyAlgorithmErr
	}
	data, err := json.Marshal(credential)
	if err != nil {
		return nil, err
	}
	users.SetCredential(user, credential.ID, data, time.Now())
	return user, nil
}

package webuihandler

import (
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/jptrs93/goutil/authu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/grants"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

// Enrolment and recovery. An invite is a link that many may follow: each
// creates a user, locked until a cluster admin approves it. A recovery is a
// link for one user to set new credentials, locked again until approved. The
// root key creates or recovers a cluster admin with no approval, on requests
// that carry the key and no session. Only root requests open a session immediately.

const (
	defaultInviteDays = 7
	maxInviteDays     = 365
	recoveryTTL       = 7 * 24 * time.Hour
)

var (
	UserNameTakenErr     = apigen.NewApiErr("Username already in use", "user_name_taken", http.StatusConflict)
	UserNotFoundErr      = apigen.NewApiErr("User not found", "user_not_found", http.StatusNotFound)
	LinkInvalidErr       = apigen.NewApiErr("This link is not valid any more", "link_invalid", http.StatusUnauthorized)
	PasswordWeakErr      = apigen.NewApiErr("Password must be at least 8 characters", "password_too_short", http.StatusBadRequest)
	PasswordRequiredErr  = apigen.NewApiErr("Password is required", "password_required", http.StatusBadRequest)
	AdminOnlyErr         = apigen.NewApiErr("Only a cluster admin can do this", "admin_only", http.StatusForbidden)
	InviteExpiryErr      = apigen.NewApiErr("An invite lasts between 1 and 365 days", "invite_expiry_invalid", http.StatusBadRequest)
	InviteMaxUsesErr     = apigen.NewApiErr("An invite allows between 1 and 1000 users", "invite_max_uses_invalid", http.StatusBadRequest)
	UserUnapprovedErr    = apigen.NewApiErr("User was never approved, so it has nothing to recover", "user_unapproved", http.StatusConflict)
	UserNotInvitedErr    = apigen.NewApiErr("Only a user who followed an invite and was not approved can be rejected", "user_not_invited", http.StatusConflict)
	UserHoldsGrantsErr   = apigen.NewApiErr("A grant names this user; remove it from the grant first", "user_holds_grants", http.StatusConflict)
	RootKeyNotAdminErr   = apigen.NewApiErr("The root key recovers cluster admins only", "root_key_not_admin", http.StatusForbidden)
	InvalidRootKeyErr    = apigen.NewApiErr("Invalid root key", "invalid_root_key", http.StatusUnauthorized)
	NoRootKeyErr         = apigen.NewApiErr("The cluster has no root key", "no_root_key", http.StatusServiceUnavailable)
	minPasswordLength    = 8
	clusterAdminTemplate = apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: authz.ClusterAdminTemplateID}}}
)

func hashPassword(password string) (string, error) {
	if len(password) < minPasswordLength {
		return "", PasswordWeakErr
	}
	hash, err := authu.HashPassword(password)
	if err != nil {
		return "", fmt.Errorf("hashing password: %w", err)
	}
	return hash, nil
}

// newPasswordHash is the hash of the password a request sets. A request may
// leave the password out only when a passkey is required, where link enrolment
// registers one up front and root setup opens an active session.
func (h *Handler) newPasswordHash(password apigen.Maybe[string]) (apigen.Maybe[string], error) {
	if !password.Present {
		if h.requirePasskey() {
			return apigen.Maybe[string]{}, nil
		}
		return apigen.Maybe[string]{}, PasswordRequiredErr
	}
	hash, err := hashPassword(password.Value)
	if err != nil {
		return apigen.Maybe[string]{}, err
	}
	return apigen.Some(hash), nil
}

// requireAdmin admits a cluster admin signed in as itself.
func (h *Handler) requireAdmin(ctx apigen.Context) error {
	if err := requireHuman(ctx); err != nil {
		return err
	}
	if !h.Authz.IsAdmin(ctx.User.ID) {
		return AdminOnlyErr
	}
	return nil
}

func (h *Handler) requireRootKey(rootKey string) (apigen.Author, error) {
	id, err := h.Secrets.VerifyRootKey(rootKey)
	switch {
	case errors.Is(err, secrets.ErrNoRootKey):
		return apigen.Author{}, NoRootKeyErr
	case errors.Is(err, secrets.ErrInvalidRootKey):
		return apigen.Author{}, InvalidRootKeyErr
	case err != nil:
		return apigen.Author{}, err
	}
	return apigen.RootKeyAuthor(id), nil
}

func newUser(name string) (*apigen.User, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		return nil, UsernameRequiredErr
	}
	webAuthNID, err := authu.GenerateWebAuthnID(32)
	if err != nil {
		return nil, err
	}
	return &apigen.User{Name: apigen.Some(name), Authentication: apigen.UserAuthentication{WebAuthnID: webAuthNID}}, nil
}

// newLinkKey makes the key of an invite or a recovery, which its entity
// holds in the clear.
func newLinkKey() (string, error) {
	key, err := authu.GenerateRandomToken(32)
	if err != nil {
		return "", fmt.Errorf("generating link key: %w", err)
	}
	return key, nil
}

// linkToken is the token of a link: its kind, the id of its entity, a dot
// and its key.
func linkToken(kind string, id uint64, key string) string {
	return kind + strconv.FormatUint(id, 10) + "." + key
}

// splitLinkToken is the id and the key a token of the kind states. The key
// is never empty.
func splitLinkToken(token, kind string) (id uint64, key string, ok bool) {
	got, idText, ok := splitToken(token)
	if !ok || got != kind {
		return 0, "", false
	}
	id, err := strconv.ParseUint(idText, 10, 64)
	_, key, _ = strings.Cut(token, ".")
	return id, key, err == nil
}

// PostV1RootAdminsList is the cluster admins, for the holder of the root key
// to pick the one it recovers.
func (h *Handler) PostV1RootAdminsList(ctx apigen.Context, req *apigen.RootAdminListRequest) (*apigen.RootAdminList, error) {
	if _, err := h.requireRootKey(req.RootKey); err != nil {
		return nil, err
	}
	all, err := h.Store.Queries().ListUsers(ctx)
	if err != nil {
		return nil, err
	}
	out := &apigen.RootAdminList{}
	for _, u := range all {
		if h.Authz.IsAdmin(u.ID) {
			out.Items = append(out.Items, apigen.RootAdmin{UserID: u.ID, Name: u.DisplayName(), Status: u.Status})
		}
	}
	return out, nil
}

// PostV1RootAdminsCreate creates an active user with the cluster admin role
// in one write of the root key.
func (h *Handler) PostV1RootAdminsCreate(ctx apigen.Context, req *apigen.RootAdminCreateRequest) (*apigen.LoginResponse, error) {
	author, err := h.requireRootKey(req.RootKey)
	if err != nil {
		return nil, err
	}
	user, err := newUser(req.Name)
	if err != nil {
		return nil, err
	}
	if user.PasswordHash, err = h.newPasswordHash(req.Password); err != nil {
		return nil, err
	}
	user.Status = apigen.UserStatus_USER_STATUS_ACTIVE
	_, err = h.Authz.CreateGrantsWithin([]apigen.AuthzGrantSource{clusterAdminTemplate}, func(build grants.GrantMutations) error {
		_, err := users.Create(h.Store, user, author, build)
		return err
	})
	switch {
	case errors.Is(err, users.ErrNameTaken):
		return nil, UserNameTakenErr
	case err != nil:
		return nil, mapAuthzErr(err)
	}
	slog.InfoContext(ctx, "root key created a cluster admin", "user", user.ID)
	return h.startUserSession(ctx, user)
}

// PostV1RootAdminsRecover sets the new credentials of a cluster admin in one
// write of the root key.
func (h *Handler) PostV1RootAdminsRecover(ctx apigen.Context, req *apigen.RootAdminRecoverRequest) (*apigen.LoginResponse, error) {
	author, err := h.requireRootKey(req.RootKey)
	if err != nil {
		return nil, err
	}
	if !h.Authz.IsAdmin(req.UserID) {
		return nil, RootKeyNotAdminErr
	}
	hash, err := h.newPasswordHash(req.Password)
	if err != nil {
		return nil, err
	}
	user, err := users.RecoverWithRootKey(h.Store, req.UserID, hash, author)
	if errors.Is(err, users.ErrNotFound) {
		return nil, UserNotFoundErr
	}
	if err != nil {
		return nil, err
	}
	slog.InfoContext(ctx, "root key recovered a cluster admin", "user", user.ID)
	return h.startUserSession(ctx, user)
}

// openLink checks the link without consuming it. An invite has no user
// yet. A recovery identifies the user whose credentials will be replaced.
func (h *Handler) openLink(token string) (id uint64, recoveryUser *apigen.User, err error) {
	token = strings.TrimSpace(token)
	now := time.Now()
	if id, key, ok := splitLinkToken(token, inviteTokenKind); ok {
		open, err := users.InviteOpen(h.Store.Queries(), id, key, now)
		if err != nil {
			return 0, nil, err
		}
		if !open {
			return 0, nil, LinkInvalidErr
		}
		return id, nil, nil
	}
	if id, key, ok := splitLinkToken(token, recoveryTokenKind); ok {
		user, err := users.RecoveryUser(h.Store.Queries(), id, key, now)
		if errors.Is(err, users.ErrLinkInvalid) {
			return 0, nil, LinkInvalidErr
		}
		return id, user, err
	}
	return 0, nil, LinkInvalidErr
}

func (h *Handler) PostV1AuthLinkInfo(ctx apigen.Context, req *apigen.LinkInfoRequest) (*apigen.LinkInfo, error) {
	_, user, err := h.openLink(req.Token)
	if err != nil {
		return nil, err
	}
	info := &apigen.LinkInfo{}
	if user != nil {
		info.UserName = apigen.Some(user.DisplayName())
	}
	return info, nil
}

// PostV1AuthInviteAccept creates the user that follows an invite, locked until approval.
func (h *Handler) PostV1AuthInviteAccept(ctx apigen.Context, req *apigen.InviteAcceptRequest) (*apigen.PendingApproval, error) {
	token := strings.TrimSpace(req.Token)
	inviteID, key, ok := splitLinkToken(token, inviteTokenKind)
	if !ok {
		return nil, LinkInvalidErr
	}
	user, err := h.linkCredentials(inviteTokenKind, inviteID, req.Name, req.Password, req.Passkey)
	if err != nil {
		return nil, err
	}
	err = users.AcceptInvite(h.Store, inviteID, key, user)
	switch {
	case errors.Is(err, users.ErrLinkInvalid):
		slog.InfoContext(ctx, "invite refused", "invite", inviteID)
		return nil, LinkInvalidErr
	case errors.Is(err, users.ErrNameTaken):
		return nil, UserNameTakenErr
	case err != nil:
		return nil, fmt.Errorf("accepting invite: %w", err)
	}
	slog.InfoContext(ctx, "invite created a user", "invite", inviteID, "user", user.ID)
	return &apigen.PendingApproval{UserID: user.ID}, nil
}

// PostV1AuthRecoveryRedeem sets the new credentials of the user a recovery
// names and locks it until approval.
func (h *Handler) PostV1AuthRecoveryRedeem(ctx apigen.Context, req *apigen.RecoveryRedeemRequest) (*apigen.PendingApproval, error) {
	token := strings.TrimSpace(req.Token)
	recoveryID, key, ok := splitLinkToken(token, recoveryTokenKind)
	if !ok {
		return nil, LinkInvalidErr
	}
	credentials, err := h.linkCredentials(recoveryTokenKind, recoveryID, "", req.Password, req.Passkey)
	if err != nil {
		return nil, err
	}
	user, err := users.RedeemRecovery(h.Store, recoveryID, key, credentials.PasswordHash, credentials.Authentication.Credentials)
	if errors.Is(err, users.ErrLinkInvalid) {
		slog.InfoContext(ctx, "recovery refused", "recovery", recoveryID)
		return nil, LinkInvalidErr
	}
	if err != nil {
		return nil, fmt.Errorf("redeeming recovery: %w", err)
	}
	slog.InfoContext(ctx, "recovery set new credentials", "recovery", recoveryID, "user", user.ID)
	return &apigen.PendingApproval{UserID: user.ID}, nil
}

func (h *Handler) PostV1UserInvitesCreate(ctx apigen.Context, req *apigen.UserInviteCreateRequest) (*apigen.UserLinkCreated, error) {
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	days := uint32(defaultInviteDays)
	if req.ExpiresInDays.Present {
		days = req.ExpiresInDays.Value
	}
	if days < 1 || days > maxInviteDays {
		return nil, InviteExpiryErr
	}
	if req.MaxUses < 1 || req.MaxUses > laws.MaxLinkUses {
		return nil, InviteMaxUsesErr
	}
	if err := h.Authz.ValidateGrantSources(req.Grants); err != nil {
		return nil, mapAuthzErr(err)
	}
	key, err := newLinkKey()
	if err != nil {
		return nil, err
	}
	invite := apigen.UserInvite{Label: strings.TrimSpace(req.Label), MaxUses: apigen.Some(req.MaxUses), Grants: req.Grants,
		ExpiresAt: time.Now().Add(time.Duration(days) * 24 * time.Hour), LinkKey: key}
	id, err := users.CreateInvite(h.Store, ctx.Author(), invite)
	if err != nil {
		return nil, fmt.Errorf("storing invite: %w", err)
	}
	slog.InfoContext(ctx, "created user invite", "invite", id)
	return &apigen.UserLinkCreated{Token: linkToken(inviteTokenKind, id, key), ID: id, ExpiresAt: invite.ExpiresAt}, nil
}

func (h *Handler) PostV1UserRecoveriesCreate(ctx apigen.Context, req *apigen.UserRecoveryCreateRequest) (*apigen.UserLinkCreated, error) {
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	key, err := newLinkKey()
	if err != nil {
		return nil, err
	}
	recovery := apigen.UserRecovery{UserID: req.UserID, ExpiresAt: time.Now().Add(recoveryTTL), LinkKey: key}
	id, err := users.CreateRecovery(h.Store, ctx.Author(), recovery)
	switch {
	case errors.Is(err, users.ErrNotFound):
		return nil, UserNotFoundErr
	case errors.Is(err, users.ErrUnapproved):
		return nil, UserUnapprovedErr
	case err != nil:
		return nil, fmt.Errorf("storing recovery: %w", err)
	}
	slog.InfoContext(ctx, "created user recovery", "recovery", id, "target", req.UserID)
	return &apigen.UserLinkCreated{Token: linkToken(recoveryTokenKind, id, key), ID: id, ExpiresAt: recovery.ExpiresAt}, nil
}

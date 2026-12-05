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
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// Enrolment and recovery. An invite is a link that many may follow: each
// creates a user, locked until a cluster admin approves it. A recovery is a
// link for one user to set new credentials, locked again until approved. The
// root key creates or recovers a cluster admin with no approval, on requests
// that carry the key and no session. Every request that sets credentials
// answers with a session of the user, as a sign-in with them would.

const (
	defaultInviteDays = 7
	maxInviteDays     = 365
	recoveryTTL       = 7 * 24 * time.Hour
)

var (
	UserNameTakenErr     = apigen.NewApiErr("Username already in use", "user_name_taken", http.StatusConflict)
	UserNotFoundErr      = apigen.NewApiErr("User not found", "user_not_found", http.StatusNotFound)
	LinkInvalidErr       = apigen.NewApiErr("This link is not valid any more", "link_invalid", http.StatusUnauthorized)
	LinkNotFoundErr      = apigen.NewApiErr("Link not found", "link_not_found", http.StatusNotFound)
	PasswordWeakErr      = apigen.NewApiErr("Password must be at least 8 characters", "password_too_short", http.StatusBadRequest)
	PasswordRequiredErr  = apigen.NewApiErr("Password is required", "password_required", http.StatusBadRequest)
	AdminOnlyErr         = apigen.NewApiErr("Only a cluster admin can do this", "admin_only", http.StatusForbidden)
	InviteExpiryErr      = apigen.NewApiErr("An invite lasts between 1 and 365 days", "invite_expiry_invalid", http.StatusBadRequest)
	InviteMaxUsesErr     = apigen.NewApiErr("An invite that is limited allows at least one user", "invite_max_uses_invalid", http.StatusBadRequest)
	UserNotLockedErr     = apigen.NewApiErr("User is not awaiting approval", "user_not_locked", http.StatusConflict)
	UserUnapprovedErr    = apigen.NewApiErr("User was never approved, so it has nothing to recover", "user_unapproved", http.StatusConflict)
	UserNotInvitedErr    = apigen.NewApiErr("Only a user who followed an invite and was not approved can be rejected", "user_not_invited", http.StatusConflict)
	UserHoldsGrantsErr   = apigen.NewApiErr("A grant names this user; remove it from the grant first", "user_holds_grants", http.StatusConflict)
	RecoveryGrantsErr    = apigen.NewApiErr("A recovering user keeps its grants; approve it with none", "recovery_grants", http.StatusBadRequest)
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
// leave the password out only when a passkey is required, where the page
// registers one in the session the request answers with.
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

func (h *Handler) requireRootKey(rootKey string) error {
	switch err := h.Secrets.VerifyRootKey(rootKey); {
	case errors.Is(err, secrets.ErrNoRootKey):
		return NoRootKeyErr
	case errors.Is(err, secrets.ErrInvalidRootKey):
		return InvalidRootKeyErr
	default:
		return err
	}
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

// linkToken mints the token of an invite or a recovery once the write knows
// the id of its entity. token holds it after the write.
func linkToken(kind string, token *string) (func(id uint64) []byte, error) {
	secret, err := authu.GenerateRandomToken(32)
	if err != nil {
		return nil, fmt.Errorf("generating link token: %w", err)
	}
	return func(id uint64) []byte {
		*token = kind + strconv.FormatUint(id, 10) + "." + secret
		return hashToken(*token)
	}, nil
}

func splitLinkToken(token, kind string) (uint64, bool) {
	got, idText, ok := splitToken(token)
	if !ok || got != kind {
		return 0, false
	}
	id, err := strconv.ParseUint(idText, 10, 64)
	return id, err == nil
}

// PostV1RootAdminsList is the cluster admins, for the holder of the root key
// to pick the one it recovers.
func (h *Handler) PostV1RootAdminsList(ctx apigen.Context, req *apigen.RootAdminListRequest) (*apigen.RootAdminList, error) {
	if err := h.requireRootKey(req.RootKey); err != nil {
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
	if err := h.requireRootKey(req.RootKey); err != nil {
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
		_, err := users.Create(h.Store, user, apigen.RootKeyAuthor(), build)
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
	if err := h.requireRootKey(req.RootKey); err != nil {
		return nil, err
	}
	if !h.Authz.IsAdmin(req.UserID) {
		return nil, RootKeyNotAdminErr
	}
	hash, err := h.newPasswordHash(req.Password)
	if err != nil {
		return nil, err
	}
	user, err := users.RecoverWithRootKey(h.Store, req.UserID, hash)
	if errors.Is(err, users.ErrNotFound) {
		return nil, UserNotFoundErr
	}
	if err != nil {
		return nil, err
	}
	slog.InfoContext(ctx, "root key recovered a cluster admin", "user", user.ID)
	return h.startUserSession(ctx, user)
}

// PostV1AuthLinkInfo says whether a link can still be followed and, for a
// recovery, whose it is. Every failure is the same error.
func (h *Handler) PostV1AuthLinkInfo(ctx apigen.Context, req *apigen.LinkInfoRequest) (*apigen.LinkInfo, error) {
	token := strings.TrimSpace(req.Token)
	now := time.Now()
	if id, ok := splitLinkToken(token, inviteTokenKind); ok {
		open, err := users.InviteOpen(h.Store.Queries(), id, hashToken(token), now)
		if err != nil {
			return nil, err
		}
		if !open {
			return nil, LinkInvalidErr
		}
		return &apigen.LinkInfo{}, nil
	}
	if id, ok := splitLinkToken(token, recoveryTokenKind); ok {
		user, err := users.RecoveryUser(h.Store.Queries(), id, hashToken(token), now)
		if errors.Is(err, users.ErrLinkInvalid) {
			return nil, LinkInvalidErr
		}
		if err != nil {
			return nil, err
		}
		return &apigen.LinkInfo{UserName: apigen.Some(user.DisplayName())}, nil
	}
	return nil, LinkInvalidErr
}

// PostV1AuthInviteAccept creates the user that follows an invite, locked,
// and opens its session.
func (h *Handler) PostV1AuthInviteAccept(ctx apigen.Context, req *apigen.InviteAcceptRequest) (*apigen.LoginResponse, error) {
	token := strings.TrimSpace(req.Token)
	inviteID, ok := splitLinkToken(token, inviteTokenKind)
	if !ok {
		return nil, LinkInvalidErr
	}
	user, err := newUser(req.Name)
	if err != nil {
		return nil, err
	}
	if user.PasswordHash, err = h.newPasswordHash(req.Password); err != nil {
		return nil, err
	}
	err = users.AcceptInvite(h.Store, inviteID, hashToken(token), user)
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
	return h.startUserSession(ctx, user)
}

// PostV1AuthRecoveryRedeem sets the new credentials of the user a recovery
// names, locks it, and opens its session.
func (h *Handler) PostV1AuthRecoveryRedeem(ctx apigen.Context, req *apigen.RecoveryRedeemRequest) (*apigen.LoginResponse, error) {
	token := strings.TrimSpace(req.Token)
	recoveryID, ok := splitLinkToken(token, recoveryTokenKind)
	if !ok {
		return nil, LinkInvalidErr
	}
	hash, err := h.newPasswordHash(req.Password)
	if err != nil {
		return nil, err
	}
	user, err := users.RedeemRecovery(h.Store, recoveryID, hashToken(token), hash)
	if errors.Is(err, users.ErrLinkInvalid) {
		slog.InfoContext(ctx, "recovery refused", "recovery", recoveryID)
		return nil, LinkInvalidErr
	}
	if err != nil {
		return nil, fmt.Errorf("redeeming recovery: %w", err)
	}
	slog.InfoContext(ctx, "recovery set new credentials", "recovery", recoveryID, "user", user.ID)
	return h.startUserSession(ctx, user)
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
	if req.MaxUses.Present && req.MaxUses.Value == 0 {
		return nil, InviteMaxUsesErr
	}
	if err := h.Authz.ValidateGrantSources(req.Grants); err != nil {
		return nil, mapAuthzErr(err)
	}
	invite := apigen.UserInvite{Label: strings.TrimSpace(req.Label), MaxUses: req.MaxUses, Grants: req.Grants,
		ExpiresAt: time.Now().Add(time.Duration(days) * 24 * time.Hour)}
	var token string
	hashOf, err := linkToken(inviteTokenKind, &token)
	if err != nil {
		return nil, err
	}
	id, err := users.CreateInvite(h.Store, ctx.Author(), invite, hashOf)
	if err != nil {
		return nil, fmt.Errorf("storing invite: %w", err)
	}
	slog.InfoContext(ctx, "created user invite", "invite", id)
	return &apigen.UserLinkCreated{Token: token, ID: id, ExpiresAt: invite.ExpiresAt}, nil
}

func (h *Handler) PostV1UserInvitesRevoke(ctx apigen.Context, req *apigen.UserInviteRevokeRequest) (*apigen.BlockFrame, error) {
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	err := users.RevokeInvite(h.Store, ctx.Author(), req.InviteID)
	if errors.Is(err, users.ErrNotFound) {
		return nil, LinkNotFoundErr
	}
	if err != nil {
		return nil, err
	}
	slog.InfoContext(ctx, "revoked user invite", "invite", req.InviteID)
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_INVITE, req.InviteID), nil
}

func (h *Handler) PostV1UserRecoveriesCreate(ctx apigen.Context, req *apigen.UserRecoveryCreateRequest) (*apigen.UserLinkCreated, error) {
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	recovery := apigen.UserRecovery{UserID: req.UserID, ExpiresAt: time.Now().Add(recoveryTTL)}
	var token string
	hashOf, err := linkToken(recoveryTokenKind, &token)
	if err != nil {
		return nil, err
	}
	id, err := users.CreateRecovery(h.Store, ctx.Author(), recovery, hashOf)
	switch {
	case errors.Is(err, users.ErrNotFound):
		return nil, UserNotFoundErr
	case errors.Is(err, users.ErrUnapproved):
		return nil, UserUnapprovedErr
	case err != nil:
		return nil, fmt.Errorf("storing recovery: %w", err)
	}
	slog.InfoContext(ctx, "created user recovery", "recovery", id, "target", req.UserID)
	return &apigen.UserLinkCreated{Token: token, ID: id, ExpiresAt: recovery.ExpiresAt}, nil
}

func (h *Handler) PostV1UserRecoveriesRevoke(ctx apigen.Context, req *apigen.UserRecoveryRevokeRequest) (*apigen.BlockFrame, error) {
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	err := users.RevokeRecovery(h.Store, ctx.Author(), req.RecoveryID)
	if errors.Is(err, users.ErrNotFound) {
		return nil, LinkNotFoundErr
	}
	if err != nil {
		return nil, err
	}
	slog.InfoContext(ctx, "revoked user recovery", "recovery", req.RecoveryID)
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY, req.RecoveryID), nil
}

// PostV1UsersApprove makes a locked user active. A user who followed an
// invite gets its grants in the same write; a recovering user keeps the
// grants it has.
func (h *Handler) PostV1UsersApprove(ctx apigen.Context, req *apigen.UserApproveRequest) (*apigen.BlockFrame, error) {
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	target, err := users.ByID(h.Store.Queries(), req.UserID)
	if errors.Is(err, users.ErrNotFound) {
		return nil, UserNotFoundErr
	}
	if err != nil {
		return nil, err
	}
	if target.Status == apigen.UserStatus_USER_STATUS_RECOVERING_LOCKED && len(req.Grants) != 0 {
		return nil, RecoveryGrantsErr
	}
	var userM pq.Mutation
	_, err = h.Authz.CreateGrantsWithin(req.Grants, func(build grants.GrantMutations) error {
		var err error
		userM, err = users.Approve(h.Store, ctx.Author(), req.UserID, build)
		return err
	})
	switch {
	case errors.Is(err, users.ErrNotFound):
		return nil, UserNotFoundErr
	case errors.Is(err, users.ErrNotLocked):
		return nil, UserNotLockedErr
	case err != nil:
		return nil, mapAuthzErr(err)
	}
	slog.InfoContext(ctx, "approved user", "target", req.UserID, "grants", len(req.Grants))
	return h.written(ctx, userM.Type, userM.ID), nil
}

// PostV1UsersReject deletes a user who followed an invite and was not
// approved.
func (h *Handler) PostV1UsersReject(ctx apigen.Context, req *apigen.UserRejectRequest) error {
	if err := h.requireAdmin(ctx); err != nil {
		return err
	}
	err := users.Reject(h.Store, ctx.Author(), req.UserID)
	switch {
	case errors.Is(err, users.ErrNotFound):
		return UserNotFoundErr
	case errors.Is(err, users.ErrNotInvited):
		return UserNotInvitedErr
	case errors.Is(err, users.ErrHoldsGrants):
		return UserHoldsGrantsErr
	case err != nil:
		return err
	}
	slog.InfoContext(ctx, "rejected user", "target", req.UserID)
	return nil
}

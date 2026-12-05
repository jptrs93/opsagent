package webuihandler

import (
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
)

var SecretNameRequiredErr = apigen.NewApiErr("Secret name is required", "secret_name_required", http.StatusBadRequest)
var SecretIDRequiredErr = apigen.NewApiErr("Secret id is required", "secret_id_required", http.StatusBadRequest)
var SecretNameInvalidErr = apigen.NewApiErr("Secret name is not a valid file name", "secret_name_invalid", http.StatusBadRequest)
var SecretsLockedErr = apigen.NewApiErr("Secrets store is locked; unlock with the root key", "secrets_locked", http.StatusServiceUnavailable)
var SecretNotFoundErr = apigen.NewApiErr("Secret not found", "secret_not_found", http.StatusNotFound)
var SecretReservedNameErr = apigen.NewApiErr("Secret name is reserved for OpenDeploy internal use", "secret_reserved_name", http.StatusBadRequest)
var SecretAlreadyExistsErr = apigen.NewApiErr("Secret name already exists", "secret_name_exists", http.StatusBadRequest)
var SecretGeneratorRequiredErr = apigen.NewApiErr("A generator specification is required", "secret_generator_required", http.StatusBadRequest)

// Rejected rather than clamped: a caller cannot read a generated value back, so
// silently widening a length it asked for would go unnoticed.
var SecretPasswordLengthErr = apigen.NewApiErr(
	fmt.Sprintf("Password length must be between %d and %d", secrets.MinPasswordLength, secrets.MaxPasswordLength),
	"secret_password_length", http.StatusBadRequest)

func mapSecretErr(err error) error {
	switch {
	case errors.Is(err, secrets.ErrLocked):
		return SecretsLockedErr
	case errors.Is(err, laws.ErrSecretReservedName):
		return SecretReservedNameErr
	case errors.Is(err, laws.ErrSecretNotFound), errors.Is(err, laws.ErrValueNotFound):
		return SecretNotFoundErr
	case errors.Is(err, laws.ErrValueAlreadyExists):
		return SecretAlreadyExistsErr
	case errors.Is(err, laws.ErrValueNameInvalid):
		return SecretNameInvalidErr
	case errors.Is(err, laws.ErrVaultDirectoryNotFound):
		return VaultDirectoryNotFoundErr
	case errors.Is(err, laws.ErrValueSpaceMoveUnsupported):
		return ValueSpaceMoveUnsupportedErr
	}
	return err
}

func (h *Handler) secretsStatus() apigen.SecretsStatusResponse {
	if h.Secrets == nil {
		return apigen.SecretsStatusResponse{}
	}
	unlocked, rootKeyConfigured := h.Secrets.Status()
	return apigen.SecretsStatusResponse{
		Unlocked:           unlocked,
		RootKeyConfigured:  rootKeyConfigured,
		RootKeyRotationDue: h.Secrets.RootKeyRotationDue(),
	}
}

func (h *Handler) PostV1SecretsCreate(ctx apigen.Context, req *apigen.SecretCreateRequest) (*apigen.BlockFrame, error) {
	if strings.TrimSpace(req.Key) == "" {
		return nil, SecretNameRequiredErr
	}
	space := secretCreateSpace(req.SpaceID, req.SystemSpace)
	if err := h.requireAccess(ctx, vCreate, eSecret, space, 0); err != nil {
		return nil, err
	}
	// A caller supplying the value knows it, so this path also demands reveal;
	// create alone only covers Generate, where the value never leaves the server.
	if err := h.requireAccess(ctx, vReveal, eSecret, space, 0); err != nil {
		return nil, err
	}
	meta, err := h.createSecret(ctx, req.Key, req.Value, space, values.DirectoryID(req.VaultDirectoryID))
	if err != nil {
		return nil, mapSecretErr(err)
	}

	proto, ok := secrets.GetVersion(h.Store.Queries(), meta.Ref())
	if !ok {
		return nil, SecretNotFoundErr
	}
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET, proto.SecretID), nil
}

func (h *Handler) PostV1SecretsSet(ctx apigen.Context, req *apigen.SecretSetRequest) (*apigen.BlockFrame, error) {
	if req.SecretID == 0 {
		return nil, SecretIDRequiredErr
	}
	if _, err := h.userSecret(ctx, vUpdate, req.SecretID); err != nil {
		return nil, err
	}
	expected, err := requestedDeploymentVersions(req.UpdateReferencingDeployments, req.ReferencingDeployments)
	if err != nil {
		return nil, err
	}
	meta, err := h.Secrets.SetWithDeploymentUpdates(
		req.SecretID,
		req.Value,
		ctx.Author(),
		req.UpdateReferencingDeployments,
		expected,
		nil,
	)
	if err != nil {
		mapped := mapSecretErr(err)
		if mapped != err {
			return nil, mapped
		}
		return nil, versionedValueSetError(err)
	}
	proto, ok := secrets.GetVersion(h.Store.Queries(), meta.Ref())
	if !ok {
		return nil, SecretNotFoundErr
	}
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET, proto.SecretID), nil
}

// PostV1SecretsGenerate creates a secret the caller never sees: the value is
// produced inside this process, sealed, and only its metadata is returned. It
// is what makes secret:create a safe verb to delegate — an agent holding it can
// mint a credential and reference it from deployment env without ever being
// able to read one back.
func (h *Handler) PostV1SecretsGenerate(ctx apigen.Context, req *apigen.SecretGenerateRequest) (*apigen.BlockFrame, error) {
	name := strings.TrimSpace(req.Key)
	if name == "" {
		return nil, SecretNameRequiredErr
	}
	space := secretCreateSpace(req.SpaceID, req.SystemSpace)
	if err := h.requireAccess(ctx, vCreate, eSecret, space, 0); err != nil {
		return nil, err
	}
	// Create-only. Set appends an immutable version rather than replacing one,
	// so without this a caller could bury an operator's credential under a
	// value that neither of them can read back. Rotation stays a browser action.
	// The storage create enforces the namespace law; this early check just maps
	// the common case to a clearer error before generating a value.
	if _, exists := secrets.IDByNameInSpace(h.Store.Queries(), space, name); exists {
		return nil, SecretAlreadyExistsErr
	}
	value, err := generateSecretValue(req)
	if err != nil {
		return nil, err
	}
	defer secrets.Zero(value)

	meta, err := h.createSecret(ctx, name, value, space, values.DirectoryID(req.VaultDirectoryID))
	if err != nil {
		return nil, mapSecretErr(err)
	}

	proto, ok := secrets.GetVersion(h.Store.Queries(), meta.Ref())
	if !ok {
		return nil, SecretNotFoundErr
	}
	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET, proto.SecretID), nil
}

// generateSecretValue dispatches on which specification the request carries.
// Exactly one may be set; further generators become further cases here, which
// is why the specification is a nested message rather than fields hung off the
// request itself.
func generateSecretValue(req *apigen.SecretGenerateRequest) ([]byte, error) {
	switch {
	case req.Spec.Password != nil:
		value, err := secrets.GeneratePassword(int(req.Spec.Password.Length), req.Spec.Password.IncludeSymbols)
		if err != nil {
			if errors.Is(err, secrets.ErrPasswordLength) {
				return nil, SecretPasswordLengthErr
			}
			return nil, err
		}
		return value, nil
	default:
		return nil, SecretGeneratorRequiredErr
	}
}

func (h *Handler) PostV1SecretsRename(ctx apigen.Context, req *apigen.SecretRenameRequest) (*apigen.BlockFrame, error) {
	if req.SecretID == 0 {
		return nil, SecretIDRequiredErr
	}
	if strings.TrimSpace(req.NewKey) == "" {
		return nil, SecretNameRequiredErr
	}
	if _, err := h.userSecret(ctx, vUpdate, req.SecretID); err != nil {
		return nil, err
	}
	if err := h.Secrets.Rename(req.SecretID, req.NewKey, ctx.Author()); err != nil {
		return nil, mapSecretErr(err)
	}
	proto, ok := secrets.Get(h.Store.Queries(), req.SecretID)
	if !ok {
		return nil, SecretNotFoundErr
	}

	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET, proto.SecretID), nil
}

// PostV1SecretsMove relocates a secret within its space's folder tree. When
// space_id names another space it moves the secret there as a clone under a
// new id, sealed again, with every pin rewritten and the old secret deleted.
// A secret of space 0 stays in space 0, and an internal one is not moved at
// all.
func (h *Handler) PostV1SecretsMove(ctx apigen.Context, req *apigen.SecretMoveRequest) (*apigen.BlockFrame, error) {
	if req.SecretID == 0 {
		return nil, SecretIDRequiredErr
	}
	sec, ok := secrets.Get(h.Store.Queries(), req.SecretID)
	if !ok || !h.canAccess(ctx, vView, eSecret, sec.SpaceID(), sec.SecretID) {
		return nil, SecretNotFoundErr
	}
	if dest := nodes.NormalizedUserSpaceID(req.SpaceID.Value); req.SpaceID.Present && dest != sec.SpaceID() {
		return h.moveSecret(ctx, req.SecretID, dest, values.DirectoryID(req.VaultDirectoryID), req.ReferencingDeployments)
	}
	if _, err := h.userSecret(ctx, vUpdate, req.SecretID); err != nil {
		return nil, err
	}
	if err := secrets.MoveDirectory(h.Store, ctx.Author(), req.SecretID, values.DirectoryID(req.VaultDirectoryID)); err != nil {
		return nil, mapSecretErr(err)
	}
	proto, ok := secrets.Get(h.Store.Queries(), req.SecretID)
	if !ok {
		return nil, SecretNotFoundErr
	}

	return h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET, proto.SecretID), nil
}

func (h *Handler) PostV1SecretsReveal(ctx apigen.Context, req *apigen.SecretRevealRequest) (*apigen.SecretRevealResponse, error) {
	if req.SecretID == 0 || req.Version == 0 {
		return nil, SecretIDRequiredErr
	}
	if _, err := h.userSecret(ctx, vReveal, req.SecretID); err != nil {
		return nil, err
	}
	value, err := h.Secrets.RevealByRef(apigen.ValueRef{ID: req.SecretID, Version: req.Version})
	if err != nil {
		return nil, mapSecretErr(err)
	}
	return &apigen.SecretRevealResponse{Value: value}, nil
}

const secretEntity = apigen.CoreEntityType_CORE_ENTITY_SECRET

// userSecret reads a secret for a user's request and is the one check of the
// user path. The grants decide the verb in the secret's space, where space 0
// is the cluster level. An internal secret may be listed and nothing else.
func (h *Handler) userSecret(ctx apigen.Context, verb apigen.AuthzVerb, secretID uint64) (*pq.SecretEvent, error) {
	sec, ok := secrets.Get(h.Store.Queries(), secretID)
	if !ok {
		return nil, SecretNotFoundErr
	}
	if err := h.requireEntityAccess(ctx, verb, eSecret, sec.SpaceID(), sec.SecretID, SecretNotFoundErr); err != nil {
		return nil, err
	}
	if verb != vView && laws.SecretIsInternal(sec.SpaceID(), sec.Value.Fs.Key) {
		return nil, SecretReservedNameErr
	}
	return sec, nil
}

func secretCreateSpace(spaceID uint64, systemSpace bool) uint64 {
	if systemSpace {
		return internaldeploy.SpaceID
	}
	return valueSpace(spaceID)
}

func (h *Handler) createSecret(ctx apigen.Context, name string, value []byte, space, directoryID uint64) (secrets.Meta, error) {
	if space == internaldeploy.SpaceID {
		return h.Secrets.CreateInSystemSpace(name, value, ctx.Author())
	}
	return h.Secrets.Create(name, value, ctx.Author(), space, directoryID)
}

// PostV1RootKeyRotate replaces the root key and answers with the new one,
// once. The key and the unlock act on the whole cluster, so they are
// cluster-level operations and not any one secret's.
func (h *Handler) PostV1RootKeyRotate(ctx apigen.Context) (*apigen.RootKeyResponse, error) {
	if err := requireHuman(ctx); err != nil {
		return nil, err
	}
	if err := h.requireAccess(ctx, vUpdate, eCluster, 0, 0); err != nil {
		return nil, err
	}
	rootKey, err := h.Secrets.RotateRootKey(ctx.Author())
	if err != nil {
		return nil, mapSecretErr(err)
	}
	status := h.secretsStatus()
	h.secretsUpdates.Notify(status)
	slog.InfoContext(ctx, "rotated the root key")
	return &apigen.RootKeyResponse{RootKey: rootKey}, nil
}

func (h *Handler) PostV1SecretsUnlock(ctx apigen.Context, req *apigen.SecretUnlockRequest) (*apigen.SecretsStatusResponse, error) {
	if err := h.requireAccess(ctx, vUpdate, eCluster, 0, 0); err != nil {
		return nil, err
	}
	if err := h.Secrets.Unlock(req.RootKey, ctx.Author()); err != nil {
		switch {
		case errors.Is(err, secrets.ErrNoRootKey):
			return nil, NoRootKeyErr
		case errors.Is(err, secrets.ErrInvalidRootKey):
			return nil, InvalidRootKeyErr
		default:
			return nil, err
		}
	}
	status := h.secretsStatus()
	h.secretsUpdates.Notify(status)
	return &status, nil
}

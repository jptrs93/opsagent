package webuihandler

import (
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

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
	case errors.Is(err, secrets.ErrLocked), errors.Is(err, state.ErrSecretsLocked):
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

// PostV1SecretsCheckCertificate reads a version of a secret as the
// certificate of a hostname. The caller holds reveal on the secret, since
// the answer tells what the value holds.
func (h *Handler) PostV1SecretsCheckCertificate(ctx apigen.Context, req *apigen.SecretCertificateCheckRequest) (*apigen.SecretCertificateCheck, error) {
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
	result, notAfter := deployrules.CheckCertificate(value, req.Hostname, time.Now())
	out := &apigen.SecretCertificateCheck{Result: result}
	if !notAfter.IsZero() {
		out.NotAfter = apigen.Some(notAfter)
	}
	return out, nil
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
		return laws.SystemSpaceID
	}
	return valueSpace(spaceID)
}

func (h *Handler) createSecret(ctx apigen.Context, name string, value []byte, space, directoryID uint64) (secrets.Meta, error) {
	if space == laws.SystemSpaceID {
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

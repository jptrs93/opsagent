package webuihandler

import (
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"strconv"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

var (
	AssetKeyInvalidErr     = apigen.NewApiErr("Asset key must be a valid file name", "asset_key_invalid", http.StatusBadRequest)
	AssetNotFoundErr       = apigen.NewApiErr("Asset not found", "asset_not_found", http.StatusNotFound)
	AssetAlreadyExistsErr  = apigen.NewApiErr("Asset key already exists", "asset_key_exists", http.StatusBadRequest)
	AssetContentMissingErr = apigen.NewApiErr("The content of the asset's current version is not in the store", "asset_content_missing", http.StatusConflict)
)

func mapAssetStoreErr(err error) error {
	if errors.Is(err, secrets.ErrLocked) {
		return SecretsLockedErr
	}
	if errors.Is(err, assets.ErrLargeAssetS3Config) {
		return apigen.NewApiErr(err.Error(), "large_asset_s3_config_required", http.StatusBadRequest)
	}
	if errors.Is(err, assets.ErrContentTooLarge) {
		return apigen.NewApiErr(err.Error(), "asset_content_too_large", http.StatusRequestEntityTooLarge)
	}
	if errors.Is(err, laws.ErrAssetNotFound) {
		return AssetNotFoundErr
	}
	if errors.Is(err, laws.ErrAssetAlreadyExists) {
		return AssetAlreadyExistsErr
	}
	if errors.Is(err, laws.ErrAssetContentMissing) {
		return AssetContentMissingErr
	}
	if errors.Is(err, laws.ErrAssetKeyInvalid) {
		return AssetKeyInvalidErr
	}
	if errors.Is(err, laws.ErrAssetDirectoryNotFound) {
		return AssetDirectoryNotFoundErr
	}
	if errors.Is(err, laws.ErrAssetSpaceMoveUnsupported) {
		return AssetSpaceMoveUnsupportedErr
	}
	return err
}

func (h *Handler) requireAssetAccess(ctx apigen.Context, verb apigen.AuthzVerb, assetID uint64) error {
	asset, ok := assets.GetAsset(h.Store.Queries(), assetID)
	if !ok {
		return AssetNotFoundErr
	}
	return h.requireEntityAccess(ctx, verb, eAsset, asset.SpaceID(), asset.AssetID, AssetNotFoundErr)
}

// GetV1AssetsContent streams the raw bytes of one content version
// (?asset_id=N&version=V). Metadata travels on the asset shapes; this route is
// the only way content leaves the server on the web API.
func (h *Handler) GetV1AssetsContent(ctx apigen.Context, request *http.Request, writer http.ResponseWriter) error {
	assetID, err := strconv.ParseUint(strings.TrimSpace(request.URL.Query().Get("asset_id")), 10, 64)
	if err != nil || assetID == 0 {
		return apigen.NewApiErr("Asset id is required", "asset_id_required", http.StatusBadRequest)
	}
	version, err := strconv.ParseUint(strings.TrimSpace(request.URL.Query().Get("version")), 10, 32)
	if err != nil || version == 0 {
		return apigen.NewApiErr("Asset version is required", "asset_version_required", http.StatusBadRequest)
	}
	ref := apigen.ValueRef{ID: assetID, Version: uint32(version)}
	if _, ok := assets.GetAssetValueJoined(h.Store.Queries(), ref); !ok {
		return AssetNotFoundErr
	}
	if err := h.requireAssetAccess(ctx, vView, ref.ID); err != nil {
		return err
	}
	sizeBytes, body, err := h.Assets.OpenAsset(ctx, ref)
	if err != nil {
		return mapAssetStoreErr(err)
	}
	defer body.Close()
	writer.Header().Set("Content-Type", "application/octet-stream")
	writer.Header().Set("Content-Length", strconv.FormatInt(sizeBytes, 10))
	if _, err := io.Copy(writer, body); err != nil {
		slog.ErrorContext(ctx, fmt.Sprintf("stream asset %d version %d failed", ref.ID, ref.Version), "err", err)
	}
	return nil
}

// PostV1AssetsContent stores the body of the request in the content store
// and answers with the key that names it, its hash and its size. It writes
// no asset. A write of an asset names the content after, and the key is
// what lets the write name it: the store gives a key to a caller who sent
// the bytes, and an asset shows its key to those who may read its content.
// The body needs no declared length.
func (h *Handler) PostV1AssetsContent(ctx apigen.Context, request *http.Request, writer http.ResponseWriter) error {
	if !h.canWriteAssetSomewhere(ctx) {
		return AccessDeniedErr
	}
	content, err := h.Assets.Upload(ctx, request.Body)
	if err != nil {
		return mapAssetStoreErr(err)
	}
	apigen.Respond(ctx, request, writer, &apigen.StoredAssetContent{
		StorageKey: content.StorageKey, Sha256: content.Sha256, SizeBytes: uint64(content.SizeBytes),
	}, nil)
	return nil
}

// canWriteAssetSomewhere says whether the caller may create or update an
// asset of some space, which is what an upload of content is for.
func (h *Handler) canWriteAssetSomewhere(ctx apigen.Context) bool {
	if h.Authz == nil {
		return true
	}
	for _, space := range nodes.ListSpaces(h.Store.Queries()) {
		if space == nil {
			continue
		}
		if h.canAccess(ctx, vCreate, eAsset, space.ID, 0) || h.canAccess(ctx, vUpdate, eAsset, space.ID, 0) {
			return true
		}
	}
	return false
}

const assetEntity = apigen.CoreEntityType_CORE_ENTITY_ASSET

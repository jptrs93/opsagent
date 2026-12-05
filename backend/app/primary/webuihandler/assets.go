package webuihandler

import (
	"errors"
	"fmt"
	"io"
	"log/slog"
	"math"
	"net/http"
	"strconv"
	"strings"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

var (
	AssetIDRequiredErr     = apigen.NewApiErr("Asset id is required", "asset_id_required", http.StatusBadRequest)
	AssetKeyRequiredErr    = apigen.NewApiErr("Asset key is required", "asset_key_required", http.StatusBadRequest)
	AssetKeyInvalidErr     = apigen.NewApiErr("Asset key must be a valid file name", "asset_key_invalid", http.StatusBadRequest)
	AssetNotFoundErr       = apigen.NewApiErr("Asset not found", "asset_not_found", http.StatusNotFound)
	AssetAlreadyExistsErr  = apigen.NewApiErr("Asset key already exists", "asset_key_exists", http.StatusBadRequest)
	AssetContentMissingErr = apigen.NewApiErr("The content of the asset's current version is not in the store", "asset_content_missing", http.StatusConflict)
)

// uniqueAssetName suffixes name until it is free among the assets of the
// target directory (0 = spaceID's root).
func (h *Handler) uniqueAssetName(name string, spaceID, directoryID uint64) string {
	if _, ok := assets.GetAssetInDirectory(h.Store.Queries(), spaceID, directoryID, name); !ok {
		return name
	}
	for suffix := 1; ; suffix++ {
		candidate := name + strconv.Itoa(suffix)
		if _, ok := assets.GetAssetInDirectory(h.Store.Queries(), spaceID, directoryID, candidate); !ok {
			return candidate
		}
	}
}

func mapAssetStoreErr(err error) error {
	if errors.Is(err, secrets.ErrLocked) {
		return SecretsLockedErr
	}
	if errors.Is(err, assets.ErrLargeAssetS3Config) {
		return apigen.NewApiErr(err.Error(), "large_asset_s3_config_required", http.StatusBadRequest)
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

func (h *Handler) PostV1AssetsUpload(ctx apigen.Context, request *http.Request, writer http.ResponseWriter) error {
	asset, err := h.uploadAsset(ctx, request)
	if err != nil {
		return err
	}
	apigen.Respond(ctx, request, writer, h.written(ctx, apigen.CoreEntityType_CORE_ENTITY_ASSET, asset.AssetID), nil)
	return nil
}

func (h *Handler) uploadAsset(ctx apigen.Context, request *http.Request) (*pq.AssetEvent, error) {
	query := request.URL.Query()
	if request.ContentLength < 0 {
		return nil, apigen.NewApiErr("Asset upload requires a Content-Length header", "asset_upload_content_length_required", http.StatusBadRequest)
	}
	if request.ContentLength > math.MaxInt32 {
		return nil, apigen.NewApiErr("Asset upload is too large", "asset_upload_too_large", http.StatusBadRequest)
	}

	if rawAssetID := strings.TrimSpace(query.Get("asset_id")); rawAssetID != "" {
		parsed, parseErr := strconv.ParseUint(rawAssetID, 10, 64)
		if parseErr != nil || parsed == 0 {
			return nil, apigen.NewApiErr("Asset id is invalid", "asset_id_invalid", http.StatusBadRequest)
		}
		if err := h.requireAssetAccess(ctx, vUpdate, parsed); err != nil {
			return nil, err
		}
		asset, err := h.Assets.AppendAssetVersionFromReader(ctx, parsed, ctx.Author(), request.ContentLength, request.Body)
		if err != nil {
			return nil, mapAssetStoreErr(err)
		}
		return asset, nil
	}

	key := strings.TrimSpace(query.Get("key"))
	if key == "" {
		return nil, AssetKeyRequiredErr
	}
	if !laws.ValidAssetKey(key) {
		return nil, AssetKeyInvalidErr
	}
	var spaceID uint64
	if rawSpaceID := strings.TrimSpace(query.Get("space_id")); rawSpaceID != "" {
		parsed, parseErr := strconv.ParseUint(rawSpaceID, 10, 64)
		if parseErr != nil {
			return nil, apigen.NewApiErr("Asset space ID is invalid", "asset_space_id_invalid", http.StatusBadRequest)
		}
		spaceID = parsed
	}
	var directoryID uint64
	if rawDirectoryID := strings.TrimSpace(query.Get("directory_id")); rawDirectoryID != "" {
		parsed, parseErr := strconv.ParseUint(rawDirectoryID, 10, 64)
		if parseErr != nil {
			return nil, apigen.NewApiErr("Asset directory ID is invalid", "asset_directory_id_invalid", http.StatusBadRequest)
		}
		directoryID = parsed
	}
	if err := h.requireAccess(ctx, vCreate, eAsset, valueSpace(spaceID), 0); err != nil {
		return nil, err
	}
	if uniqueKey, _ := strconv.ParseBool(query.Get("unique_key")); uniqueKey {
		key = h.uniqueAssetName(key, spaceID, directoryID)
	}
	asset, err := h.Assets.CreateAssetFromReader(ctx, key, spaceID, directoryID, ctx.Author(), request.ContentLength, request.Body)
	if err != nil {
		return nil, mapAssetStoreErr(err)
	}
	return asset, nil
}

const assetEntity = apigen.CoreEntityType_CORE_ENTITY_ASSET

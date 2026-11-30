package webuihandler

import (
	"bytes"
	"context"
	"errors"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
	"io"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func createTestAsset(h *Handler, ctx apigen.Context, key string, spaceID, directoryID uint64, blob []byte) (*pq.AssetEvent, error) {
	query := url.Values{"key": {key}, "space_id": {strconv.FormatUint(spaceID, 10)}}
	if directoryID != 0 {
		query.Set("directory_id", strconv.FormatUint(directoryID, 10))
	}
	req := httptest.NewRequest("POST", "/v1/assets/upload?"+query.Encode(), bytes.NewReader(blob))
	return h.uploadAsset(ctx, req)
}

// newAssetTestHandler extends the auth test handler with an asset store whose
// content lands in a large-asset root owned by the test.
func newAssetTestHandler(t *testing.T) (*Handler, *apigen.User) {
	t.Helper()
	h, user := newAuthTestHandler(t)
	h.Assets = testAssetStore(t, h)
	return h, user
}

func testAssetStore(t *testing.T, h *Handler) *assets.Store {
	t.Helper()
	root := filepath.Join(t.TempDir(), "large-assets")
	if err := os.Mkdir(root, 0o750); err != nil {
		t.Fatalf("create large asset root: %v", err)
	}
	previous := ainit.StaticConfig.LargeAssetsDir
	ainit.StaticConfig.LargeAssetsDir = root
	t.Cleanup(func() { ainit.StaticConfig.LargeAssetsDir = previous })
	return &assets.Store{
		DB:     h.Store,
		Loader: h.SystemConfig,
		Config: func() *apigen.ClusterSettings {
			settings := h.SystemConfig.Snapshot().Settings
			return &settings
		},
	}
}

func mustCreateAssetDir(t *testing.T, h *Handler, user *apigen.User, spaceID, parentID uint64, key string) *apigen.AssetDirectory {
	t.Helper()
	dir, err := h.PostV1AssetDirectoriesCreate(testCtx(user), &apigen.AssetDirectoryCreateRequest{
		SpaceID: spaceID, ParentID: optID(parentID), Key: key,
	})
	if err != nil {
		t.Fatalf("PostV1AssetDirectoriesCreate(%q): %v", key, err)
	}
	return dir
}

// Content leaves the server only through the raw content route; metadata
// travels on the asset shapes.
func TestGetAssetContentStreamsRawBytes(t *testing.T) {
	h, user := newAssetTestHandler(t)
	asset, err := createTestAsset(h, testCtx(user), "app.conf", 1, 0, []byte("listen 8080;"))
	if err != nil {
		t.Fatalf("createTestAsset: %v", err)
	}
	version := statetest.ValueVersions(h.Store, asset)[0].Version

	req := httptest.NewRequest("GET", "/v1/assets/content?asset_id="+strconv.Itoa(int(asset.AssetID))+"&version="+strconv.Itoa(int(version)), nil)
	rec := httptest.NewRecorder()
	if err := h.GetV1AssetsContent(testCtx(user), req, rec); err != nil {
		t.Fatalf("GetV1AssetsContent: %v", err)
	}
	if got := rec.Body.String(); got != "listen 8080;" {
		t.Fatalf("streamed content = %q, want the uploaded blob", got)
	}
	if ct := rec.Header().Get("Content-Type"); ct != "application/octet-stream" {
		t.Fatalf("Content-Type = %q, want application/octet-stream", ct)
	}
	if cl := rec.Header().Get("Content-Length"); cl != strconv.Itoa(len("listen 8080;")) {
		t.Fatalf("Content-Length = %q, want %d", cl, len("listen 8080;"))
	}

	// A version that resolves to nothing is a not-found, not a stream.
	req = httptest.NewRequest("GET", "/v1/assets/content?asset_id="+strconv.Itoa(int(asset.AssetID))+"&version=999999", nil)
	if err := h.GetV1AssetsContent(testCtx(user), req, httptest.NewRecorder()); !errors.Is(err, AssetNotFoundErr) {
		t.Fatalf("missing version err = %v, want AssetNotFoundErr", err)
	}
	// Both parameters are required.
	req = httptest.NewRequest("GET", "/v1/assets/content?asset_id="+strconv.Itoa(int(asset.AssetID)), nil)
	if err := h.GetV1AssetsContent(testCtx(user), req, httptest.NewRecorder()); err == nil {
		t.Fatal("missing version param did not error")
	}
}

func TestCreateAssetInsideDirectory(t *testing.T) {
	h, user := newAssetTestHandler(t)
	dir := mustCreateAssetDir(t, h, user, 1, 0, "nginx")
	if dir.SpaceID != 1 || idOf(dir.ParentID) != 0 {
		t.Fatalf("dir = %+v, want a root directory in space 1 created by %d", dir, user.ID)
	}

	asset, err := createTestAsset(h, testCtx(user), "site.conf", 1, dir.ID, []byte("server {}"))
	if err != nil {
		t.Fatalf("createTestAsset into directory: %v", err)
	}
	stored, ok := assets.GetAsset(h.Store.Queries(), asset.AssetID)
	if !ok || idOf(stored.Value.Fs.DirectoryID) != dir.ID {
		t.Fatalf("created asset = %+v, want directory %d", stored, dir.ID)
	}
	// The acting user is recorded on the version row; the UI's author display
	// depends on it.
	if statetest.ValueVersions(h.Store, stored)[0].Author != int64(user.ID) {
		t.Fatalf("author = %d, want %d", statetest.ValueVersions(h.Store, stored)[0].Author, user.ID)
	}

	// The same key is free in the root: the sibling namespace is per directory.
	if _, err := createTestAsset(h, testCtx(user), "site.conf", 1, 0, []byte("other")); err != nil {
		t.Fatalf("createTestAsset same key at root: %v", err)
	}
	// But taken inside the directory, and folders share the namespace too.
	if _, err := createTestAsset(h, testCtx(user), "site.conf", 1, dir.ID, []byte("x")); !errors.Is(err, AssetAlreadyExistsErr) {
		t.Fatalf("create over sibling asset err = %v, want AssetAlreadyExistsErr", err)
	}
	if _, err := createTestAsset(h, testCtx(user), "nginx", 1, 0, []byte("x")); !errors.Is(err, AssetAlreadyExistsErr) {
		t.Fatalf("create over sibling folder err = %v, want AssetAlreadyExistsErr", err)
	}
}

func TestCreateAssetIntoMissingOrForeignDirectoryIsNotFound(t *testing.T) {
	h, user := newAssetTestHandler(t)
	if _, err := createTestAsset(h, testCtx(user), "app.yaml", 1, 999, []byte("x")); !errors.Is(err, AssetDirectoryNotFoundErr) {
		t.Fatalf("create into missing directory err = %v, want AssetDirectoryNotFoundErr", err)
	}

	space, err := h.PostV1SpacesCreate(testCtx(user), &apigen.SpaceSetRequest{Name: "staging"})
	if err != nil {
		t.Fatalf("PostV1SpacesCreate: %v", err)
	}
	foreign := mustCreateAssetDir(t, h, user, space.ID, 0, "tls")
	// A directory in another space does not exist from this space's viewpoint.
	if _, err := createTestAsset(h, testCtx(user), "cert.pem", 1, foreign.ID, []byte("pem")); !errors.Is(err, AssetDirectoryNotFoundErr) {
		t.Fatalf("create into foreign-space directory err = %v, want AssetDirectoryNotFoundErr", err)
	}
}

func TestUploadAssetIntoDirectory(t *testing.T) {
	h, user := newAssetTestHandler(t)
	dir := mustCreateAssetDir(t, h, user, 1, 0, "bundles")

	upload := func(query string) {
		t.Helper()
		req := httptest.NewRequest("POST", "/v1/assets/upload?"+query, strings.NewReader("payload"))
		req.Header.Set("Accept", "application/json")
		if err := h.PostV1AssetsUpload(testCtx(user), req, httptest.NewRecorder()); err != nil {
			t.Fatalf("PostV1AssetsUpload(%s): %v", query, err)
		}
	}

	upload("key=app.tar&unique_key=1&space_id=1&directory_id=" + strconv.Itoa(int(dir.ID)))
	uploaded, ok := assets.GetAssetInDirectory(h.Store.Queries(), 1, dir.ID, "app.tar")
	if !ok {
		t.Fatalf("uploaded asset not found in directory %d", dir.ID)
	}
	if stored, ok := assets.GetAsset(h.Store.Queries(), uploaded.ID); !ok || statetest.ValueVersions(h.Store, stored)[0].Author != int64(user.ID) {
		t.Fatalf("uploaded version created-by = %+v, want user %d", stored, user.ID)
	}

	// A taken key is suffixed within the same directory, not the root.
	upload("key=app.tar&unique_key=1&space_id=1&directory_id=" + strconv.Itoa(int(dir.ID)))
	if _, ok := assets.GetAssetInDirectory(h.Store.Queries(), 1, dir.ID, "app.tar1"); !ok {
		t.Fatalf("second upload did not suffix within the directory")
	}
	if _, ok := assets.GetAssetInDirectory(h.Store.Queries(), 1, 0, "app.tar"); ok {
		t.Fatalf("upload leaked into the space root")
	}
}

func TestMoveAssetBetweenDirectories(t *testing.T) {
	h, user := newAssetTestHandler(t)
	dir := mustCreateAssetDir(t, h, user, 1, 0, "app")

	asset, err := createTestAsset(h, testCtx(user), "config.yaml", 1, 0, []byte("a: 1"))
	if err != nil {
		t.Fatalf("createTestAsset: %v", err)
	}
	moved, err := h.assetsMove(testCtx(user), &apigen.AssetMoveRequest{
		AssetID: asset.AssetID, AssetDirectoryID: optID(dir.ID),
	})
	if err != nil {
		t.Fatalf("PostV1AssetsMove: %v", err)
	}
	if idOf(moved.Value.Fs.DirectoryID) != dir.ID {
		t.Fatalf("moved asset directory = %d, want %d", idOf(moved.Value.Fs.DirectoryID), dir.ID)
	}
	// The version index survives the move untouched: deployment specs pin
	// (asset id, value version) pairs.
	if len(statetest.ValueVersions(h.Store, moved)) != 1 || statetest.ValueVersions(h.Store, moved)[0].Ref != statetest.ValueVersions(h.Store, asset)[0].Ref {
		t.Fatalf("content versions changed across the move: %+v, want version %s", statetest.ValueVersions(h.Store, moved), statetest.ValueVersions(h.Store, asset)[0].Ref)
	}

	// A sibling with the same key blocks the move back out.
	if _, err := createTestAsset(h, testCtx(user), "config.yaml", 1, 0, []byte("root")); err != nil {
		t.Fatalf("createTestAsset at root: %v", err)
	}
	if _, err := h.assetsMove(testCtx(user), &apigen.AssetMoveRequest{
		AssetID: asset.AssetID, AssetDirectoryID: optID(0),
	}); !errors.Is(err, AssetAlreadyExistsErr) {
		t.Fatalf("move onto taken key err = %v, want AssetAlreadyExistsErr", err)
	}
}

// An asset moves to another space as a clone under a new id that names the
// stored content of the source's current version. No content is copied, and
// the content outlives the old asset. Directories still refuse.
func TestCrossSpaceAssetMove(t *testing.T) {
	h, user := newAssetTestHandler(t)
	ctx := testCtx(user)
	team, other := mustSpace(t, h, "team"), mustSpace(t, h, "other")
	dir := mustCreateAssetDir(t, h, user, team.ID, 0, "app")
	nested := mustCreateAssetDir(t, h, user, team.ID, dir.ID, "conf")

	first, err := createTestAsset(h, ctx, "config.yaml", team.ID, dir.ID, []byte("a: 1"))
	if err != nil {
		t.Fatalf("createTestAsset: %v", err)
	}
	asset, err := h.uploadAsset(ctx, httptest.NewRequest("POST", "/v1/assets/upload?asset_id="+strconv.FormatUint(first.AssetID, 10), bytes.NewReader([]byte("a: 2"))))
	if err != nil {
		t.Fatalf("upload of a second version: %v", err)
	}
	if asset.ValueVersion != 2 {
		t.Fatalf("the second upload wrote version %d, want 2", asset.ValueVersion)
	}
	current := apigen.ValueRef{ID: asset.AssetID, Version: 2}

	spec := remoteDeploymentSpec("registry/web", virtualNetworking())
	spec.Workload.Value.Container.Runtime.AssetMounts = []apigen.AssetMount{{
		Asset: assetRefOf(current), ContainerPath: "/etc/app.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY,
	}}
	spec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{
		"CONF": {Value: apigen.EnvVarValueOneof{Asset: &apigen.AssetEnv{Asset: assetRefOf(current)}}},
	}
	web := createTestDeployment(h.Store, "node1", team.ID, "web", &spec)
	stale := remoteDeploymentSpec("registry/old", virtualNetworking())
	stale.Workload.Value.Container.Runtime.AssetMounts = []apigen.AssetMount{{
		Asset: assetRefOf(apigen.ValueRef{ID: asset.AssetID, Version: 1}), ContainerPath: "/etc/app.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY,
	}}
	old := createTestDeployment(h.Store, "node1", team.ID, "old", &stale)

	before := globalSeq(t, h)
	preview := previewOf(t, h, ctx, assetType, asset.AssetID, other.ID)
	refusedWith(t, preview, values.MoveReferencesOutsideSpaceErr, web.Deployment.ID, old.Deployment.ID)
	refusedWith(t, preview, values.MovePinsOldVersionErr, old.Deployment.ID)
	if _, err := h.assetsMove(ctx, &apigen.AssetMoveRequest{AssetID: asset.AssetID, SpaceID: optID(1), ReferencingDeployments: preview.ReferencingDeployments}); !errors.Is(err, values.MovePinsOldVersionErr) {
		t.Fatalf("move with a mount of an old version: err = %v, want %v", err, values.MovePinsOldVersionErr)
	}
	if after := globalSeq(t, h); after != before {
		t.Fatalf("refused moves wrote: seq %d, was %d", after, before)
	}
	if err := h.deploymentService().Delete(apigen.Context{Ctx: context.Background()}, old.Deployment.ID, 0); err != nil {
		t.Fatalf("delete the deployment on the old version: %v", err)
	}

	preview = previewOf(t, h, ctx, assetType, asset.AssetID, 1)
	if len(preview.Refusals) != 0 || len(preview.ReferencingDeployments) != 1 {
		t.Fatalf("preview = %+v, want no refusal and the one referrer", preview)
	}
	next := watchCommits(t, h)
	moved, err := h.assetsMove(ctx, &apigen.AssetMoveRequest{
		AssetID: asset.AssetID, AssetDirectoryID: optID(0), SpaceID: optID(1), ReferencingDeployments: preview.ReferencingDeployments,
	})
	if err != nil {
		t.Fatalf("cross-space asset move: %v", err)
	}
	assertMoveCommit(t, h, next(), assetType, asset.AssetID, moved.AssetID, entityRef(deploymentType, web.Deployment.ID))
	if moved.AssetID == asset.AssetID || moved.SpaceID() != 1 || idOf(moved.Value.Fs.DirectoryID) != 0 || moved.ValueVersion != 1 {
		t.Fatalf("moved asset = %d in space %d dir %d at version %d, want a new id in space 1 dir 0 at version 1", moved.AssetID, moved.SpaceID(), idOf(moved.Value.Fs.DirectoryID), moved.ValueVersion)
	}
	if moved.Value.StorageKey == "" || moved.Value.StorageKey != asset.Value.StorageKey || !bytes.Equal(moved.Value.Sha256, asset.Value.Sha256) || moved.Value.SizeBytes != asset.Value.SizeBytes {
		t.Fatalf("the clone names content %q %x, want the source's %q %x", moved.Value.StorageKey, moved.Value.Sha256, asset.Value.StorageKey, asset.Value.Sha256)
	}
	if _, ok := assets.GetAsset(h.Store.Queries(), asset.AssetID); ok {
		t.Fatal("the old asset is still live after the move")
	}
	runtime := h.deploymentByID(web.Deployment.ID).Deployment.Spec.Container().Runtime
	if mount := runtime.AssetMounts[0].Asset; mount.AssetID != moved.AssetID || mount.Version != 1 {
		t.Fatalf("asset mount = %+v, want the clone %d at version 1", mount, moved.AssetID)
	}
	if env := runtime.EnvVars["CONF"].Value.Asset.Asset; env.AssetID != moved.AssetID || env.Version != 1 {
		t.Fatalf("asset env = %+v, want the clone %d at version 1", env, moved.AssetID)
	}

	// The sweep of unreferenced content keeps the key the clone names and
	// removes the content of the version that was left behind.
	if err := h.Assets.SweepUnreferencedStoreRows(time.Now().Add(time.Hour)); err != nil {
		t.Fatalf("SweepUnreferencedStoreRows: %v", err)
	}
	_, body, err := h.Assets.OpenAsset(context.Background(), apigen.ValueRef{ID: moved.AssetID, Version: 1})
	if err != nil {
		t.Fatalf("open the clone's content after the sweep: %v", err)
	}
	content, err := io.ReadAll(body)
	body.Close()
	if err != nil || string(content) != "a: 2" {
		t.Fatalf("the clone's content = %q, %v, want the current version", content, err)
	}

	// A mounted asset cannot be deleted.
	if err := h.PostV1AssetsDelete(ctx, &apigen.AssetDeleteRequest{AssetID: moved.AssetID}); !errors.Is(err, deployments.ReferenceInUseErr) {
		t.Fatalf("mounted asset delete err = %v, want deployments.ReferenceInUseErr", err)
	}

	if _, err := h.PostV1AssetDirectoriesMove(ctx, &apigen.AssetDirectoryMoveRequest{
		DirectoryID: nested.ID, NewParentID: optID(0), SpaceID: optID(other.ID),
	}); !errors.Is(err, AssetSpaceMoveUnsupportedErr) {
		t.Fatalf("cross-space directory move err = %v, want AssetSpaceMoveUnsupportedErr", err)
	}
	stayed, ok := assets.GetAssetDirectoryMeta(h.Store.Queries(), nested.ID)
	if !ok {
		t.Fatal("directory vanished after a rejected move")
	}
	if idOf(stayed.ParentID) != dir.ID || stayed.SpaceID != team.ID {
		t.Fatalf("directory = space %d parent %d after a rejected move, want space %d parent %d",
			stayed.SpaceID, idOf(stayed.ParentID), team.ID, dir.ID)
	}

	// Naming the asset's own space is a directory move of the same asset: the
	// explorer sends the target space on every drop, and a mounted asset
	// needs no referrer list for it.
	same, err := h.assetsMove(ctx, &apigen.AssetMoveRequest{AssetID: moved.AssetID, AssetDirectoryID: optID(0), SpaceID: optID(1)})
	if err != nil || same.AssetID != moved.AssetID {
		t.Fatalf("same-space move with an explicit space = %+v, %v, want the same asset", same, err)
	}
}

func TestRenameAndMoveAssetDirectories(t *testing.T) {
	h, user := newAssetTestHandler(t)
	parent := mustCreateAssetDir(t, h, user, 1, 0, "a")
	child := mustCreateAssetDir(t, h, user, 1, parent.ID, "b")

	renamed, err := h.PostV1AssetDirectoriesRename(testCtx(user), &apigen.AssetDirectoryRenameRequest{
		DirectoryID: child.ID, NewKey: "c",
	})
	if err != nil {
		t.Fatalf("PostV1AssetDirectoriesRename: %v", err)
	}
	if renamed.Key != "c" || idOf(renamed.ParentID) != parent.ID {
		t.Fatalf("renamed = %+v, want key c under parent %d", renamed, parent.ID)
	}

	// The rename target namespace spans assets and directories.
	if _, err := createTestAsset(h, testCtx(user), "taken", 1, parent.ID, []byte("x")); err != nil {
		t.Fatalf("createTestAsset: %v", err)
	}
	if _, err := h.PostV1AssetDirectoriesRename(testCtx(user), &apigen.AssetDirectoryRenameRequest{
		DirectoryID: child.ID, NewKey: "taken",
	}); !errors.Is(err, AssetDirectoryKeyTakenErr) {
		t.Fatalf("rename onto sibling asset err = %v, want AssetDirectoryKeyTakenErr", err)
	}

	// A directory cannot be moved inside its own subtree.
	if _, err := h.PostV1AssetDirectoriesMove(testCtx(user), &apigen.AssetDirectoryMoveRequest{
		DirectoryID: parent.ID, NewParentID: optID(child.ID),
	}); !errors.Is(err, AssetDirectoryCycleErr) {
		t.Fatalf("cycle move err = %v, want AssetDirectoryCycleErr", err)
	}

	moved, err := h.PostV1AssetDirectoriesMove(testCtx(user), &apigen.AssetDirectoryMoveRequest{
		DirectoryID: child.ID, NewParentID: optID(0),
	})
	if err != nil {
		t.Fatalf("PostV1AssetDirectoriesMove to root: %v", err)
	}
	if idOf(moved.ParentID) != 0 {
		t.Fatalf("moved parent = %d, want the root", idOf(moved.ParentID))
	}
}

func TestDeleteAssetDirectoryOnlyWhenEmpty(t *testing.T) {
	h, user := newAssetTestHandler(t)
	dir := mustCreateAssetDir(t, h, user, 1, 0, "tmp")
	asset, err := createTestAsset(h, testCtx(user), "k.txt", 1, dir.ID, []byte("v"))
	if err != nil {
		t.Fatalf("createTestAsset: %v", err)
	}

	if err := h.PostV1AssetDirectoriesDelete(testCtx(user), &apigen.AssetDirectoryDeleteRequest{
		DirectoryID: dir.ID,
	}); !errors.Is(err, AssetDirectoryNotEmptyErr) {
		t.Fatalf("delete of non-empty directory err = %v, want AssetDirectoryNotEmptyErr", err)
	}

	if _, err := h.assetsMove(testCtx(user), &apigen.AssetMoveRequest{AssetID: asset.AssetID}); err != nil {
		t.Fatalf("PostV1AssetsMove to root: %v", err)
	}
	if err := h.PostV1AssetDirectoriesDelete(testCtx(user), &apigen.AssetDirectoryDeleteRequest{
		DirectoryID: dir.ID,
	}); err != nil {
		t.Fatalf("delete of emptied directory: %v", err)
	}

	list, err := h.PostV1AssetDirectoriesList(testCtx(user))
	if err != nil {
		t.Fatalf("PostV1AssetDirectoriesList: %v", err)
	}
	for _, d := range list.Items {
		if d.ID == dir.ID {
			t.Fatalf("deleted directory still listed: %+v", d)
		}
	}
}

func TestGlobalStateIncludesAssetDirectories(t *testing.T) {
	h, user := newAssetTestHandler(t)
	dir := mustCreateAssetDir(t, h, user, 1, 0, "app")

	msg, err := h.PostV1GlobalEvents(testCtx(user), &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatalf("PostV1GlobalEvents: %v", err)
	}
	dirs := foldOpening(msg)[apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY]
	if len(dirs) != 1 || dirs[dir.ID] == nil || dirs[dir.ID].Value.AssetDirectory.ID != dir.ID {
		t.Fatalf("bootstrap asset directories = %+v, want the one created", dirs)
	}
}

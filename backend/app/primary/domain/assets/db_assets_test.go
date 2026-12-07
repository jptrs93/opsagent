package assets

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"testing"

	"github.com/google/uuid"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func contentSha(blob []byte) string {
	sum := sha256.Sum256(blob)
	return hex.EncodeToString(sum[:])
}

// mustPutAssetContent lands blob in the content store (if absent) as a local
// file and returns its sha and storage key. Test-only convenience.
func mustPutAssetContent(s *state.Engine, blob []byte) (sha, storageKey string) {
	sha = contentSha(blob)
	if row, ok := GetAssetStoreRowBySha(s.Queries(), sha); ok {
		return sha, row.ID
	}
	storageKey = uuid.Must(uuid.NewV7()).String()
	if err := os.WriteFile(localPath(storageKey), blob, 0o600); err != nil {
		panic(err)
	}
	InsertAssetStoreRow(s.Queries(), storageKey, sha, int64(len(blob)), 1, 0)
	return sha, storageKey
}

func directoryRef(id uint64) apigen.Maybe[uint64] {
	if id == 0 {
		return apigen.Maybe[uint64]{}
	}
	return apigen.Some(id)
}

// createAssetWithVersion creates an asset that names content through a
// write of entities, as the node of the primary.
func createAssetWithVersion(s *state.Engine, key string, spaceID, directoryID uint64, sha, storageKey string, sizeBytes int64) (*pq.AssetEvent, error) {
	a := apigen.Asset{Fs: apigen.AssetFs{Key: key, DirectoryID: directoryRef(directoryID)}, SpaceID: nodes.NormalizedUserSpaceID(spaceID), SizeBytes: uint64(sizeBytes), Sha256: pq.Sha256Bytes(sha), StorageKey: storageKey}
	id, err := statetest.WriteAsset(s, a)
	if err != nil {
		return nil, err
	}
	asset, _ := GetAsset(s.Queries(), id)
	return asset, nil
}

// appendAssetVersion gives an asset other content through a write of
// entities. It writes nothing for the content the asset names.
func appendAssetVersion(s *state.Engine, assetID uint64, sha, storageKey string, sizeBytes int64) (*pq.AssetEvent, error) {
	existing, ok := GetAsset(s.Queries(), assetID)
	if !ok {
		return nil, laws.ErrAssetNotFound
	}
	a := existing.Value
	a.ID = assetID
	if a.StorageKey == storageKey && hex.EncodeToString(a.Sha256) == sha {
		return existing, nil
	}
	a.SizeBytes, a.Sha256, a.StorageKey = uint64(sizeBytes), pq.Sha256Bytes(sha), storageKey
	if _, err := statetest.WriteAsset(s, a); err != nil {
		return nil, err
	}
	asset, _ := GetAsset(s.Queries(), assetID)
	return asset, nil
}

// createAsset uploads blob and creates the asset that names it.
func createAsset(s *Store, key string, spaceID, directoryID uint64, blob []byte) (*pq.AssetEvent, error) {
	content, err := s.Upload(context.Background(), bytes.NewReader(blob))
	if err != nil {
		return nil, err
	}
	return createAssetWithVersion(s.DB, key, spaceID, directoryID, hex.EncodeToString(content.Sha256), content.StorageKey, content.SizeBytes)
}

func storedContent(t *testing.T, joined pq.AssetVersionJoined) string {
	t.Helper()
	got, err := os.ReadFile(localPath(joined.Store.ID))
	if err != nil {
		t.Fatalf("read stored content %s: %v", joined.Store.ID, err)
	}
	return string(got)
}

func deleteAsset(s *state.Engine, id uint64) error {
	ctx := context.Background()
	return state.Write(s, s.Self(), func(_ *pq.Queries, b *state.Block) error {
		b.Apply(ctx, pq.DeleteMutation(assetType, id))
		return nil
	})
}

func openTestStore(t *testing.T) *state.Engine {
	t.Helper()
	useTempAssetRoot(t)
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	return store
}

// SetAssetByKey creates the asset in spaceID's root on first use and appends a
// version on each later call. Test-only convenience over the public write API.
func setAssetByKey(s *state.Engine, key string, blob []byte, spaceIDs ...uint64) *pq.AssetEvent {
	spaceID := nodes.DefaultSpaceID
	if len(spaceIDs) > 0 {
		spaceID = nodes.NormalizedUserSpaceID(spaceIDs[0])
	}
	sha, storageKey := mustPutAssetContent(s, blob)
	if existing, ok := GetAssetInDirectory(s.Queries(), spaceID, 0, key); ok {
		a, err := appendAssetVersion(s, existing.ID, sha, storageKey, int64(len(blob)))
		if err != nil {
			panic(fmt.Sprintf("SetAssetByKey append: %v", err))
		}
		return a
	}
	a, err := createAssetWithVersion(s, key, spaceID, 0, sha, storageKey, int64(len(blob)))
	if err != nil {
		panic(fmt.Sprintf("SetAssetByKey create: %v", err))
	}
	return a
}

func TestAssetsAreVersionedAndImmutable(t *testing.T) {
	store := openTestStore(t)

	a1 := setAssetByKey(store, "nginx.conf", []byte("events {}\n"))
	v1 := statetest.LatestValue(store, a1)
	if a1.AssetID == 0 || v1 == nil || v1.Version != 1 || a1.SpaceID() != nodes.DefaultSpaceID {
		t.Fatalf("first write = asset %d latest %+v space %d, want nonzero ids version 1 space %d", a1.AssetID, v1, a1.SpaceID(), nodes.DefaultSpaceID)
	}
	if v1.Sha256 != contentSha([]byte("events {}\n")) {
		t.Fatalf("first version sha = %q, want content sha", v1.Sha256)
	}
	a2 := setAssetByKey(store, "nginx.conf", []byte("events {}\nhttp {}\n"))
	v2 := statetest.LatestValue(store, a2)
	if v2.Ref == v1.Ref || v2.Version != 2 || a2.AssetID != a1.AssetID {
		t.Fatalf("second version = %s asset %d version %d, want new ref, same asset, version 2", v2.Ref, a2.AssetID, v2.Version)
	}

	latest, ok := GetAsset(store.Queries(), a1.AssetID)
	if !ok {
		t.Fatal("asset not found")
	}
	if lv := statetest.LatestValue(store, latest); lv.Ref != v2.Ref || lv.Version != 2 || latest.SpaceID() != nodes.DefaultSpaceID {
		t.Fatalf("latest version = %+v space %d", lv, latest.SpaceID())
	}
	if joined, ok := GetAssetValueJoined(store.Queries(), v2.Ref); !ok || storedContent(t, joined) != "events {}\nhttp {}\n" {
		t.Fatalf("latest content ok=%v", ok)
	}
	if joined, ok := GetAssetValueJoined(store.Queries(), v1.Ref); !ok || joined.Version.ValueVersion != 1 || storedContent(t, joined) != "events {}\n" {
		t.Fatalf("old value by pair = %+v ok=%v", joined, ok)
	}

	// The old version is immutable: still listed and its content still resolves.
	if old := statetest.ValueVersions(store, latest)[1]; old.Ref != v1.Ref || old.Version != 1 {
		t.Fatalf("old version = %+v", old)
	}
	if joined, ok := GetAssetValueJoined(store.Queries(), v1.Ref); !ok || storedContent(t, joined) != "events {}\n" {
		t.Fatalf("old content ok=%v", ok)
	}

	items := ListAssets(store.Queries())
	if len(items) != 1 {
		t.Fatalf("asset list length = %d, want 1", len(items))
	}
	asset := items[0]
	if asset.AssetID != a1.AssetID || asset.Value.Fs.Key != "nginx.conf" || asset.SpaceID() != nodes.DefaultSpaceID {
		t.Fatalf("asset = %+v", asset)
	}
	// content_versions are newest first: [0] is the latest.
	if len(statetest.ValueVersions(store, asset)) != 2 ||
		statetest.ValueVersions(store, asset)[0].Ref != v2.Ref || statetest.ValueVersions(store, asset)[0].Version != 2 ||
		statetest.ValueVersions(store, asset)[0].SizeBytes != int64(len("events {}\nhttp {}\n")) ||
		statetest.ValueVersions(store, asset)[0].Sha256 != v2.Sha256 ||
		!statetest.ValueVersions(store, asset)[0].CreatedAt.Equal(v2.CreatedAt) ||
		statetest.ValueVersions(store, asset)[1].Ref != v1.Ref || statetest.ValueVersions(store, asset)[1].Version != 1 {
		t.Fatalf("asset content versions = %+v", statetest.ValueVersions(store, asset))
	}

	deleteAsset(store, a1.AssetID)
	if _, ok := GetAsset(store.Queries(), a1.AssetID); ok {
		t.Fatal("asset still found after delete")
	}
	if _, ok := GetAsset(store.Queries(), a1.AssetID); ok {
		t.Fatal("asset row still found after delete")
	}
}

func TestAssetVersionsShareContentBySha(t *testing.T) {
	store := openTestStore(t)
	blob := []byte("shared content")

	a := setAssetByKey(store, "a.conf", blob)
	b := setAssetByKey(store, "b.conf", blob)
	aSha := statetest.LatestValue(store, a).Sha256
	if aSha != statetest.LatestValue(store, b).Sha256 {
		t.Fatalf("shas differ: %q vs %q", aSha, statetest.LatestValue(store, b).Sha256)
	}
	if CountAssetVersionsBySha(store.Queries(), aSha) != 2 {
		t.Fatalf("versions by sha = %d, want 2", CountAssetVersionsBySha(store.Queries(), aSha))
	}
	if rows := ListAssetStoreRowMetas(store.Queries()); len(rows) != 1 {
		t.Fatalf("store rows = %d, want 1 shared row", len(rows))
	}
}

func TestAssetVersionRequiresStoredContent(t *testing.T) {
	store := openTestStore(t)
	if _, err := createAssetWithVersion(store, "app.yaml", nodes.DefaultSpaceID, 0, contentSha([]byte("missing")), "no-such-key", 7); !errors.Is(err, laws.ErrAssetContentMissing) {
		t.Fatalf("create without content err = %v, want laws.ErrAssetContentMissing", err)
	}
	a := setAssetByKey(store, "app.yaml", []byte("x"))
	if _, err := appendAssetVersion(store, a.AssetID, contentSha([]byte("missing")), "no-such-key", 7); !errors.Is(err, laws.ErrAssetContentMissing) {
		t.Fatalf("append without content err = %v, want laws.ErrAssetContentMissing", err)
	}
	_, key := mustPutAssetContent(store, []byte("x"))
	if _, err := appendAssetVersion(store, a.AssetID, contentSha([]byte("other")), key, 5); !errors.Is(err, laws.ErrAssetContentMissing) {
		t.Fatalf("append with a key holding different content err = %v, want laws.ErrAssetContentMissing", err)
	}
}

func TestCreateAssetRejectsDuplicateAndInvalidKeys(t *testing.T) {
	store := openTestStore(t)
	sha, storageKey := mustPutAssetContent(store, []byte("x"))
	if _, err := createAssetWithVersion(store, "app.yaml", nodes.DefaultSpaceID, 0, sha, storageKey, 1); err != nil {
		t.Fatalf("create: %v", err)
	}
	if _, err := createAssetWithVersion(store, "app.yaml", nodes.DefaultSpaceID, 0, sha, storageKey, 1); !errors.Is(err, laws.ErrAssetAlreadyExists) {
		t.Fatalf("duplicate create error = %v, want %v", err, laws.ErrAssetAlreadyExists)
	}
	// Same key in another space is a different file system.
	if err := state.Write(store, store.Self(), func(_ *pq.Queries, b *state.Block) error {
		b.Apply(context.Background(), pq.SpaceMutation(pq.Create, apigen.Space{ID: 2, Name: "team"}))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if _, err := createAssetWithVersion(store, "app.yaml", 2, 0, sha, storageKey, 1); err != nil {
		t.Fatalf("create in second space: %v", err)
	}
	for _, key := range []string{"", ".", "..", "a/b", "a\\b", "a\x00b"} {
		var law *apigen.LawError
		if _, err := createAssetWithVersion(store, key, nodes.DefaultSpaceID, 0, sha, storageKey, 1); !errors.As(err, &law) {
			t.Fatalf("key %q error = %v, want a law of a file name", key, err)
		}
	}
}

func TestSoftDeleteHidesRowAndFreesName(t *testing.T) {
	store := openTestStore(t)

	v := setAssetByKey(store, "app.conf", []byte("v1"))
	deleteAsset(store, v.AssetID)
	if _, ok := GetAsset(store.Queries(), v.AssetID); ok {
		t.Fatal("deleted asset still resolves by id")
	}
	if _, ok := GetAssetInDirectory(store.Queries(), nodes.DefaultSpaceID, 0, "app.conf"); ok {
		t.Fatal("deleted asset still resolves by key")
	}
	if got := ListAssets(store.Queries()); len(got) != 0 {
		t.Fatalf("ListAssets after delete = %d items, want 0", len(got))
	}
	// The name is reusable, and the old asset's version rows go with it.
	replacement := setAssetByKey(store, "app.conf", []byte("v2"))
	if replacement.AssetID == v.AssetID {
		t.Fatal("recreated asset reused the deleted identity")
	}
	if joined, ok := GetAssetValueJoined(store.Queries(), apigen.ValueRef{ID: v.AssetID, Version: 1}); ok {
		t.Fatalf("deleted asset version still resolves: %+v", joined)
	}
}

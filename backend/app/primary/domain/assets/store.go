package assets

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"math"
	"os"
	"sync"

	"github.com/jptrs93/opsagent/backend/lib/s3util"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"

	"github.com/aws/aws-sdk-go-v2/aws"
	"github.com/aws/aws-sdk-go-v2/service/s3"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var ErrLargeAssetS3Config = errors.New("large asset S3 settings are not configured")
var ErrAssetS3ConfigChangeRequiresLocal = errors.New("large asset S3 configuration cannot change while S3 assets or pending uploads exist")

type Store struct {
	DB         *state.Engine
	Config     func() *apigen.ClusterSettings
	Loader     systemconfig.Loader
	Secrets    secretStore
	TargetWake <-chan struct{}

	// mu is the asset operation lock. A write that names content, a move of
	// an asset, a write of the cluster settings and the sweep hold it.
	mu sync.Mutex
	// completeMu orders the uploads once their bytes are staged, so two
	// uploads of the same content make one row.
	completeMu sync.Mutex

	wakeOnce sync.Once
	wake     chan struct{}

	statusMu  sync.Mutex
	lastError string
}

type secretStore interface {
	RevealByRef(ref apigen.ValueRef) ([]byte, error)
}

func (s *Store) AssetOperationLocker() sync.Locker {
	return &s.mu
}

func (s *Store) wakeChan() chan struct{} {
	s.wakeOnce.Do(func() { s.wake = make(chan struct{}, 1) })
	return s.wake
}

func (s *Store) RequestReconcile() {
	select {
	case s.wakeChan() <- struct{}{}:
	default:
	}
}

func (s *Store) storageTarget(cfg *apigen.ClusterSettings) systemconfig.AssetStorageTarget {
	return systemconfig.LargeAssetStorageTarget(s.Loader, *cfg)
}

func (s *Store) ValidateSettingsUpdate(current, next apigen.ClusterSettings) error {
	if s.effectiveS3Identity(current) == s.effectiveS3Identity(next) {
		return nil
	}
	for _, row := range ListAssetStoreRowMetas(s.DB.Queries()) {
		if row.RemoteStatus == 1 || row.Staging() {
			return ErrAssetS3ConfigChangeRequiresLocal
		}
	}
	return nil
}

type s3Identity struct {
	separate    bool
	accessKeyID string
	secret      apigen.ValueRef
	bucket      string
	path        string
	region      string
	endpoint    string
}

func (s *Store) effectiveS3Identity(settings apigen.ClusterSettings) s3Identity {
	separate := s.Loader.MustLoadBoolSetting(settings.LargeAssets.UseSeparateS3)
	accessKeyID := settings.Backup.S3AccessKeyID
	secret := settings.Backup.S3SecretAccessKey
	bucket := settings.Backup.S3Bucket
	region := settings.Backup.S3Region
	endpoint := settings.Backup.S3Endpoint
	if separate {
		accessKeyID = settings.LargeAssets.S3AccessKeyID
		secret = settings.LargeAssets.S3SecretAccessKey
		bucket = settings.LargeAssets.S3Bucket
		region = settings.LargeAssets.S3Region
		endpoint = settings.LargeAssets.S3Endpoint
	}
	return s3Identity{
		separate:    separate,
		accessKeyID: s.Loader.MustLoadStringSetting(accessKeyID),
		secret:      secretRefOf(secret),
		bucket:      s.Loader.MustLoadStringSetting(bucket),
		path:        s.Loader.MustLoadStringSetting(settings.LargeAssets.S3Path),
		region:      s.Loader.MustLoadStringSetting(region),
		endpoint:    s.Loader.MustLoadStringSetting(endpoint),
	}
}

// notifyContentMoved publishes every asset whose versions link the sha, after
// its content changed storage side or finished hashing.

// MaxContentBytes is the largest content the store takes.
const MaxContentBytes = math.MaxInt32

var ErrContentTooLarge = fmt.Errorf("asset content is too large: the maximum is %d bytes", MaxContentBytes)

// Content is what the store holds of an upload: the key that names the
// bytes, their hash and their size. An asset names all three.
type Content struct {
	StorageKey string
	Sha256     []byte
	SizeBytes  int64
}

// Upload stores the bytes of r and returns the key that names them. No
// asset names the content yet. A write of an asset names it after, and the
// sweep removes content that no asset names once its grace has passed.
//
// The bytes are staged and hashed with no lock held, so an upload does not
// hold up a read of an asset or another upload. Content the store already
// holds is not stored twice: the upload is answered with the key of the
// content that is there. The content is durable when Upload returns, on
// the disk of the primary or in the bucket as the storage target says.
func (s *Store) Upload(ctx context.Context, r io.Reader) (Content, error) {
	q := s.DB.Queries()
	storeID, cfg := s.stageUpload()
	target := s.storageTarget(cfg)
	discard := func() {
		if err := os.Remove(localPath(storeID)); err != nil && !os.IsNotExist(err) {
			slog.WarnContext(ctx, fmt.Sprintf("removing staged asset %s failed", storeID), "err", err)
		}
		DeleteAssetStoreRow(q, storeID)
	}
	file, err := os.OpenFile(localPath(storeID), os.O_RDWR|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		discard()
		return Content{}, fmt.Errorf("stage asset upload: %w", err)
	}
	defer file.Close()
	hasher := sha256.New()
	size, err := io.Copy(io.MultiWriter(file, hasher), io.LimitReader(r, MaxContentBytes+1))
	if err != nil {
		discard()
		return Content{}, fmt.Errorf("stage asset upload: %w", err)
	}
	if size > MaxContentBytes {
		discard()
		return Content{}, ErrContentTooLarge
	}
	if err := file.Sync(); err != nil {
		discard()
		return Content{}, fmt.Errorf("sync staged asset upload: %w", err)
	}
	sum := hasher.Sum(nil)
	sha := hex.EncodeToString(sum)

	s.completeMu.Lock()
	defer s.completeMu.Unlock()
	if existing, ok := s.heldContent(sha); ok {
		discard()
		return Content{StorageKey: existing.ID, Sha256: sum, SizeBytes: existing.SizeBytes}, nil
	}
	local, remote := int64(1), int64(0)
	if target.UsesS3() {
		client, bucket, err := s.s3Client(cfg)
		if err != nil {
			discard()
			return Content{}, err
		}
		if _, err := file.Seek(0, io.SeekStart); err != nil {
			discard()
			return Content{}, fmt.Errorf("stage asset upload: %w", err)
		}
		key := objectKey(s.Loader.MustLoadStringSetting(cfg.LargeAssets.S3Path), storeID)
		if _, err := client.PutObject(ctx, &s3.PutObjectInput{
			Bucket:        aws.String(bucket),
			Key:           aws.String(key),
			Body:          file,
			ContentLength: aws.Int64(size),
		}); err != nil {
			discard()
			return Content{}, fmt.Errorf("write asset to s3: %w", err)
		}
		remote = 1
		if !target.UsesLocal() {
			local = 0
		}
	}
	if local == 1 {
		if err := syncDir(ainit.StaticConfig.LargeAssetsDir); err != nil {
			discard()
			return Content{}, fmt.Errorf("sync large asset directory: %w", err)
		}
	}
	CompleteAssetStoreRow(q, storeID, sha, size, local, remote)
	if local == 0 {
		if err := os.Remove(localPath(storeID)); err != nil && !os.IsNotExist(err) {
			slog.WarnContext(ctx, fmt.Sprintf("removing staged asset %s failed", storeID), "err", err)
		}
	}
	return Content{StorageKey: storeID, Sha256: sum, SizeBytes: size}, nil
}

// stageUpload makes the staging row of an upload and reads the settings it
// is stored under. Both are under the asset operation lock: a write of the
// cluster settings holds it, and a staging row refuses a change of the
// bucket, so the bucket does not change under an upload.
func (s *Store) stageUpload() (storeID string, cfg *apigen.ClusterSettings) {
	s.mu.Lock()
	defer s.mu.Unlock()
	storeID = newStoreID()
	InsertAssetStoreRow(s.DB.Queries(), storeID, "", 0, 0, 0)
	return storeID, s.Config()
}

// heldContent is the row of content the store holds with the hash. It
// starts the grace of the sweep again, under the lock the sweep holds, so
// the key an upload is answered with names a row until a write can name it.
func (s *Store) heldContent(sha string) (pq.AssetStore, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	existing, ok := GetAssetStoreRowBySha(s.DB.Queries(), sha)
	if ok {
		TouchAssetStoreRow(s.DB.Queries(), existing.ID)
	}
	return existing, ok
}

// OpenAsset resolves a pinned asset value to its byte stream. sizeBytes is
// returned alongside so raw HTTP routes can set Content-Length.
func (s *Store) OpenAsset(ctx context.Context, ref apigen.ValueRef) (sizeBytes int64, body io.ReadCloser, err error) {
	s.mu.Lock()
	defer s.mu.Unlock()

	r, ok := GetAssetValueJoined(s.DB.Queries(), ref)
	if !ok {
		return 0, nil, fmt.Errorf("asset %s not found", ref)
	}
	if r.Store.LocalStatus == 1 {
		body, err := os.Open(localPath(r.Store.ID))
		if err == nil {
			return r.Version.SizeBytes, body, nil
		}
		slog.WarnContext(ctx, fmt.Sprintf("local asset %s is unreadable", r.Store.ID), "err", err)
		SetAssetStoreLocalStatus(s.DB.Queries(), r.Store.ID, 0)
		s.RequestReconcile()
		if r.Store.RemoteStatus != 1 {
			return 0, nil, fmt.Errorf("read local asset: %w", err)
		}
	}
	if r.Store.RemoteStatus == 1 {
		body, err := s.openS3Asset(ctx, r.Store.ID)
		if err != nil {
			return 0, nil, err
		}
		return r.Version.SizeBytes, body, nil
	}
	return 0, nil, fmt.Errorf("asset %s content is unavailable", ref)
}

func (s *Store) openS3Asset(ctx context.Context, storeID string) (io.ReadCloser, error) {
	cfg := s.Config()
	client, bucket, err := s.s3Client(cfg)
	if err != nil {
		return nil, err
	}
	key := objectKey(s.Loader.MustLoadStringSetting(cfg.LargeAssets.S3Path), storeID)
	res, err := client.GetObject(ctx, &s3.GetObjectInput{Bucket: aws.String(bucket), Key: aws.String(key)})
	if err != nil {
		return nil, fmt.Errorf("read large asset from s3: %w", err)
	}
	return res.Body, nil
}

func (s *Store) s3Client(cfg *apigen.ClusterSettings) (*s3.Client, string, error) {
	separate := s.Loader.MustLoadBoolSetting(cfg.LargeAssets.UseSeparateS3)
	accessKeySetting := cfg.Backup.S3AccessKeyID
	secretRef := cfg.Backup.S3SecretAccessKey
	bucketSetting := cfg.Backup.S3Bucket
	regionSetting := cfg.Backup.S3Region
	endpointSetting := cfg.Backup.S3Endpoint
	if separate {
		accessKeySetting = cfg.LargeAssets.S3AccessKeyID
		secretRef = cfg.LargeAssets.S3SecretAccessKey
		bucketSetting = cfg.LargeAssets.S3Bucket
		regionSetting = cfg.LargeAssets.S3Region
		endpointSetting = cfg.LargeAssets.S3Endpoint
	}
	secretAccessKey, err := revealSecretRef(s.Secrets, secretRef)
	if err != nil {
		return nil, "", fmt.Errorf("reveal large asset S3 secret access key: %w", err)
	}
	accessKeyID := s.Loader.MustLoadStringSetting(accessKeySetting)
	bucket := s.Loader.MustLoadStringSetting(bucketSetting)
	region := s.Loader.MustLoadStringSetting(regionSetting)
	endpoint := s.Loader.MustLoadStringSetting(endpointSetting)
	if accessKeyID == "" || secretAccessKey == "" || bucket == "" || region == "" {
		return nil, "", fmt.Errorf("%w: access key ID, secret access key, bucket, and region are required", ErrLargeAssetS3Config)
	}
	client := s3util.NewClient(s3util.Config{AccessKeyID: accessKeyID, SecretAccessKey: secretAccessKey, Region: region, Endpoint: endpoint})
	return client, bucket, nil
}

func revealSecretRef(secrets secretStore, ref apigen.Maybe[apigen.SecretRef]) (string, error) {
	if !ref.Present || !ref.Value.Valid() {
		return "", nil
	}
	value, err := secrets.RevealByRef(ref.Value.Ref())
	if err != nil {
		return "", err
	}
	return string(value), nil
}

func secretRefOf(ref apigen.Maybe[apigen.SecretRef]) apigen.ValueRef {
	if !ref.Present {
		return apigen.ValueRef{}
	}
	return ref.Value.Ref()
}

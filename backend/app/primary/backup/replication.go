package backup

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
)

const (
	statusInterval = 2 * time.Second
	retryInterval  = time.Minute
	stopTimeout    = 20 * time.Second
)

type secretStore interface {
	MetaByRef(ref apigen.ValueRef) (secrets.Meta, bool)
	RevealByRef(ref apigen.ValueRef) ([]byte, error)
}

type statusPublisher interface {
	Publish(apigen.BackupStatus)
}

type assetStatusSource interface {
	AssetStorageStatus() (targetS3, keepLocal bool, pending int, err string)
}

// Replication is the backup of the write log as the Backup settings ask for
// it: a replicator that runs while the backup is enabled, with the bucket of
// the settings, and the status the browsers are sent.
type Replication struct {
	Source BlockSource
	// Format is the storage format of the log.
	Format  int
	WorkDir string
	// DBPath is the database file, whose size the status states.
	DBPath  string
	Config  *systemconfig.Service
	Secrets secretStore
	Status  statusPublisher
	Assets  assetStatusSource
}

// StartReplication follows the Backup settings until ctx ends. The channel
// it returns closes once the replicator has stopped.
func StartReplication(ctx context.Context, r Replication) <-chan struct{} {
	ctx = logu.AddTag(ctx, "Backup")
	done := make(chan struct{})
	replicator := NewS3BackupReplicator(r.Source, Options{Format: r.Format, WorkDir: r.WorkDir})
	filter := newBackupConfigFilter(r.Config, r.Secrets)
	sub := r.Config.SnapshotAndSubscribe(filter.Filter)
	filter.SetInitial(sub.InitialValue)
	go func() {
		defer close(done)
		defer sub.Unsubscribe()
		removeLitestreamState(ctx, r.DBPath)
		stop := func() {
			stopCtx, cancel := context.WithTimeout(context.WithoutCancel(ctx), stopTimeout)
			defer cancel()
			replicator.Stop(stopCtx)
		}
		settings := sub.InitialValue.Settings
		var enabled bool
		var startErr error
		var tried time.Time
		apply := func() {
			tried = time.Now()
			enabled, startErr = configured(r.Config, &settings), nil
			if !enabled {
				stop()
				return
			}
			var cfg Config
			if cfg, startErr = resolveConfig(r.Config, &settings, r.Secrets); startErr == nil {
				startErr = replicator.Start(ctx, cfg)
			}
			if startErr != nil {
				slog.ErrorContext(ctx, "backup replication did not start", "err", startErr)
				stop()
				return
			}
			slog.InfoContext(ctx, fmt.Sprintf("backup replication runs to bucket=%s path=%s", cfg.Bucket, cfg.Path))
		}
		publish := func() {
			status := statusOf(enabled, replicator.Status())
			if startErr != nil {
				status.Error = startErr.Error()
			}
			r.Status.Publish(withLocalStatus(status, r.DBPath, r.Assets))
		}
		apply()
		publish()
		ticker := time.NewTicker(statusInterval)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				stop()
				return
			case cfg, ok := <-sub.Ch:
				if !ok {
					stop()
					return
				}
				settings = cfg.Settings
				apply()
			case <-ticker.C:
				if startErr != nil && time.Since(tried) >= retryInterval {
					apply()
				}
			}
			publish()
		}
	}()
	return done
}

func statusOf(enabled bool, s Status) apigen.BackupStatus {
	out := apigen.BackupStatus{
		Configured:     enabled,
		Running:        s.Running,
		InSync:         s.Running && s.InSync,
		Format:         uint32(s.Format),
		LocalBlockSeq:  s.LocalBlockSeq,
		RemoteBlockSeq: s.RemoteBlockSeq,
		Files:          uint32(s.Files),
		Error:          s.Error,
	}
	for _, format := range s.OtherFormats {
		out.OtherFormats = append(out.OtherFormats, uint32(format))
	}
	if !s.LastSyncAt.IsZero() {
		out.LastSyncAt = apigen.TimeOf(s.LastSyncAt)
	}
	if !s.LastCompactionAt.IsZero() {
		out.LastCompactionAt = apigen.TimeOf(s.LastCompactionAt)
	}
	return out
}

func withLocalStatus(status apigen.BackupStatus, dbPath string, assets assetStatusSource) apigen.BackupStatus {
	status.DbSizeBytes = fileSize(dbPath) + fileSize(dbPath+"-wal")
	if assets == nil {
		return status
	}
	targetS3, keepLocal, pending, assetErr := assets.AssetStorageStatus()
	status.AssetTargetS3 = targetS3
	status.AssetKeepLocal = keepLocal
	status.AssetPending = uint32(pending)
	status.AssetError = assetErr
	return status
}

func fileSize(path string) uint64 {
	info, err := os.Stat(path)
	if err != nil {
		return 0
	}
	return uint64(info.Size())
}

type backupConfigFilter struct {
	mu      sync.Mutex
	last    backupConfigSignal
	seen    bool
	loader  systemconfig.Loader
	secrets secretStore
}

type backupConfigSignal struct {
	Enabled         bool
	AccessKeyID     string
	Secret          apigen.ValueRef
	SecretUpdatedAt time.Time
	Bucket          string
	Path            string
	Region          string
	Endpoint        string
}

func newBackupConfigFilter(loader systemconfig.Loader, secretSource secretStore) *backupConfigFilter {
	return &backupConfigFilter{loader: loader, secrets: secretSource}
}

func (f *backupConfigFilter) Filter(prev, cfg apigen.SystemConfig) bool {
	f.mu.Lock()
	defer f.mu.Unlock()
	next := backupConfigSignalFromDynamic(f.loader, &cfg.Settings, f.secrets)
	if f.seen && f.last == next {
		return false
	}
	f.last = next
	f.seen = true
	return true
}

func (f *backupConfigFilter) SetInitial(cfg apigen.SystemConfig) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.last = backupConfigSignalFromDynamic(f.loader, &cfg.Settings, f.secrets)
	f.seen = true
}

func backupConfigSignalFromDynamic(loader systemconfig.Loader, cfg *apigen.ClusterSettings, secretSource secretStore) backupConfigSignal {
	signal := backupConfigSignal{Enabled: configured(loader, cfg)}
	if !signal.Enabled {
		return signal
	}
	signal.AccessKeyID = loader.MustLoadStringSetting(cfg.Backup.S3AccessKeyID)
	if secretRef := cfg.Backup.S3SecretAccessKey; secretRef.Present {
		signal.Secret = secretRef.Value.Ref()
	}
	if secretSource != nil && signal.Secret.Valid() {
		if meta, ok := secretSource.MetaByRef(signal.Secret); ok {
			signal.SecretUpdatedAt = meta.CreatedAt
		}
	}
	signal.Bucket = loader.MustLoadStringSetting(cfg.Backup.S3Bucket)
	signal.Path = loader.MustLoadStringSetting(cfg.Backup.S3Path)
	signal.Region = loader.MustLoadStringSetting(cfg.Backup.S3Region)
	signal.Endpoint = loader.MustLoadStringSetting(cfg.Backup.S3Endpoint)
	return signal
}

func configured(loader systemconfig.Loader, cfg *apigen.ClusterSettings) bool {
	return loader.MustLoadBoolSetting(cfg.Backup.Enabled)
}

func resolveConfig(loader systemconfig.Loader, cfg *apigen.ClusterSettings, secretSource secretStore) (Config, error) {
	secretAccessKey, err := revealSecretRef(secretSource, cfg.Backup.S3SecretAccessKey)
	if err != nil {
		return Config{}, fmt.Errorf("reveal backup S3 secret access key: %w", err)
	}
	return Config{
		AccessKeyID:     loader.MustLoadStringSetting(cfg.Backup.S3AccessKeyID),
		SecretAccessKey: secretAccessKey,
		Bucket:          loader.MustLoadStringSetting(cfg.Backup.S3Bucket),
		Path:            loader.MustLoadStringSetting(cfg.Backup.S3Path),
		Region:          loader.MustLoadStringSetting(cfg.Backup.S3Region),
		Endpoint:        loader.MustLoadStringSetting(cfg.Backup.S3Endpoint),
	}, nil
}

func revealSecretRef(secretSource secretStore, ref apigen.Maybe[apigen.SecretRef]) (string, error) {
	if secretSource == nil || !ref.Present || !ref.Value.Valid() {
		return "", nil
	}
	value, err := secretSource.RevealByRef(ref.Value.Ref())
	if err != nil {
		return "", err
	}
	return string(value), nil
}

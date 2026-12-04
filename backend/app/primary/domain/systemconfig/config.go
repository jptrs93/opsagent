package systemconfig

import (
	"database/sql"
	"errors"
	"fmt"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"strconv"
	"strings"
	"sync"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/goutil/pubsubu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type Service struct {
	Storage                *state.Engine
	Subs                   *pubsubu.PubSub[apigen.SystemConfig]
	AssetOperationMu       sync.Locker
	ValidateSettingsUpdate func(current, next apigen.ClusterSettings) error
	mu                     sync.Mutex
	versionID              int64
	targetWake             chan struct{}
}

type Loader interface {
	MustLoadStringSetting(v apigen.StringSetting) string
	MustLoadBoolSetting(v apigen.BoolSetting) bool
}

type Initial struct {
	WebHTTPEnabled    bool
	WebHTTPListen     string
	WebHTTPSEnabled   bool
	WebHTTPSListen    string
	WebTLSSelfManaged bool
	AcmeHosts         []string
	AcmeEmail         string
	ClusterListen     string
	EnrollmentListen  string
	// RequirePasskey turns password sign-in off so only passkeys open a
	// session. Off by default.
	RequirePasskey bool
}

func DefaultInitial() Initial {
	return Initial{
		WebHTTPListen:    ":8080",
		WebHTTPSEnabled:  true,
		WebHTTPSListen:   ":443",
		AcmeHosts:        []string{"opendeploy.example.com"},
		ClusterListen:    ":9443",
		EnrollmentListen: ":9444",
	}
}

// StringLiteral and BoolLiteral are settings holding a literal value;
// StringPlainValueRef and BoolPlainValueRef are settings resolved through a plain value.
func StringLiteral(v string) apigen.StringSetting {
	return apigen.StringSetting{Value: apigen.StringSettingValue{Value: apigen.StringSettingValueValueOneof{Literal: &v}}}
}

func BoolLiteral(v bool) apigen.BoolSetting {
	return apigen.BoolSetting{Value: apigen.BoolSettingValue{Value: apigen.BoolSettingValueValueOneof{Literal: &v}}}
}

func StringPlainValueRef(ref apigen.PlainValueRef) apigen.StringSetting {
	return apigen.StringSetting{Value: apigen.StringSettingValue{Value: apigen.StringSettingValueValueOneof{PlainValueRef: &ref}}}
}

func BoolPlainValueRef(ref apigen.PlainValueRef) apigen.BoolSetting {
	return apigen.BoolSetting{Value: apigen.BoolSettingValue{Value: apigen.BoolSettingValueValueOneof{PlainValueRef: &ref}}}
}

func DefaultSettings(initial Initial) *apigen.ClusterSettings {
	return &apigen.ClusterSettings{
		HttpWeb: apigen.HttpWebSettings{
			Enabled: BoolLiteral(initial.WebHTTPEnabled),
			Listen:  StringLiteral(initial.WebHTTPListen),
		},
		HttpsWeb: apigen.HttpsWebSettings{
			Enabled:        BoolLiteral(initial.WebHTTPSEnabled),
			Listen:         StringLiteral(initial.WebHTTPSListen),
			TlsSelfManaged: BoolLiteral(initial.WebTLSSelfManaged),
			AcmeHosts:      StringLiteral(strings.Join(initial.AcmeHosts, ",")),
			AcmeEmail:      StringLiteral(initial.AcmeEmail),
		},
		Cluster: apigen.ClusterListenSettings{
			Listen:           StringLiteral(initial.ClusterListen),
			EnrollmentListen: StringLiteral(initial.EnrollmentListen),
		},
		Backup: apigen.BackupSettings{
			Enabled:       BoolLiteral(false),
			S3AccessKeyID: StringLiteral(""),
			S3Bucket:      StringLiteral(""),
			S3Path:        StringLiteral("opendeploy/primary"),
			S3Region:      StringLiteral("us-east-1"),
			S3Endpoint:    StringLiteral(""),
		},
		LargeAssets: apigen.LargeAssetsSettings{
			UseSeparateS3: BoolLiteral(false),
			S3AccessKeyID: StringLiteral(""),
			S3Bucket:      StringLiteral(""),
			S3Path:        StringLiteral("opendeploy/assets"),
			S3Region:      StringLiteral("us-east-1"),
			S3Endpoint:    StringLiteral(""),
			KeepLocalCopy: BoolLiteral(false),
		},
		Auth: apigen.AuthSettings{
			PasswordLoginEnabled: BoolLiteral(false),
			RequirePasskey:       BoolLiteral(initial.RequirePasskey),
		},
		Archive: apigen.ArchiveSettings{
			Enabled: BoolLiteral(false),
			S3Path:  StringLiteral(apigen.DefaultArchiveS3Path),
		},
	}
}

func NormalizeSettings(settings apigen.ClusterSettings) apigen.ClusterSettings {
	apigen.FillClusterSettingDefaults(&settings)
	return settings
}

func normalizeConfig(cfg apigen.SystemConfig) apigen.SystemConfig {
	cfg.Settings = NormalizeSettings(cfg.Settings)
	return cfg
}

func Default(initial Initial) *apigen.SystemConfig {
	return &apigen.SystemConfig{
		ID:       uint32(pq.SystemConfigEntityID),
		Settings: *DefaultSettings(initial),
	}
}

func NewService(store *state.Engine) (*Service, error) {
	s := &Service{
		Storage:    store,
		Subs:       &pubsubu.PubSub[apigen.SystemConfig]{},
		targetWake: make(chan struct{}, 1),
	}
	cfg, row, err := s.loadConfig()
	if err != nil {
		return nil, err
	}
	if _, err := network.ParsePrefix(cfg.NetworkUlaPrefix); err != nil {
		return nil, fmt.Errorf("stored network ULA prefix is invalid: %w", err)
	}
	s.versionID = row.Meta.BlockSeq()
	s.Subs.Notify(cfg)
	return s, nil
}

// InitializeService persists the first primary config. Normal primary startup
// uses NewService and therefore never invents missing cluster configuration.
func InitializeService(store *state.Engine, cfg apigen.SystemConfig) (*Service, error) {
	if _, err := LatestRevision(store.Queries()); err == nil {
		return nil, fmt.Errorf("primary config is already initialized")
	} else if !errors.Is(err, sql.ErrNoRows) {
		return nil, fmt.Errorf("checking existing primary config: %w", err)
	}
	if len(cfg.NetworkUlaPrefix) == 0 {
		cfg.NetworkUlaPrefix = network.GeneratePrefix().Bytes()
	}
	if _, err := network.ParsePrefix(cfg.NetworkUlaPrefix); err != nil {
		return nil, fmt.Errorf("initial network ULA prefix is invalid: %w", err)
	}
	if _, err := AppendRevision(store, store.Self(), cfg.Encode(), nil); err != nil {
		return nil, fmt.Errorf("persisting initial primary config: %w", err)
	}
	return NewService(store)
}

// NetworkPrefix returns the cluster's ULA /48 prefix.
func (s *Service) NetworkPrefix() network.Prefix {
	p, err := network.ParsePrefix(s.Snapshot().NetworkUlaPrefix)
	if err != nil {
		panic(fmt.Sprintf("stored network ULA prefix is invalid: %v", err))
	}
	return p
}

func (s *Service) SnapshotAndSubscribe(filter func(a, b apigen.SystemConfig) bool) *pubsubu.Sub[apigen.SystemConfig] {
	return s.Subs.Subscribe(filter)
}

func (s *Service) Snapshot() apigen.SystemConfig {
	return s.Subs.Value()
}

func (s *Service) loadConfig() (apigen.SystemConfig, pq.SystemConfigRevision, error) {
	var res apigen.SystemConfig
	r, err := LatestRevision(s.Storage.Queries())
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return res, pq.SystemConfigRevision{}, fmt.Errorf("primary config is not initialized")
		} else {
			return res, pq.SystemConfigRevision{}, fmt.Errorf("LatestRevision: %w", err)
		}
	}
	cfg, err := apigen.DecodeSystemConfig(r.ConfigBlob)
	if err != nil {
		return res, pq.SystemConfigRevision{}, fmt.Errorf("DecodeConfig: %w", err)
	}
	return normalizeConfig(*cfg), r, nil
}

// CheckSettingsChange is the rules on a change of the cluster settings that
// read beside the state: the asset store refuses a change of the large asset
// storage while content is held remotely, and the storage of both settings
// loads.
func (s *Service) CheckSettingsChange(current, next apigen.ClusterSettings) error {
	if s.ValidateSettingsUpdate != nil {
		if err := s.ValidateSettingsUpdate(current, next); err != nil {
			return err
		}
	}
	if _, err := s.largeAssetStorageTarget(current); err != nil {
		return fmt.Errorf("load current large asset storage settings: %w", err)
	}
	if _, err := s.largeAssetStorageTarget(next); err != nil {
		return fmt.Errorf("load new large asset storage settings: %w", err)
	}
	return nil
}

// LockAssetOperations holds the asset operation lock across a write of the
// cluster settings, so that no upload lands between the rule on the change
// of the large asset storage and the write. It orders ahead of the engine's
// lock.
func (s *Service) LockAssetOperations() (unlock func()) {
	if s.AssetOperationMu == nil {
		return func() {}
	}
	s.AssetOperationMu.Lock()
	return s.AssetOperationMu.Unlock
}

// Reload reads the cluster settings the engine holds once a write changed
// them, and tells the subscribers.
func (s *Service) Reload() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	before := s.Snapshot()
	cfg, row, err := s.loadConfig()
	if err != nil {
		return err
	}
	if row.Meta.BlockSeq() == s.versionID {
		return nil
	}
	oldTarget, oldErr := s.largeAssetStorageTarget(before.Settings)
	newTarget, newErr := s.largeAssetStorageTarget(cfg.Settings)
	s.versionID = row.Meta.BlockSeq()
	s.Subs.Notify(cfg)
	if oldErr != nil || newErr != nil || oldTarget != newTarget {
		select {
		case s.targetWake <- struct{}{}:
		default:
		}
	}
	return nil
}

func (s *Service) saveAndNotifyLocked(cfg apigen.SystemConfig, author apigen.Author) error {
	cfg = normalizeConfig(cfg)
	versionID, err := AppendRevision(s.Storage, author, cfg.Encode(), nil)
	if err != nil {
		return fmt.Errorf("AppendRevision: %w", err)
	}
	s.versionID = versionID
	s.Subs.Notify(cfg)
	return nil
}

func (s *Service) VersionID() int64 {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.versionID
}

func (s *Service) AssetTargetWake() <-chan struct{} {
	return s.targetWake
}

func (s *Service) UpdateSettingsInternal(settings apigen.ClusterSettings) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	cfg := s.Snapshot()
	cfg.Settings = NormalizeSettings(settings)
	return s.saveAndNotifyLocked(cfg, s.Storage.Self())
}

func (s *Service) MustLoadStringSetting(v apigen.StringSetting) string {
	return erru.Must(s.LoadStringSetting(v))
}

func (s *Service) MustLoadBoolSetting(v apigen.BoolSetting) bool {
	return erru.Must(s.LoadBoolSetting(v))
}

func (s *Service) LoadStringSetting(v apigen.StringSetting) (string, error) {
	ref := v.Value.Value.PlainValueRef
	if ref == nil || !ref.Valid() {
		if literal := v.Value.Value.Literal; literal != nil {
			return *literal, nil
		}
		return "", nil
	}
	if s == nil || s.Storage == nil {
		return "", fmt.Errorf("config storage is not configured")
	}
	version, ok := values.GetPlainValueVersion(s.Storage.Queries(), ref.Ref())
	if !ok {
		return "", fmt.Errorf("plain value ref %s was not found", ref.Ref())
	}
	return version.Value, nil
}

func (s *Service) LoadBoolSetting(v apigen.BoolSetting) (bool, error) {
	ref := v.Value.Value.PlainValueRef
	if ref == nil || !ref.Valid() {
		if literal := v.Value.Value.Literal; literal != nil {
			return *literal, nil
		}
		return false, nil
	}
	value, err := s.LoadStringSetting(StringPlainValueRef(*ref))
	if err != nil {
		return false, err
	}
	parsed, err := strconv.ParseBool(strings.TrimSpace(value))
	if err != nil {
		return false, fmt.Errorf("plain value ref %s must resolve to true or false", ref.Ref())
	}
	return parsed, nil
}

func optionalString(v string) apigen.Maybe[string] {
	if v == "" {
		return apigen.Maybe[string]{}
	}
	return apigen.Some(v)
}

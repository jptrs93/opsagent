package systemconfig

import (
	"context"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/clustersettings"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// writeSettings writes the settings as a write of the cluster settings
// does, and has the service read them again.
func writeSettings(s *Service, settings apigen.ClusterSettings) error {
	cfg := s.Snapshot()
	cfg.Settings = clustersettings.NormalizeSettings(settings)
	if _, err := AppendRevision(s.Storage, s.Storage.Self(), cfg.Encode(), nil); err != nil {
		return err
	}
	return s.Reload()
}

func TestConfigSubscriptionDeliversPersistedRevisions(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	initial := DefaultInitial()
	service, err := InitializeService(statetest.Open(dbPath), *Default(initial))
	if err != nil {
		t.Fatalf("InitializeService: %v", err)
	}
	persisted := func() (pq.SystemConfigRevision, apigen.SystemConfig) {
		t.Helper()
		row, err := LatestRevision(service.Storage.Queries())
		if err != nil {
			t.Fatalf("LatestRevision: %v", err)
		}
		return row, normalizeConfig(*erru.Must(apigen.DecodeSystemConfig(row.ConfigBlob)))
	}

	sub := service.SnapshotAndSubscribe(nil)
	defer sub.Unsubscribe()
	if !sub.InitialValueValid {
		t.Fatal("initial config is missing")
	}
	initialRow, stored := persisted()
	if service.VersionID() != initialRow.Meta.BlockSeq() || initialRow.Meta.Acceptance.Time == 0 {
		t.Fatalf("version id = %d, want revision %d with a timestamp", service.VersionID(), initialRow.Meta.BlockSeq())
	}
	if !reflect.DeepEqual(sub.InitialValue, stored) {
		t.Fatalf("initial config = %+v, want the persisted revision %+v", sub.InitialValue, stored)
	}

	changed := service.Snapshot().Settings
	changed.HttpsWeb.AcmeEmail = StringLiteral("changed@example.com")
	if err := writeSettings(service, changed); err != nil {
		t.Fatalf("UpdateSettings: %v", err)
	}
	select {
	case got := <-sub.Ch:
		row, stored := persisted()
		if row.Meta.BlockSeq() == initialRow.Meta.BlockSeq() || service.VersionID() != row.Meta.BlockSeq() {
			t.Fatalf("version id = %d, want the new revision %d after %d", service.VersionID(), row.Meta.BlockSeq(), initialRow.Meta.BlockSeq())
		}
		if service.MustLoadStringSetting(got.Settings.HttpsWeb.AcmeEmail) != "changed@example.com" || !reflect.DeepEqual(got, stored) {
			t.Fatalf("update = %+v, want the persisted revision %+v", got, stored)
		}
	case <-time.After(time.Second):
		t.Fatal("timed out waiting for config update")
	}
}

func TestNewServiceRejectsUninitializedConfig(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	if _, err := NewService(store); err == nil || !strings.Contains(err.Error(), "not initialized") {
		t.Fatalf("NewService error = %v, want not initialized", err)
	}
}

func TestSecretConfigReferencesExistingSecret(t *testing.T) {
	dir := t.TempDir()
	dbPath := filepath.Join(dir, "primary.db")
	store := statetest.Open(dbPath)
	secretMgr, err := secrets.Initialize(dir, store)
	if err != nil {
		t.Fatalf("secrets.Open: %v", err)
	}
	secretMeta, err := secretMgr.Create("opendeploy.config.github_token", []byte("ghp_test"), store.Self(), 0, 0)
	if err != nil {
		t.Fatalf("Set secret: %v", err)
	}
	service, err := InitializeService(store, *Default(DefaultInitial()))
	if err != nil {
		t.Fatalf("NewService: %v", err)
	}

	settings := DefaultSettings(DefaultInitial())
	settings.Repo.GithubToken = apigen.Some(secretMeta.Ref().Secret())
	if err := writeSettings(service, *settings); err != nil {
		t.Fatalf("UpdateSettings: %v", err)
	}

	cfg := service.Snapshot()
	if !cfg.Settings.Repo.GithubToken.Present || cfg.Settings.Repo.GithubToken.Value.Ref() != secretMeta.Ref() {
		t.Fatalf("GithubTokenSecretRef = %v, want %v", cfg.Settings.Repo.GithubToken, secretMeta.Ref())
	}
}

func TestBackupEnabledDefaultsFalseAndCanBeEnabled(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	service, err := InitializeService(store, *Default(DefaultInitial()))
	if err != nil {
		t.Fatalf("NewService: %v", err)
	}

	if service.MustLoadBoolSetting(service.Snapshot().Settings.Backup.Enabled) {
		t.Fatal("BackupEnabled default = true, want false")
	}
	if service.MustLoadBoolSetting(service.Snapshot().Settings.LargeAssets.UseSeparateS3) {
		t.Fatal("LargeAssets.UseSeparateS3 default = true, want false")
	}
	settings := DefaultSettings(DefaultInitial())
	settings.Backup.Enabled = BoolLiteral(true)
	if err := writeSettings(service, *settings); err != nil {
		t.Fatalf("UpdateSettings BackupEnabled: %v", err)
	}
	if !service.MustLoadBoolSetting(service.Snapshot().Settings.Backup.Enabled) {
		t.Fatal("BackupEnabled after update = false, want true")
	}
	select {
	case <-service.AssetTargetWake():
	default:
		t.Fatal("BackupEnabled update did not wake the asset reconciler")
	}
	if err := writeSettings(service, service.Snapshot().Settings); err != nil {
		t.Fatalf("UpdateSettings with the same target: %v", err)
	}
	select {
	case <-service.AssetTargetWake():
		t.Fatal("a save that keeps the storage target woke the asset reconciler")
	default:
	}
}

func TestStoredSettingsPreservePlainValueRefWithoutResolution(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	service, err := InitializeService(store, *Default(DefaultInitial()))
	if err != nil {
		t.Fatalf("NewService: %v", err)
	}
	userCfgMeta := &pq.PlainValueEvent{ValueVersion: 1, Value: apigen.PlainValue{Fs: apigen.PlainValueFs{Key: "shared.cluster.listen"}, SpaceID: nodes.DefaultSpaceID, Value: ":9555"}}
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		id, err := q.NextEntityID(context.Background(), apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
		if err != nil {
			return err
		}
		userCfgMeta.PlainValueID, userCfgMeta.Value.ID = id, id
		userCfgMeta.Meta = b.Apply(context.Background(), pq.PlainValueMutation(pq.Create, id, userCfgMeta.Value))[0].Metadata
		return nil
	}); err != nil {
		t.Fatalf("create the plain value: %v", err)
	}
	userCfg := statetest.ValueVersions(store, userCfgMeta)[0]

	settings := DefaultSettings(DefaultInitial())
	settings.Cluster.Listen = StringPlainValueRef(userCfg.Ref.PlainValue())
	if err := writeSettings(service, *settings); err != nil {
		t.Fatalf("UpdateSettings: %v", err)
	}

	cfg := service.Snapshot()
	if cfg.Settings.Cluster.Listen.Value.Value.Literal != nil {
		t.Fatalf("ClusterListen value = %q, want no stored literal", *cfg.Settings.Cluster.Listen.Value.Value.Literal)
	}
	if ref := cfg.Settings.Cluster.Listen.Value.Value.PlainValueRef; ref == nil || ref.Ref() != userCfg.Ref {
		t.Fatalf("Cluster.Listen config ref = %v, want %v", ref, userCfg.Ref)
	}
}

func TestWebUIDefaultsPreserveExistingHTTPSInstall(t *testing.T) {
	service, err := InitializeService(statetest.Open(filepath.Join(t.TempDir(), "primary.db")), *Default(DefaultInitial()))
	if err != nil {
		t.Fatalf("NewService: %v", err)
	}
	cfg := service.Snapshot()

	if !service.MustLoadBoolSetting(cfg.Settings.HttpsWeb.Enabled) {
		t.Fatal("WebHTTPSEnabled default = false, want true")
	}
	if got := service.MustLoadStringSetting(cfg.Settings.HttpsWeb.Listen); got != ":443" {
		t.Fatalf("WebHTTPSListen default = %q, want :443", got)
	}
	if service.MustLoadBoolSetting(cfg.Settings.HttpWeb.Enabled) {
		t.Fatal("WebHTTPEnabled default = true, want false")
	}
	if got := service.MustLoadStringSetting(cfg.Settings.HttpWeb.Listen); got != ":8080" {
		t.Fatalf("WebHTTPListen default = %q, want :8080", got)
	}
}

func TestKeepLocalCopyTogglesWakeTheReconcilerOnlyWhileBackupEnabled(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	service, err := InitializeService(store, *Default(DefaultInitial()))
	if err != nil {
		t.Fatalf("InitializeService: %v", err)
	}
	if service.MustLoadBoolSetting(service.Snapshot().Settings.LargeAssets.KeepLocalCopy) {
		t.Fatal("LargeAssets.KeepLocalCopy default = true, want false")
	}
	woke := func() bool {
		select {
		case <-service.AssetTargetWake():
			return true
		default:
			return false
		}
	}

	settings := DefaultSettings(DefaultInitial())
	settings.LargeAssets.KeepLocalCopy = BoolLiteral(true)
	if err := writeSettings(service, *settings); err != nil {
		t.Fatalf("UpdateSettings keep local while backup disabled: %v", err)
	}
	if woke() {
		t.Fatal("keep local toggle while backup is disabled woke the reconciler")
	}

	settings.Backup.Enabled = BoolLiteral(true)
	if err := writeSettings(service, *settings); err != nil {
		t.Fatalf("UpdateSettings enable backup: %v", err)
	}
	if !woke() {
		t.Fatal("enabling backup did not wake the reconciler")
	}

	settings.LargeAssets.KeepLocalCopy = BoolLiteral(false)
	if err := writeSettings(service, *settings); err != nil {
		t.Fatalf("UpdateSettings clear keep local while backup enabled: %v", err)
	}
	if !woke() {
		t.Fatal("keep local toggle while backup is enabled did not wake the reconciler")
	}
}

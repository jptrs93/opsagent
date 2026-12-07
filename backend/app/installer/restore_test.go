package installer

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primarybootstrap"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq/pqtest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
	"github.com/jptrs93/opsagent/backend/util/stringu"
)

func TestApplyRestoredSystemConfigOverrides(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	service, err := systemconfig.InitializeService(store, *systemconfig.Default(systemconfig.DefaultInitial()))
	if err != nil {
		t.Fatalf("NewService: %v", err)
	}
	settings := systemconfig.DefaultSettings(systemconfig.DefaultInitial())
	settings.HttpWeb.Listen = systemconfig.StringLiteral("10.0.0.1:443")
	if updateErr := service.UpdateSettingsInternal(*settings); updateErr != nil {
		t.Fatalf("seed web listen: %v", updateErr)
	}
	if closeErr := store.Close(); closeErr != nil {
		t.Fatalf("close seed store: %v", closeErr)
	}
	if err := primarybootstrap.AdoptPrimaryNode(filepath.Dir(dbPath)); err != nil {
		t.Fatal(err)
	}

	httpOnly := true
	webListen := ":8443"
	clusterListen := ":9443"
	acmeHostList := "new.example.com"
	err = applyRestoredSystemConfigOverrides(dbPath, installOptions{
		httpOnly:      &httpOnly,
		webListen:     &webListen,
		clusterListen: &clusterListen,
		webHosts:      &acmeHostList,
	})
	if err != nil {
		t.Fatalf("apply overrides: %v", err)
	}

	store = statetest.Open(dbPath)
	defer store.Close()
	service, err = systemconfig.NewService(store)
	if err != nil {
		t.Fatalf("NewService reopen: %v", err)
	}
	cfg := service.Snapshot()
	if got := service.MustLoadStringSetting(cfg.Settings.HttpWeb.Listen); got != ":8443" {
		t.Fatalf("WebHTTP.Listen = %q, want :8443", got)
	}
	if !service.MustLoadBoolSetting(cfg.Settings.HttpWeb.Enabled) {
		t.Fatal("WebHTTP.Enabled = false, want true")
	}
	if service.MustLoadBoolSetting(cfg.Settings.HttpsWeb.Enabled) {
		t.Fatal("WebHTTPS.Enabled = true, want false")
	}
	if got := service.MustLoadStringSetting(cfg.Settings.Cluster.Listen); got != ":9443" {
		t.Fatalf("ClusterListen = %q, want :9443", got)
	}
	if got := stringu.ParseStringList(service.MustLoadStringSetting(cfg.Settings.HttpsWeb.AcmeHosts)); len(got) != 1 || got[0] != "new.example.com" {
		t.Fatalf("AcmeHosts = %#v, want [new.example.com]", got)
	}
}

func TestInvalidateRestoredPrimaryRuntimeState(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	if err := primarybootstrap.AdoptPrimaryNode(filepath.Dir(dbPath)); err != nil {
		t.Fatal(err)
	}
	if err := invalidateRestoredPrimaryRuntimeState(dbPath); err != nil {
		t.Fatal(err)
	}
}

func TestRestoreFlagsNameADirectoryAndWhereTheRootKeyIsRead(t *testing.T) {
	dir := t.TempDir()
	_, opts, err := parseInstallPrimary([]string{"--restore-blocks", dir})
	if err != nil || opts.restore == nil || opts.restore.BlocksDir != dir || !opts.restore.RootKey.interactive() {
		t.Fatalf("--restore-blocks alone: %+v, %v", opts.restore, err)
	}
	keyFile := filepath.Join(dir, "root.key")
	if err := os.WriteFile(keyFile, []byte("  the-root-key\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	_, opts, err = parseInstallPrimary([]string{"--restore-blocks", dir, "--root-key-file", keyFile})
	if err != nil || opts.restore.RootKey.interactive() {
		t.Fatalf("--root-key-file: %+v, %v", opts.restore, err)
	}
	if key, err := opts.restore.RootKey.read(); err != nil || key != "the-root-key" {
		t.Fatalf("the key of the file is read as %q, %v", key, err)
	}
	if err := os.WriteFile(keyFile, []byte("\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := opts.restore.RootKey.read(); err == nil {
		t.Fatal("a file with no key was read as a root key")
	}
	if _, _, err := parseInstallPrimary([]string{"--root-key-file", keyFile}); err == nil {
		t.Fatal("--root-key-file was accepted without --restore-blocks")
	}
	if _, opts, err := parseInstallPrimary(nil); err != nil || opts.restore != nil {
		t.Fatalf("an install with no restore flag restores: %+v, %v", opts.restore, err)
	}
}

// A restore builds the primary of a new machine from a local copy of the
// backup path and the root key in a file: the database, machine.id and a new
// machine key. A key that is not the root key is refused.
func TestARestoreFromBlockFilesAndTheRootKeyMakesAPrimary(t *testing.T) {
	ctx := context.Background()
	source := t.TempDir()
	made, err := (primarybootstrap.Service{DataDir: source}).Initialize(ctx, primarybootstrap.Options{Initial: systemconfig.DefaultInitial(), Architecture: pqtest.Architecture, Capacity: pqtest.Capacity(), Release: pqtest.Release()})
	if err != nil {
		t.Fatal(err)
	}
	blocks, last := copyBlocks(t, source)
	keyFile := filepath.Join(t.TempDir(), "root.key")
	restoreInto := func(key string) (string, error) {
		t.Helper()
		if err := os.WriteFile(keyFile, []byte(key+"\n"), 0o600); err != nil {
			t.Fatal(err)
		}
		dir := t.TempDir()
		return dir, restorePrimaryBackup(dir, restoreOptions{BlocksDir: blocks, RootKey: rootKeySource{file: keyFile}}, installOptions{role: "primary"})
	}
	if _, err := restoreInto(made.RootKey + "A"); !errors.Is(err, secrets.ErrInvalidRootKey) {
		t.Fatalf("a restore with a key that is not the root key: %v", err)
	}
	dir, err := restoreInto(made.RootKey)
	if err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"primary.db", "machine.id", "machine.key"} {
		if _, err := os.Stat(filepath.Join(dir, name)); err != nil {
			t.Fatalf("the restored data directory holds no %s: %v", name, err)
		}
	}
	if err := (primarybootstrap.Service{DataDir: dir}).Validate(ctx); err != nil {
		t.Fatalf("the restored primary does not start unlocked: %v", err)
	}
	restored := pq.Open(filepath.Join(dir, "primary.db"))
	defer restored.Close()
	if got, err := restored.LastBlockSeq(ctx); err != nil || got < last {
		t.Fatalf("the restored log ends at block %d, before block %d of the copy, %v", got, last, err)
	}
	if _, err := restoreInto(made.RootKey); err != nil {
		t.Fatal(err)
	}
	empty := restoreOptions{BlocksDir: filepath.Join(blocks, "absent"), RootKey: rootKeySource{file: keyFile}}
	if err := restorePrimaryBackup(t.TempDir(), empty, installOptions{role: "primary"}); err == nil || !strings.Contains(err.Error(), "is not a directory") {
		t.Fatalf("a restore from a directory that does not exist: %v", err)
	}
}

func copyBlocks(t *testing.T, source string) (string, int64) {
	t.Helper()
	ctx := context.Background()
	blocks := filepath.Join(t.TempDir(), "copy")
	formatDir := filepath.Join(blocks, fmt.Sprintf("format%d", pq.DataModelFormatVersion))
	if err := os.MkdirAll(formatDir, 0o755); err != nil {
		t.Fatal(err)
	}
	q := pq.Open(filepath.Join(source, "primary.db"))
	last, err := q.LastBlockSeq(ctx)
	if err != nil {
		t.Fatal(err)
	}
	var file bytes.Buffer
	if _, err := q.WriteBlocks(ctx, &file, 1, last, 0); err != nil {
		t.Fatal(err)
	}
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(formatDir, fmt.Sprintf("blocks_%012d_%012d.bin", 1, last)), file.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
	return blocks, last
}

func TestARestoreRefusesARevokedRootKeyAndWritesAsTheOneItTakes(t *testing.T) {
	ctx := context.Background()
	source := t.TempDir()
	made, err := (primarybootstrap.Service{DataDir: source}).Initialize(ctx, primarybootstrap.Options{Initial: systemconfig.DefaultInitial(), Architecture: pqtest.Architecture, Capacity: pqtest.Capacity(), Release: pqtest.Release()})
	if err != nil {
		t.Fatal(err)
	}
	machineID, err := primarybootstrap.MachineID(source)
	if err != nil {
		t.Fatal(err)
	}
	store := state.Open(filepath.Join(source, "primary.db"), machineID)
	mgr, err := secrets.Open(source, store)
	if err != nil {
		t.Fatal(err)
	}
	rotated, err := mgr.RotateRootKey(store.Self())
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	blocks, _ := copyBlocks(t, source)
	keyFile := filepath.Join(t.TempDir(), "root.key")
	restoreInto := func(key string) (string, error) {
		t.Helper()
		if err := os.WriteFile(keyFile, []byte(key+"\n"), 0o600); err != nil {
			t.Fatal(err)
		}
		dir := t.TempDir()
		return dir, restorePrimaryBackup(dir, restoreOptions{BlocksDir: blocks, RootKey: rootKeySource{file: keyFile}}, installOptions{role: "primary"})
	}
	if _, err := restoreInto(made.RootKey); !errors.Is(err, secrets.ErrInvalidRootKey) {
		t.Fatalf("a restore with a revoked root key: %v", err)
	}
	dir, err := restoreInto(rotated)
	if err != nil {
		t.Fatal(err)
	}
	restored := pq.Open(filepath.Join(dir, "primary.db"))
	defer restored.Close()
	slots, err := restored.ListSecretKeyslots(ctx)
	if err != nil || len(slots) != 1 {
		t.Fatalf("the restored keyslots are %+v, %v, want one", slots, err)
	}
	md, err := restored.MetadataOf(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, slots[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	if a := md.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_ROOT_KEY || a.Author != 2 {
		t.Fatalf("the machine keyslot of the restored primary is authored by %+v, want root key 2", a)
	}
}

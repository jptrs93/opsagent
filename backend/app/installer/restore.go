package installer

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strconv"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/backup"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primarybootstrap"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

const (
	primaryConfigWebListen         = "WEB_LISTEN"
	primaryConfigWebHTTPOnly       = "WEB_HTTP_ONLY"
	primaryConfigRequirePasskey    = "REQUIRE_PASSKEY"
	primaryConfigWebTLSSelfManaged = "WEB_TLS_SELF_MANAGED"
	primaryConfigWebTLSCertPEM     = "WEB_TLS_CERT_PEM"
	primaryConfigClusterListen     = "CLUSTER_LISTEN"
	primaryConfigEnrollmentListen  = "ENROLLMENT_LISTEN"
	primaryConfigAcmeHosts         = "ACME_HOSTS"
)

// restoreOptions is a restore of the primary from a local copy of its
// backup path. BlocksDir holds the directory of each storage format
// (format<N>) with the block files, as any tool that copies the objects of
// the bucket leaves them. The installer reaches no bucket.
type restoreOptions struct {
	BlocksDir string
	RootKey   rootKeySource
}

// restorePrimaryBackup builds the primary of this machine in the data
// directory dir.
func restorePrimaryBackup(dir string, opts restoreOptions, install installOptions) error {
	dbPath := filepath.Join(dir, "primary.db")
	if dryRun {
		planned("restore the write log from the block files in %s (storage format %d) and build %s from it", filepath.Join(opts.BlocksDir, fmt.Sprintf("format%d", pq.DataModelFormatVersion)), pq.DataModelFormatVersion, dbPath)
		planned("%s", opts.RootKey.describe())
		planned("unlock restored secrets store and write new local machine key")
		planned("invalidate restored runtime state for the replacement primary node")
		for _, override := range restoredSystemConfigOverrides(install) {
			planned("set restored primary config %s=%s", override.key, override.displayValue())
		}
		return nil
	}

	if err := ensureNoExistingPrimaryDB(dbPath); err != nil {
		return err
	}
	if st, err := os.Stat(opts.BlocksDir); err != nil || !st.IsDir() {
		return fmt.Errorf("--restore-blocks %s is not a directory", opts.BlocksDir)
	}
	rootKey, err := opts.RootKey.read()
	if err != nil {
		return err
	}

	tmpPath := filepath.Join(dir, ".primary.db.restore")
	cleanupRestoreArtifacts(tmpPath)
	defer cleanupRestoreArtifacts(tmpPath)

	ctx := context.Background()
	last, err := pq.CreateFromBlocks(ctx, tmpPath, func(appendFile func(io.Reader) error) error {
		_, err := backup.RestoreDir(ctx, opts.BlocksDir, pq.DataModelFormatVersion, appendFile)
		return err
	})
	if err != nil {
		return fmt.Errorf("restore primary database from the block files in %s: %w", filepath.Join(opts.BlocksDir, fmt.Sprintf("format%d", pq.DataModelFormatVersion)), err)
	}
	info("restored the write log to block %d and built the tables from it", last)
	if err := os.Rename(tmpPath, dbPath); err != nil {
		return fmt.Errorf("install restored primary database: %w", err)
	}
	if err := os.Chmod(dbPath, 0o600); err != nil {
		return err
	}

	if err := primarybootstrap.AdoptPrimaryNode(dir); err != nil {
		return err
	}
	if err := unlockRestored(dbPath, rootKey, opts.RootKey); err != nil {
		return fmt.Errorf("%w; delete %s, %s, %s, and %s before trying install recovery again", err, dbPath, dbPath+"-wal", dbPath+"-shm", filepath.Join(dir, "machine.key"))
	}
	if err := (primarybootstrap.Service{DataDir: dir}).Validate(context.Background()); err != nil {
		return fmt.Errorf("validating restored primary bootstrap state: %w", err)
	}
	if err := applyRestoredSystemConfigOverrides(dbPath, install); err != nil {
		return err
	}
	if err := invalidateRestoredPrimaryRuntimeState(dbPath); err != nil {
		return err
	}
	info("restored primary database and re-established local machine key")
	return nil
}

// openRestored opens the restored database as the node this machine took on.
func openRestored(dbPath string) (*state.Engine, error) {
	machineID, err := primarybootstrap.MachineID(filepath.Dir(dbPath))
	if err != nil {
		return nil, err
	}
	return state.Open(dbPath, machineID), nil
}

func invalidateRestoredPrimaryRuntimeState(dbPath string) error {
	store, err := openRestored(dbPath)
	if err != nil {
		return err
	}
	count, err := nodes.InvalidateNodeRuntimeState(store, store.Self().ID)
	if err != nil {
		_ = store.Close()
		return err
	}
	info("invalidated runtime state for %d replacement-primary deployments", count)
	if err := store.Close(); err != nil {
		return fmt.Errorf("close restored primary database after runtime invalidation: %w", err)
	}
	return nil
}

type restoredSystemConfigOverride struct {
	key       string
	value     string
	sensitive bool
}

func (o restoredSystemConfigOverride) displayValue() string {
	if o.sensitive {
		return "<redacted>"
	}
	return o.value
}

func restoredSystemConfigOverrides(opts installOptions) []restoredSystemConfigOverride {
	overrides := []restoredSystemConfigOverride{}
	if opts.webListen != nil {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigWebListen, value: *opts.webListen})
	}
	if opts.httpOnly != nil {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigWebHTTPOnly, value: strconv.FormatBool(*opts.httpOnly)})
	}
	if opts.requirePasskey != nil {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigRequirePasskey, value: strconv.FormatBool(*opts.requirePasskey)})
	}
	if opts.selfManagedTLS() {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigWebTLSSelfManaged, value: "true"})
	}
	if opts.webTLSCertPEM != nil {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigWebTLSCertPEM, value: *opts.webTLSCertPEM, sensitive: true})
	}
	if opts.clusterListen != nil {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigClusterListen, value: *opts.clusterListen})
	}
	if opts.enrollmentListen != nil {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigEnrollmentListen, value: *opts.enrollmentListen})
	}
	if opts.webHosts != nil {
		overrides = append(overrides, restoredSystemConfigOverride{key: primaryConfigAcmeHosts, value: *opts.webHosts})
	}
	return overrides
}

func applyRestoredSystemConfigOverrides(dbPath string, opts installOptions) error {
	overrides := restoredSystemConfigOverrides(opts)
	if len(overrides) == 0 {
		return nil
	}
	store, err := openRestored(dbPath)
	if err != nil {
		return err
	}
	service, err := systemconfig.NewService(store)
	if err != nil {
		_ = store.Close()
		return fmt.Errorf("init config service: %w", err)
	}
	var secretsMgr *secrets.Manager
	if opts.webTLSCertPEM != nil {
		secretsMgr, err = secrets.Open(filepath.Dir(dbPath), store)
		if err != nil {
			_ = store.Close()
			return fmt.Errorf("open restored secrets store: %w", err)
		}
	}
	settings := service.Snapshot().Settings
	for _, override := range overrides {
		switch override.key {
		case primaryConfigWebListen:
			settings.HttpWeb.Listen = systemconfig.StringLiteral(override.value)
			settings.HttpsWeb.Listen = systemconfig.StringLiteral(override.value)
		case primaryConfigWebHTTPOnly:
			httpOnly, _ := strconv.ParseBool(override.value)
			settings.HttpWeb.Enabled = systemconfig.BoolLiteral(httpOnly)
			settings.HttpsWeb.Enabled = systemconfig.BoolLiteral(!httpOnly)
		case primaryConfigRequirePasskey:
			required, _ := strconv.ParseBool(override.value)
			settings.Auth.RequirePasskey = systemconfig.BoolLiteral(required)
		case primaryConfigWebTLSSelfManaged:
			selfManaged, _ := strconv.ParseBool(override.value)
			settings.HttpsWeb.TlsSelfManaged = systemconfig.BoolLiteral(selfManaged)
		case primaryConfigWebTLSCertPEM:
			bundle := []byte(override.value)
			if _, err := tls.X509KeyPair(bundle, bundle); err != nil {
				_ = store.Close()
				return fmt.Errorf("restored Web TLS certificate PEM must contain a certificate chain and private key: %w", err)
			}
			meta, err := secretsMgr.SetByName(secrets.TLSCertPEMSecretName, bundle, store.Self())
			if err != nil {
				_ = store.Close()
				return fmt.Errorf("creating restored Web TLS certificate secret: %w", err)
			}
			settings.HttpsWeb.TlsSelfManaged = systemconfig.BoolLiteral(true)
			settings.HttpsWeb.TlsCertPem = apigen.Some(meta.Ref().Secret())
		case primaryConfigClusterListen:
			settings.Cluster.Listen = systemconfig.StringLiteral(override.value)
		case primaryConfigEnrollmentListen:
			settings.Cluster.EnrollmentListen = systemconfig.StringLiteral(override.value)
		case primaryConfigAcmeHosts:
			settings.HttpsWeb.AcmeHosts = systemconfig.StringLiteral(override.value)
		}
	}
	if service.MustLoadBoolSetting(settings.HttpsWeb.Enabled) && service.MustLoadBoolSetting(settings.HttpsWeb.TlsSelfManaged) && !(settings.HttpsWeb.TlsCertPem.Present && settings.HttpsWeb.TlsCertPem.Value.Valid()) {
		if secretsMgr == nil {
			secretsMgr, err = secrets.Open(filepath.Dir(dbPath), store)
			if err != nil {
				_ = store.Close()
				return fmt.Errorf("open restored secrets store: %w", err)
			}
		}
		acmeHosts := service.MustLoadStringSetting(settings.HttpsWeb.AcmeHosts)
		listen := service.MustLoadStringSetting(settings.HttpsWeb.Listen)
		_, caCertPEM, err := pki.EnsureWebUILocalTLS(secretsMgr, certu.WebUITLSNames(acmeHosts, listen))
		if err != nil {
			_ = store.Close()
			return fmt.Errorf("creating restored self-managed Web TLS certificate: %w", err)
		}
		if err := certu.WriteWebUILocalCAFile(filepath.Dir(dbPath), caCertPEM); err != nil {
			_ = store.Close()
			return fmt.Errorf("exporting restored Web UI CA certificate: %w", err)
		}
	}
	if err := service.UpdateSettingsInternal(settings); err != nil {
		_ = store.Close()
		return fmt.Errorf("set restored primary config overrides: %w", err)
	}
	if err := store.Close(); err != nil {
		return fmt.Errorf("close restored primary database after config overrides: %w", err)
	}
	info("updated restored primary listener config")
	return nil
}

func ensureNoExistingPrimaryDB(dbPath string) error {
	for _, path := range sqliteArtifactPaths(dbPath) {
		if pathExists(path) {
			return fmt.Errorf("refusing to restore backup because %s already exists; delete %s, %s, %s, and %s before trying install recovery again", path, dbPath, dbPath+"-wal", dbPath+"-shm", filepath.Join(filepath.Dir(dbPath), "machine.key"))
		}
	}
	return nil
}

func cleanupRestoreArtifacts(dbPath string) {
	for _, path := range sqliteArtifactPaths(dbPath) {
		_ = os.Remove(path)
	}
}

func sqliteArtifactPaths(dbPath string) []string {
	return []string{dbPath, dbPath + "-wal", dbPath + "-shm"}
}

// unlockRestored unlocks the secrets store of the restored database. A key
// typed at the terminal that is not the root key is asked for again.
func unlockRestored(dbPath, rootKey string, source rootKeySource) error {
	for attempt := 1; ; attempt++ {
		err := unlockRestoredSecrets(dbPath, rootKey)
		if !errors.Is(err, secrets.ErrInvalidRootKey) || !source.interactive() || attempt == rootKeyAttempts {
			return err
		}
		info("that is not the root key of the restored cluster")
		if rootKey, err = source.read(); err != nil {
			return err
		}
	}
}

func unlockRestoredSecrets(dbPath, rootKey string) error {
	store, err := openRestored(dbPath)
	if err != nil {
		return err
	}

	mgr, err := secrets.Open(filepath.Dir(dbPath), store)
	if err != nil {
		_ = store.Close()
		return fmt.Errorf("open restored secrets store: %w", err)
	}
	if err := mgr.Unlock(rootKey, apigen.RootKeyAuthor()); err != nil {
		_ = store.Close()
		return fmt.Errorf("unlock restored secrets store: %w", err)
	}
	if err := store.Close(); err != nil {
		return fmt.Errorf("close restored primary database: %w", err)
	}
	return nil
}

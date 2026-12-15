package primarybootstrap

import (
	"context"
	"crypto/tls"
	"fmt"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"net"
	"os"
	"path/filepath"
	"strings"

	"github.com/google/uuid"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/lib/wgkey"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

type Service struct {
	DataDir string
}

type Options struct {
	Initial       systemconfig.Initial
	WebTLSCertPEM []byte
	// UnderlayAddress is the node address used for cross-node tunnels; empty
	// derives it from the cluster listen address or the host's interfaces.
	UnderlayAddress string
	// Architecture and Capacity are what the installer read of the machine.
	// The node of the primary holds them from the genesis.
	Architecture apigen.CpuArchitecture
	Capacity     apigen.NodeCapacity
	// Release is the release the installer installs: its version and the
	// SHA-256 of its binary.
	Release apigen.RunningRelease
}

type Result struct {
	// RootKey is the root key of the new cluster. It is held nowhere else.
	RootKey string
}

func (s Service) Initialize(_ context.Context, opts Options) (*Result, error) {
	if err := validateOptions(opts); err != nil {
		return nil, err
	}
	dbPath := filepath.Join(s.DataDir, "primary.db")
	if _, err := os.Stat(dbPath); err == nil {
		return nil, fmt.Errorf("primary database already exists at %s", dbPath)
	} else if !os.IsNotExist(err) {
		return nil, fmt.Errorf("checking primary database: %w", err)
	}

	underlay, err := ResolvePrimaryUnderlayAddress(opts.UnderlayAddress, opts.Initial.ClusterListen)
	if err != nil {
		return nil, err
	}
	complete := false
	defer func() {
		if !complete {
			cleanupBootstrapArtifacts(s.DataDir)
		}
	}()
	primaryIdentifier := uuid.NewString()
	nodeKey, err := wgkey.LoadOrGenerate(s.DataDir)
	if err != nil {
		return nil, fmt.Errorf("generating WireGuard node key: %w", err)
	}
	if err := writeMachineID(s.DataDir, primaryIdentifier); err != nil {
		return nil, err
	}
	pq.CreateCluster(dbPath, pq.PrimaryNode{Name: "primary", Identifier: primaryIdentifier, Underlay: underlay, WGPublicKey: nodeKey.PublicBase64(),
		Architecture: opts.Architecture, Capacity: opts.Capacity, Release: opts.Release})
	store := state.Open(dbPath, primaryIdentifier)
	defer store.Close()
	secretsMgr, err := secrets.Initialize(s.DataDir, store)
	if err != nil {
		return nil, err
	}
	rootKey, err := secretsMgr.RotateRootKey(store.Self())
	if err != nil {
		return nil, fmt.Errorf("making the root key: %w", err)
	}
	cfg := systemconfig.Default(opts.Initial)
	if len(opts.WebTLSCertPEM) != 0 {
		meta, err := secretsMgr.SetByName(secrets.TLSCertPEMSecretName, opts.WebTLSCertPEM)
		if err != nil {
			return nil, fmt.Errorf("storing initial Web TLS certificate: %w", err)
		}
		cfg.Settings.HttpsWeb.TlsSelfManaged = systemconfig.BoolLiteral(true)
		cfg.Settings.HttpsWeb.TlsCertPem = apigen.Some(meta.Ref().Secret())
	}
	if _, err := pki.BootstrapPrimary(secretsMgr, primaryIdentifier, certu.PrimaryServerName); err != nil {
		return nil, fmt.Errorf("initializing cluster TLS material: %w", err)
	}
	if opts.Initial.WebHTTPSEnabled && opts.Initial.WebTLSSelfManaged && len(opts.WebTLSCertPEM) == 0 {
		_, caCertPEM, err := pki.EnsureWebUILocalTLS(secretsMgr, certu.WebUITLSNames(strings.Join(opts.Initial.AcmeHosts, ","), opts.Initial.WebHTTPSListen))
		if err != nil {
			return nil, fmt.Errorf("initializing self-managed Web TLS material: %w", err)
		}
		if err := certu.WriteWebUILocalCAFile(s.DataDir, caCertPEM); err != nil {
			return nil, fmt.Errorf("exporting Web UI CA certificate: %w", err)
		}
	}
	if _, err := systemconfig.InitializeService(store, *cfg); err != nil {
		return nil, err
	}
	if err := store.Close(); err != nil {
		return nil, fmt.Errorf("closing initialized primary database: %w", err)
	}
	complete = true
	return &Result{RootKey: rootKey}, nil
}

func (s Service) Validate(ctx context.Context) error {
	dbPath := filepath.Join(s.DataDir, "primary.db")
	if _, err := os.Stat(dbPath); err != nil {
		if os.IsNotExist(err) {
			return fmt.Errorf("primary database does not exist at %s", dbPath)
		}
		return err
	}
	machineID, err := MachineID(s.DataDir)
	if err != nil {
		return err
	}
	return pq.ValidateAccessUpgrade(ctx, dbPath, func(path string) error {
		return s.validateStore(path, machineID)
	})
}

func (s Service) validateStore(dbPath, machineID string) error {
	store := state.Open(dbPath, machineID)
	defer store.Close()
	secretsMgr, err := secrets.Open(s.DataDir, store)
	if err != nil {
		return err
	}
	if unlocked, _ := secretsMgr.Status(); !unlocked {
		return secrets.ErrLocked
	}
	configService, err := systemconfig.NewService(store)
	if err != nil {
		return err
	}
	if _, err := pki.LoadPrimary(secretsMgr); err != nil {
		return fmt.Errorf("loading cluster TLS material: %w", err)
	}
	settings := configService.Snapshot().Settings
	if configService.MustLoadBoolSetting(settings.HttpsWeb.Enabled) && configService.MustLoadBoolSetting(settings.HttpsWeb.TlsSelfManaged) {
		var bundle []byte
		if ref := settings.HttpsWeb.TlsCertPem; ref.Present && ref.Value.Valid() {
			bundle, err = secretsMgr.RevealByRef(ref.Value.Ref())
		} else {
			bundle, _, err = pki.EnsureWebUILocalTLS(secretsMgr, certu.WebUITLSNames(configService.MustLoadStringSetting(settings.HttpsWeb.AcmeHosts), configService.MustLoadStringSetting(settings.HttpsWeb.Listen)))
		}
		if err != nil {
			return fmt.Errorf("loading self-managed Web TLS material: %w", err)
		}
		if _, err := tls.X509KeyPair(bundle, bundle); err != nil {
			return fmt.Errorf("loading self-managed Web TLS material: %w", err)
		}
	}
	return nil
}

func validateOptions(opts Options) error {
	if !opts.Initial.WebHTTPEnabled && !opts.Initial.WebHTTPSEnabled {
		return fmt.Errorf("at least one Web listener must be enabled")
	}
	for name, value := range map[string]string{
		"HTTP Web":  enabledValue(opts.Initial.WebHTTPEnabled, opts.Initial.WebHTTPListen),
		"HTTPS Web": enabledValue(opts.Initial.WebHTTPSEnabled, opts.Initial.WebHTTPSListen),
		"cluster":   opts.Initial.ClusterListen,
	} {
		if value == "" {
			continue
		}
		if _, port, err := net.SplitHostPort(strings.TrimSpace(value)); err != nil || port == "" {
			return fmt.Errorf("%s listen address must look like :8080", name)
		}
	}
	if opts.Initial.WebHTTPEnabled && opts.Initial.WebHTTPSEnabled && strings.TrimSpace(opts.Initial.WebHTTPListen) == strings.TrimSpace(opts.Initial.WebHTTPSListen) {
		return fmt.Errorf("HTTP and HTTPS Web listen addresses must differ")
	}
	if len(opts.WebTLSCertPEM) != 0 {
		if _, err := tls.X509KeyPair(opts.WebTLSCertPEM, opts.WebTLSCertPEM); err != nil {
			return fmt.Errorf("initial Web TLS certificate must contain a certificate chain and private key: %w", err)
		}
	}
	return nil
}

func enabledValue(enabled bool, value string) string {
	if !enabled {
		return ""
	}
	return value
}

func cleanupBootstrapArtifacts(dataDir string) {
	dbPath := filepath.Join(dataDir, "primary.db")
	for _, path := range []string{dbPath, dbPath + "-wal", dbPath + "-shm", filepath.Join(dataDir, "machine.key"), filepath.Join(dataDir, machineIDFile)} {
		_ = os.Remove(path)
	}
}

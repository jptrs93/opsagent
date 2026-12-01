package secondary

import (
	"context"
	"crypto/tls"
	"fmt"
	"github.com/jptrs93/opsagent/backend/util/certu"
	"log/slog"
	"net/http"
	"path/filepath"
	"sync"
	"time"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/netproxy"
	"github.com/jptrs93/opsagent/backend/app/secondary/localinputs"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"github.com/jptrs93/opsagent/backend/lib/chunkarchive"
	"github.com/jptrs93/opsagent/backend/lib/engine"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/nixdocker"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/lib/engine/runner"
	"github.com/jptrs93/opsagent/backend/lib/log/logmanager"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/lib/metrics"
	"github.com/jptrs93/opsagent/backend/lib/metrics/metricstore"
	"github.com/jptrs93/opsagent/backend/lib/netaudit"
	"github.com/jptrs93/opsagent/backend/lib/netmapstate"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/lib/repo/git"
	githubrepo "github.com/jptrs93/opsagent/backend/lib/repo/github"
	"github.com/jptrs93/opsagent/backend/lib/wgkey"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

type runtimeConfig struct {
	TLS                *tls.Config
	ClusterCertPath    string
	ClusterKeyPath     string
	PrimaryClusterAddr string
	UnderlayAddress    string // explicit tunnel endpoint; otherwise resolved for every reconnect
	NodeIdentifier     string
	NodeID             uint64
	DataDir            string
	GitCacheDir        string
	ReleasesDir        string
	NetproxyStatePath  string
	ClusterPrefix      network.Prefix
	NetDeploymentID    uint64
	// WGPublicKey is the node's base64 WireGuard public key, re-reported in
	// every cluster hello.
	WGPublicKey string
}

// bootSyncTimeout bounds how long a booting secondary holds the deployment
// operator back waiting for the primary's first snapshot. Cached assignments
// can be arbitrarily stale — a fresh assignment arriving seconds later has
// repeatedly meant acting on the cache first did real damage (self-version
// downgrade fights, netns setup from identityless configs) — so when the
// primary is reachable the operator starts from the synced state instead. The
// timeout keeps an offline secondary self-managing: past it, the operator runs
// from the cache exactly as before the gate existed.
const bootSyncTimeout = 15 * time.Second

// run intentionally runs forever; fatal failures should panic and let the
// service manager restart the process.
func run(ctx context.Context, cfg runtimeConfig) {
	store := state.Open(filepath.Join(cfg.DataDir, "secondary.db"))
	certManager, err := newClusterCertManager(cfg.ClusterCertPath, cfg.ClusterKeyPath)
	if err != nil {
		slog.WarnContext(ctx, "loading cluster cert for renewal failed; certificate renewal is disabled", "err", err)
	} else {
		cfg.TLS.GetClientCertificate = certManager.getClientCertificate
	}
	primaryHTTPClient := newPrimaryHTTPClient(cfg.TLS, certu.PrimaryServerName)
	primaryURL := "https://" + cfg.PrimaryClusterAddr
	if certManager != nil {
		go runClusterCertRenewal(ctx, certManager, primaryURL, primaryHTTPClient)
	}
	githubCredentials := NewPrimaryGithubCredentialsProvider(primaryURL, primaryHTTPClient)
	network.SetDefault(network.New(cfg.ClusterPrefix, int32(cfg.NetDeploymentID)))
	// Load-or-generate must precede the reconcile from the stored projection
	// so peers come back up directly after an offline reboot. Freshly enrolled secondaries
	// already hold the file from enrollment. WireGuard is the only cross-node
	// transport, so a key failure blocks boot.
	nodeKey, err := wgkey.LoadOrGenerate(cfg.DataDir)
	if err != nil {
		panic(fmt.Errorf("loading WireGuard node key: %w", err))
	}
	network.Default.SetWGPrivateKey(nodeKey.Private)
	cfg.WGPublicKey = nodeKey.PublicBase64()
	netMapHolder := netmapstate.NewHolder()
	acmeHolder := acmenode.NewHolder()
	applyStoredProjection(ctx, store, cfg.NodeID, netMapHolder, acmeHolder)
	if err := store.DeleteLocalKV(storage.LocalKVLegacyAcmeState); err != nil {
		slog.WarnContext(ctx, "deleting the ACME state of an earlier release failed", "err", err)
	}

	assetProvider := NewPrimaryAssetProvider(primaryURL, primaryHTTPClient)
	secretProvider := NewPrimarySecretProvider(primaryURL, primaryHTTPClient)
	plainValueProvider := NewPrimaryPlainValueProvider(primaryURL, primaryHTTPClient)

	// Runtime inputs are loaded from local storage before the operator starts, so
	// a secondary that reboots while the primary is unreachable can still resolve
	// every secret and plain value its workloads need. Failures here are not fatal:
	// NewPersistent still returns a usable RuntimeInputs, it just starts empty and
	// refetches, which is the pre-persistence behaviour.
	var inputPersistence runtimeinputs.Persistence
	localInputs, err := localinputs.Open(ctx, store, &machinekey.File{Path: filepath.Join(cfg.DataDir, machinekey.FileName)})
	if err != nil {
		slog.WarnContext(ctx, "opening local runtime input store failed; runtime inputs will be fetched from the primary on every restart", "err", err)
	} else {
		inputPersistence = localInputs
	}
	runtimeInputs, err := runtimeinputs.NewPersistent(assetProvider, secretProvider, plainValueProvider, inputPersistence)
	if err != nil {
		slog.WarnContext(ctx, "loading persisted runtime inputs failed; they will be refetched from the primary", "err", err)
	}
	runtimeInputs.SetIssuedTLSProvider(NewPrimaryIssuedTLSProvider(primaryURL, primaryHTTPClient))
	gitManager := git.NewManager(cfg.GitCacheDir, githubCredentials)
	githubClient := githubrepo.NewClient()
	opendeployReleasePreparer := opendeployrelease.New(cfg.ReleasesDir, githubClient)
	nixDockerPreparer := nixdocker.New(gitManager)

	acmeNode := &acmenode.Node{
		NodeID:         cfg.NodeID,
		Holder:         acmeHolder,
		Primary:        newPrimaryAcme(primaryURL, primaryHTTPClient),
		DirectoryURL:   acmenode.DirectoryURL(),
		AccountKeyPath: filepath.Join(cfg.DataDir, acmenode.AccountKeyFileName),
	}
	go acmeNode.Run(ctx)
	certsHeld := make(chan struct{}, 1)
	go runCertSecretFetch(ctx, store, runtimeInputs, instancePredicateForNode(cfg.NodeID), acmeHolder, certsHeld)
	go netproxy.NetStateWriter{
		Store:          store,
		Predicate:      instancePredicateForNode(cfg.NodeID),
		NodeIdentifier: cfg.NodeIdentifier,
		Path:           cfg.NetproxyStatePath,
		Certs:          runtimeInputs,
		Acme:           acmeHolder,
		Nets:           netMapHolder,
		CertsHeld:      certsHeld,
		Served:         acmeNode.Served,
	}.Run(ctx)
	go netaudit.Run(ctx, network.Default, netaudit.DefaultInterval)
	go nixDockerPreparer.RunMaintenance(ctx)
	volumeSweeper := runner.NewVolumeSweeper(store, instancePredicateForNode(cfg.NodeID))
	runner.DefaultVolumes = volumeSweeper
	metricstore.Default = metricstore.Start(ctx, ainit.StaticConfig.MetricsDir, int32(cfg.NodeID))
	metricstore.Default.Volumes = metrics.Default.Volumes
	go metrics.Default.Run(ctx, metrics.DefaultInterval, metricstore.Default)
	go metrics.Default.RunVolumes(ctx, ainit.StaticConfig.VolumesDir, volumeSweeper.Holders)
	metricstore.DefaultNode = metricstore.StartNode(ctx, metricstore.NodeDir(ainit.StaticConfig.MetricsDir), int32(cfg.NodeID))
	go metrics.RunNode(ctx, metrics.DefaultInterval, metrics.OpenDeployRoots(), metricstore.DefaultNode)
	logManager = logmanager.StartManager(ctx, store, instancePredicateForNode(cfg.NodeID))
	go (&chunkarchive.Archiver{
		NodeID:     int32(cfg.NodeID),
		MetricsDir: ainit.StaticConfig.MetricsDir,
		Logs:       logManager,
		Registry:   newPrimaryChunkRegistry(primaryURL, primaryHTTPClient),
	}).Run(ctx)
	go runRuntimeInputRetention(ctx, store, runtimeInputs, instancePredicateForNode(cfg.NodeID), acmeHolder)
	go volumeSweeper.Run(ctx)

	// Boot sync gate: hold the operator until the primary's first snapshot has
	// been applied to the store, or bootSyncTimeout if the primary is
	// unreachable. RunAll snapshots and subscribes atomically, so everything
	// applied before it starts is in its initial view.
	synced := make(chan struct{})
	notifySynced := sync.OnceFunc(func() { close(synced) })
	go func() {
		select {
		case <-synced:
		case <-time.After(bootSyncTimeout):
			slog.WarnContext(ctx, fmt.Sprintf("no primary snapshot received after %s; starting deployment operator from cached assignments", bootSyncTimeout))
		case <-ctx.Done():
			return
		}
		runner.SweepForeignContainers(ctx, store, instancePredicateForNode(cfg.NodeID))
		engine.DeploymentOperator{
			GithubCredentials: githubCredentials,
			Store:             store,
			OpendeployRelease: opendeployReleasePreparer,
			NixDocker:         nixDockerPreparer,
			RuntimeInputs:     runtimeInputs,
		}.RunAll(instancePredicateForNode(cfg.NodeID))
	}()

	runPrimaryConnLoop(ctx, cfg, store, primaryHTTPClient, acmeHolder, netMapHolder, volumeSweeper, notifySynced)
}

// applyStoredProjection reads the projection the node last stored, so a node
// that starts with the primary away routes as it did and serves the
// certificates and challenge answers it served. No session delivered these
// attempts, so the node runs no order for them.
func applyStoredProjection(ctx context.Context, store *state.Service, nodeID uint64, netMaps *netmapstate.Holder, acme *acmenode.Holder) {
	held, ok, err := store.StoredProjectionTree(nodeID)
	if err != nil {
		slog.WarnContext(ctx, "reading the stored projection failed; the network waits for the primary", "err", err)
		return
	}
	if !ok {
		return
	}
	if attempts, err := projection.ReadAcme(held.Tree); err != nil {
		slog.WarnContext(ctx, "reading the ACME attempts of the stored projection failed", "err", err)
	} else {
		acme.Set(attempts, false)
	}
	net, err := projection.ReadNet(held.Tree, nodeID, held.Scope, held.Seq)
	if err != nil {
		slog.WarnContext(ctx, "reading the network of the stored projection failed; the network waits for the primary", "err", err)
		return
	}
	netMaps.Set(net)
	if err := network.Default.ApplyRemote(net.Remote); err != nil {
		slog.WarnContext(ctx, "programming the network of the stored projection failed", "err", err)
	}
}

// newPrimaryHTTPClient builds the HTTP/2-only client a secondary uses to dial the
// primary's cluster endpoint over mTLS. serverName overrides the TLS SNI/verify
// name, needed when dialing the primary by IP (so verification matches the
// cert's DNS SAN rather than requiring an IP SAN).
//
// No http.Client.Timeout is set: it is a whole-request deadline and would abort
// the long-lived cluster stream. Connection liveness is handled by the HTTP/2
// PING-based health check.
func newPrimaryHTTPClient(tlsConfig *tls.Config, serverName string) *http.Client {
	cfg := tlsConfig.Clone()
	if serverName != "" {
		cfg.ServerName = serverName
	}
	protocols := new(http.Protocols)
	protocols.SetHTTP2(true)
	return &http.Client{
		Transport: &http.Transport{
			TLSClientConfig: cfg,
			Protocols:       protocols,
			HTTP2: &http.HTTP2Config{
				SendPingTimeout: 5 * time.Second,  // PING a silent primary after 5s idle
				PingTimeout:     10 * time.Second, // tear down if no ACK within 10s (~15s total to detect a dead primary)
			},
		},
	}
}

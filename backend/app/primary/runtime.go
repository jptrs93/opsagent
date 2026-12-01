package primary

import (
	"context"
	"fmt"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/instances"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nixstores"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"io"
	"log/slog"
	"net/netip"
	"os"
	"path/filepath"
	"slices"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/netproxy"
	"github.com/jptrs93/opsagent/backend/app/primary/backup"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeissue"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/chunks"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/app/primary/nodepublisher"
	"github.com/jptrs93/opsagent/backend/app/primary/scheduler"
	"github.com/jptrs93/opsagent/backend/app/primary/webui"
	"github.com/jptrs93/opsagent/backend/app/primary/webuihandler"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"github.com/jptrs93/opsagent/backend/lib/engine"
	"github.com/jptrs93/opsagent/backend/lib/engine/plainvaluedist"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/nixdocker"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/lib/engine/runner"
	"github.com/jptrs93/opsagent/backend/lib/engine/versionprovider"
	"github.com/jptrs93/opsagent/backend/lib/metrics"
	"github.com/jptrs93/opsagent/backend/lib/metrics/metricstore"
	"github.com/jptrs93/opsagent/backend/lib/netaudit"
	"github.com/jptrs93/opsagent/backend/lib/network"
	nodeprojection "github.com/jptrs93/opsagent/backend/lib/projection"
	repogit "github.com/jptrs93/opsagent/backend/lib/repo/git"
	githubrepo "github.com/jptrs93/opsagent/backend/lib/repo/github"
	"github.com/jptrs93/opsagent/backend/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/util/version"
)

type runtime struct {
	backupStatus          *backup.StatusPublisher
	store                 *state.Service
	assets                *assets.Store
	configService         *systemconfig.Service
	github                githubcredentials.Provider
	gitVersions           *versionprovider.GitVersionProvider
	githubReleaseVersions *versionprovider.GithubReleaseVersionProvider
	secrets               *secrets.Manager
	nodeSecrets           *secrets.NodeProvider
	operator              engine.DeploymentOperator
	issuedTLS             *pki.Issuer
	nixDocker             *nixdocker.Preparer
	nixStores             *nixstores.Service
	chunks                *chunks.Service
}

func newRuntime() (*runtime, error) {
	dbPath := filepath.Join(ainit.StaticConfig.DataDir, "primary.db")
	if _, err := os.Stat(dbPath); err != nil {
		if os.IsNotExist(err) {
			return nil, fmt.Errorf("primary is not initialized: %s does not exist", dbPath)
		}
		return nil, fmt.Errorf("checking primary database: %w", err)
	}
	store := state.Open(dbPath)
	secretsMgr, err := secrets.Open(ainit.StaticConfig.DataDir, store)
	if err != nil {
		return nil, err
	}
	configService, err := systemconfig.NewService(store)
	if err != nil {
		return nil, err
	}
	network.Default.SetPrefix(configService.NetworkPrefix())
	assetStore := &assets.Store{
		DB:         store,
		Secrets:    secretsMgr,
		Loader:     configService,
		TargetWake: configService.AssetTargetWake(),
		Config: func() *apigen.ClusterSettings {
			snapshot := configService.Snapshot()
			return &snapshot.Settings
		},
	}
	configService.AssetOperationMu = assetStore.AssetOperationLocker()
	configService.ValidateSettingsUpdate = assetStore.ValidateSettingsUpdate
	githubCredentials := secrets.GithubCredentialsProvider{
		Secrets: secretsMgr,
		SecretRef: func(context.Context) apigen.SecretRef {
			return configService.Snapshot().Settings.Repo.GithubToken.Value
		},
	}

	secretProvider := &secrets.NodeProvider{Secrets: secretsMgr}
	plainValueProvider := plainvaluedist.NewPrimaryProvider(func(refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
		return values.ResolvePlainValues(store.Queries(), refs)
	})
	runtimeInputs := runtimeinputs.New(localAssetProvider{assetStore}, secretProvider, plainValueProvider)
	tlsIssuer := &pki.Issuer{Secrets: secretsMgr}
	runtimeInputs.SetIssuedTLSProvider(&pki.IssuedTLSProvider{Issuer: tlsIssuer})
	gitManager := repogit.NewManager(ainit.StaticConfig.GitCacheDir, githubCredentials)
	githubClient := githubrepo.NewClient(githubrepo.WithTokenSource(func(ctx context.Context) string {
		creds, err := githubCredentials.LoadCredentials(ctx)
		if err != nil || creds == nil {
			return ""
		}
		return creds.Token
	}))
	nixDocker := nixdocker.New(gitManager)
	nixStores, err := nixstores.New(store, nixDocker.Stores().RequestReset)
	if err != nil {
		return nil, fmt.Errorf("loading nix store resets: %w", err)
	}
	return &runtime{
		backupStatus:          &backup.StatusPublisher{},
		store:                 store,
		assets:                assetStore,
		configService:         configService,
		github:                githubCredentials,
		gitVersions:           versionprovider.NewGitVersionProvider(gitManager),
		githubReleaseVersions: versionprovider.NewGithubReleaseVersionProvider(githubClient),
		secrets:               secretsMgr,
		nodeSecrets:           secretProvider,
		operator: engine.DeploymentOperator{
			GithubCredentials: githubCredentials,
			Store:             instances.Store{Service: store},
			OpendeployRelease: opendeployrelease.New(ainit.StaticConfig.ReleasesDir, githubClient),
			NixDocker:         nixDocker,
			RuntimeInputs:     runtimeInputs,
		},
		issuedTLS: tlsIssuer,
		nixDocker: nixDocker,
		nixStores: nixStores,
		chunks: &chunks.Service{
			DB:      store,
			Secrets: secretsMgr,
			Loader:  configService,
			Config: func() *apigen.ClusterSettings {
				snapshot := configService.Snapshot()
				return &snapshot.Settings
			},
		},
	}, nil
}

func (r *runtime) webUIHandlerDependencies() webuihandler.Dependencies {
	return webuihandler.Dependencies{
		BackupStatus:          r.backupStatus,
		Store:                 r.store,
		AgentSessions:         agentsessions.New(r.store),
		Assets:                r.assets,
		SystemConfig:          r.configService,
		GitVersions:           r.gitVersions,
		GithubReleaseVersions: r.githubReleaseVersions,
		GithubCredentials:     r.github,
		Secrets:               r.secrets,
		NixStores:             r.nixStores,
		WebUI:                 webui.NewManager(r.configService, r.secrets),
	}
}

func (r *runtime) start(ctx context.Context, nodeID uint64, nodeIdentifier string, projection *nodepublisher.Publisher) {
	r.nodeSecrets.NodeID.Store(nodeID)
	r.store.RegisterUpdateTrigger(acmeissue.DisconnectTrigger)
	deployments.EnsureSystem(r.store, nodeID, version.Version)
	nodes.SetNodeStatusByIdentifier(r.store, nodeIdentifier, true, time.Now())
	// No session of a worker outlives the primary's process, and a process
	// that stopped wrote no disconnect.
	for _, node := range nodes.ListNodes(r.store.Queries()) {
		if node.ID == nodeID {
			continue
		}
		if status, err := r.store.Queries().GetLatestNodeStatus(ctx, node.ID); err == nil && status.IsConnected {
			nodes.SetNodeStatusByIdentifier(r.store, node.Identifier, false, time.Time{})
		}
	}
	nodes.UpdateNodeObservedMeta(r.store, nodeIdentifier, "", version.Version, runtimebin.InstalledSummary())
	go r.runHostAddressInventory(ctx, nodeIdentifier)
	netproxyCfg := deployments.EnsureNetproxy(r.store, nodeID, version.Version)
	network.Default.SetNetproxyDeploymentID(int32(netproxyCfg.Deployment.ID))
	for _, node := range nodes.ListNodes(r.store.Queries()) {
		if node.ID != nodeID {
			deployments.EnsureNetproxy(r.store, node.ID, version.Version)
		}
	}

	predicate := storage.InstancePredicate(func(state apigen.InstanceState) bool {
		return state.Instance.NodeID == nodeID
	})
	scheduling := scheduler.New(r.store, projection)
	if err := scheduling.Start(ctx); err != nil {
		panic(fmt.Sprintf("start scheduler: %v", err))
	}
	go scheduling.Run(ctx)
	go (&acmeissue.Manager{
		Store:    r.store,
		Secrets:  r.secrets,
		NodeID:   nodeID,
		Settings: func() apigen.ClusterSettings { return r.configService.Snapshot().Settings },
	}).Run(ctx)
	acmeHolder := acmenode.NewHolder()
	acmeNode := &acmenode.Node{
		NodeID:         nodeID,
		Holder:         acmeHolder,
		Primary:        acmeissue.Local{Store: r.store, Secrets: r.secrets, NodeID: nodeID},
		DirectoryURL:   acmenode.DirectoryURL(),
		AccountKeyPath: filepath.Join(ainit.StaticConfig.DataDir, acmenode.AccountKeyFileName),
	}
	go acmeNode.Run(ctx)
	netSource := netproxy.NetSourceFunc(func() (*nodeprojection.Net, <-chan *nodeprojection.Net, func()) {
		return projection.SnapshotAndSubscribeNet(nodeID)
	})
	go netproxy.NetStateWriter{
		Store:          r.store,
		Predicate:      predicate,
		NodeIdentifier: nodeIdentifier,
		Path:           ainit.StaticConfig.NetproxyStatePath,
		Certs:          r.nodeSecrets,
		Acme:           acmeHolder,
		Nets:           netSource,
		Served:         acmeNode.Served,
	}.Run(ctx)
	go netaudit.Run(ctx, network.Default, netaudit.DefaultInterval)
	go r.nixDocker.RunMaintenance(ctx)
	volumeSweeper := runner.NewVolumeSweeper(instances.Store{Service: r.store}, predicate)
	runner.DefaultVolumes = volumeSweeper
	metricstore.Default = metricstore.Start(ctx, ainit.StaticConfig.MetricsDir, int32(nodeID))
	metricstore.Default.Volumes = metrics.Default.Volumes
	go metrics.Default.Run(ctx, metrics.DefaultInterval, metricstore.Default)
	go metrics.Default.RunVolumes(ctx, ainit.StaticConfig.VolumesDir, volumeSweeper.Holders)
	metricstore.DefaultNode = metricstore.StartNode(ctx, metricstore.NodeDir(ainit.StaticConfig.MetricsDir), int32(nodeID))
	go metrics.RunNode(ctx, metrics.DefaultInterval, metrics.OpenDeployRoots(), metricstore.DefaultNode)
	if err := projection.WatchNode(nodeID, func(update *nodeprojection.Derived) {
		if update.AcmeChanged {
			acmeHolder.Set(update.Acme, true)
		}
		if update.Live != nil {
			volumeSweeper.SetLive(update.Live.Live)
		} else if len(update.Instances) > 0 {
			volumeSweeper.Kick()
		}
	}); err != nil {
		panic(fmt.Sprintf("watch node projection: %v", err))
	}
	go volumeSweeper.Run(ctx)
	go func() {
		runner.SweepForeignContainers(ctx, instances.Store{Service: r.store}, predicate)
		r.operator.RunAll(predicate)
	}()
}

// runHostAddressInventory keeps the primary's own host address inventory
// current: the set is stored on startup and whenever a poll observes a change,
// mirroring what secondaries report through ClusterHello.
func (r *runtime) runHostAddressInventory(ctx context.Context, nodeIdentifier string) {
	ctx = logu.AddTag(ctx, "HostAddresses")
	var last []netip.Addr
	haveInventory := false
	for {
		prefix, hasPrefix := network.Default.PrefixValue()
		addrs, err := network.EnumerateHostAddresses(prefix, hasPrefix)
		if err != nil {
			slog.WarnContext(ctx, "enumerating host addresses failed", "err", err)
		} else if current := addrs; !haveInventory || !slices.Equal(current, last) {
			for _, node := range nodes.ListNodes(r.store.Queries()) {
				if node.Identifier == nodeIdentifier {
					reported := node.Reported()
					reported.HostAddresses = hostAddressesOf(current)
					nodes.ReportNode(r.store, nodeIdentifier, reported)
					break
				}
			}
			last = current
			haveInventory = true
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(network.HostAddressPollInterval):
		}
	}
}

func hostAddressesOf(addrs []netip.Addr) []apigen.IpAddress {
	out := make([]apigen.IpAddress, 0, len(addrs))
	for _, addr := range addrs {
		out = append(out, apigen.AddrOf(addr))
	}
	return out
}

// localAssetProvider narrows the assets package's OpenAsset to the operator's pure
// id-to-stream contract.
type localAssetProvider struct {
	store *assets.Store
}

func (p localAssetProvider) OpenAsset(ctx context.Context, ref apigen.ValueRef) (io.ReadCloser, error) {
	_, body, err := p.store.OpenAsset(ctx, ref)
	return body, err
}

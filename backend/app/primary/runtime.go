package primary

import (
	"context"
	"fmt"
	"os"
	"path/filepath"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/instances"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nixstores"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/backup"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeissue"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/chunks"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primary/webui"
	"github.com/jptrs93/opsagent/backend/app/primary/webuihandler"
	"github.com/jptrs93/opsagent/backend/app/primarybootstrap"
	"github.com/jptrs93/opsagent/backend/lib/engine/versionprovider"
	"github.com/jptrs93/opsagent/backend/lib/network"
	repogit "github.com/jptrs93/opsagent/backend/lib/repo/git"
	githubrepo "github.com/jptrs93/opsagent/backend/lib/repo/github"
	"github.com/jptrs93/opsagent/backend/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type runtime struct {
	machineID             string
	backupStatus          *backup.StatusPublisher
	store                 *state.Engine
	assets                *assets.Store
	configService         *systemconfig.Service
	github                githubcredentials.Provider
	gitVersions           *versionprovider.GitVersionProvider
	githubReleaseVersions *versionprovider.GithubReleaseVersionProvider
	secrets               *secrets.Manager
	migration             *migration.Storage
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
	machineID, err := primarybootstrap.MachineID(ainit.StaticConfig.DataDir)
	if err != nil {
		return nil, err
	}
	if err := pq.UpgradeAccess(context.Background(), dbPath); err != nil {
		return nil, fmt.Errorf("upgrading access model: %w", err)
	}
	store := state.Open(dbPath, machineID)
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

	gitManager := repogit.NewManager(ainit.StaticConfig.GitCacheDir, githubCredentials)
	githubClient := githubrepo.NewClient(githubrepo.WithTokenSource(func(ctx context.Context) string {
		creds, err := githubCredentials.LoadCredentials(ctx)
		if err != nil || creds == nil {
			return ""
		}
		return creds.Token
	}))
	nixStores, err := nixstores.New(store)
	if err != nil {
		return nil, fmt.Errorf("loading nix store resets: %w", err)
	}
	return &runtime{
		machineID:             machineID,
		backupStatus:          &backup.StatusPublisher{},
		store:                 store,
		assets:                assetStore,
		configService:         configService,
		github:                githubCredentials,
		gitVersions:           versionprovider.NewGitVersionProvider(gitManager),
		githubReleaseVersions: versionprovider.NewGithubReleaseVersionProvider(githubClient),
		secrets:               secretsMgr,
		migration:             migration.Start(context.Background(), ainit.StaticConfig.DataDir, store, secretsMgr, configService),
		nixStores:             nixStores,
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
		Migration:             r.migration,
		NixStores:             r.nixStores,
		WebUI:                 webui.NewManager(r.configService, r.secrets),
	}
}

// start writes what the primary writes at a start and runs what it runs
// over the state.
func (r *runtime) start(ctx context.Context, nodeID uint64) {
	// No session outlives the primary's process, and a process that stopped
	// wrote no disconnect.
	for _, node := range nodes.ListNodes(r.store.Queries()) {
		if status := erru.Must(r.store.Queries().LatestNodeObservedStatus(ctx, node.ID)); status.IsConnected {
			nodes.Disconnected(r.store, node.ID)
		}
	}
	if err := instances.ScheduleAll(ctx, r.store); err != nil {
		panic(fmt.Sprintf("schedule every deployment at start: %v", err))
	}
	go instances.RunSweep(ctx, r.store)
	go (&acmeissue.Manager{Store: r.store, Secrets: r.secrets}).Run(ctx)
}

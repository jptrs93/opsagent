package primary

import (
	"context"
	"fmt"
	"os"
	"path/filepath"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/instances"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nixstores"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/secondary/core"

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
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	workerstate "github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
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
	issuedTLS             *pki.Issuer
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

	tlsIssuer := &pki.Issuer{Secrets: secretsMgr}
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
		issuedTLS:             tlsIssuer,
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

// seedLocalNode makes the database of the primary's node when the data
// directory holds none: the latest status of each instance the node runs,
// as the version the primary holds. A primary of a release before its node
// was a worker's ran the node from its own tables, and this is the one copy
// out of them: the reconciler finds the containers as the statuses left
// them.
func (r *runtime) seedLocalNode(nodeID uint64) error {
	dbPath := filepath.Join(ainit.StaticConfig.DataDir, core.DBName)
	if _, err := os.Stat(dbPath); !os.IsNotExist(err) {
		return err
	}
	items := r.store.FetchScheduledSnapshot(func(state apigen.InstanceState) bool { return state.Instance.NodeID == nodeID })
	var statuses []apigen.StatusVersion
	for i := range items {
		if !items[i].Status.Present {
			continue
		}
		version, err := r.store.Queries().StatusVersion(context.Background(), apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, items[i].Instance.ID)
		if err != nil {
			return err
		}
		if version > 0 {
			statuses = append(statuses, apigen.StatusVersion{Version: version, Status: items[i].Status.Value})
		}
	}
	workerstate.Seed(dbPath, statuses)
	return nil
}

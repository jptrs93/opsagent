package ainit

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"os"
	"path"
	"runtime"

	"github.com/jptrs93/goutil/envu"
	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/goutil/fileu"
	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/lib/log"
)

var StaticConfig StaticConfiguration

const productionDataDir = "/var/lib/opendeploy"

func init() {
	initArgs()
	if Args.Installer || Args.Command == CommandRawLogConsumer || Args.Command == CommandVersion {
		return
	}
	StaticConfig = envu.MustParse[StaticConfiguration](os.LookupEnv)
	if envu.IsTestBasedOnArgs() {
		ensureStaticDirs(Args.Command, &StaticConfig, path.Join(erru.Must(os.UserConfigDir()), "opendeploy"))
	} else if dir := os.Getenv("OPENDEPLOY_DATA_DIR"); Args.Command == CommandSecondary && dir != "" {
		ensureStaticDirs(Args.Command, &StaticConfig, dir)
	} else {
		ensureStaticDirs(Args.Command, &StaticConfig, productionDataDir)
	}
	var w io.WriteCloser
	if Args.Command == CommandNetproxy {
		w = os.Stdout
	} else {
		// Main opendeploy agents (primary, secondary) log into the run-logs tree as deployment 0
		basePath := log.SystemLogBasePath(StaticConfig.LogWALDir)
		w = erru.Must(log.NewSystemLogWriter(basePath))
	}
	logLevel := envu.MustGetOrDefault[slog.Level]("LOG_LEVEL", slog.LevelInfo)
	slog.SetDefault(slog.New(logu.NewJSONLogHandler(w, logLevel)))
}

func WarnIfNotRoot(ctx context.Context) {
	if runtime.GOOS != "linux" || os.Geteuid() == 0 || envu.IsTestBasedOnArgs() {
		return
	}
	slog.WarnContext(ctx, fmt.Sprintf("opendeploy is running as uid %d instead of root; run `sudo %s/bin/opendeploy upgrade` on this node to move its service unit to root", os.Geteuid(), productionDataDir))
}

func ensureStaticDirs(command Command, cfg *StaticConfiguration, dataDir string) {
	cfg.DataDir = dataDir
	cfg.AssetCacheDir = dataDir + "-assets"
	cfg.VolumesDir = dataDir + "-volumes"
	cfg.ReleasesDir = dataDir + "-releases"
	cfg.PrepareOutputDir = dataDir + "-build-logs"
	cfg.LogWALDir = dataDir + "-run-logs"
	cfg.LogArchiveDir = dataDir + "-log-archive"
	cfg.MetricsDir = dataDir + "-metrics"
	cfg.NixStoresDir = dataDir + "-nix"
	cfg.LargeAssetsDir = path.Join(dataDir, "large-assets")
	cfg.GitCacheDir = path.Join(dataDir, "git-cache")
	cfg.GitMetadataDir = path.Join(cfg.GitCacheDir, "metadata")
	cfg.GitWorktreesDir = path.Join(cfg.GitCacheDir, "worktrees")
	cfg.NetproxyDir = path.Join(dataDir, "netproxy")
	cfg.NetproxyStatePath = path.Join(cfg.NetproxyDir, "netstate.pb")
	cfg.ReadinessDir = path.Join(dataDir, "readiness")
	cfg.InstanceSessionsDir = path.Join(dataDir, "instance-sessions")
	cfg.ResolvConfDir = path.Join(dataDir, "resolvconf")
	cfg.TLSDir = path.Join(dataDir, "tls")
	cfg.ACMECacheDir = path.Join(dataDir, ".certs")
	cfg.CtrdNamespace = "opendeploy"
	cfg.CtrdAddress = "/run/opendeploy/containerd.sock"
	if command != CommandPrimary && command != CommandSecondary && command != commandTest {
		return
	}
	fileu.MustEnsureDirWithPerm(cfg.DataDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.AssetCacheDir, 0o700)
	fileu.MustEnsureDirWithPerm(cfg.PrepareOutputDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.LogWALDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.LogArchiveDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.MetricsDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.VolumesDir, 0o700)
	fileu.MustEnsureDirWithPerm(cfg.NixStoresDir, 0o700)
	fileu.MustEnsureDirWithPerm(cfg.ReleasesDir, 0o755)
	fileu.MustEnsureDirWithPerm(cfg.LargeAssetsDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.GitCacheDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.GitMetadataDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.GitWorktreesDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.NetproxyDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.ReadinessDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.InstanceSessionsDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.ResolvConfDir, 0o755)
	fileu.MustEnsureDirWithPerm(cfg.TLSDir, 0o750)
	fileu.MustEnsureDirWithPerm(cfg.ACMECacheDir, 0o700)
}

type StaticConfiguration struct {
	DataDir             string
	AssetCacheDir       string
	LogWALDir           string
	LogArchiveDir       string
	MetricsDir          string
	NixStoresDir        string
	PrepareOutputDir    string
	VolumesDir          string
	ReleasesDir         string
	LargeAssetsDir      string
	GitCacheDir         string
	GitMetadataDir      string
	GitWorktreesDir     string
	NetproxyDir         string
	NetproxyStatePath   string
	ReadinessDir        string
	InstanceSessionsDir string
	ResolvConfDir       string
	TLSDir              string
	ACMECacheDir        string
	CtrdAddress         string
	CtrdNamespace       string

	PrimaryClusterAddr string `env:"OPENDEPLOY_PRIMARY_CLUSTER_ADDR,"` // secondaries only: primary's mTLS cluster address
	NodeInvite         string `env:"OPENDEPLOY_NODE_INVITE,"`          // secondaries only: the link of the node invite the machine asks for enrolment with
	UnderlayAddress    string `env:"OPENDEPLOY_UNDERLAY_ADDRESS,"`     // optional; derived from cluster connectivity when empty

	PasskeyExtraOrigins []string `env:"OPENDEPLOY_PASSKEY_EXTRA_ORIGINS,"`

	NixBuildImage           string `env:"OPENDEPLOY_NIX_BUILD_IMAGE,"`
	NixBuildCABundle        string `env:"OPENDEPLOY_NIX_BUILD_CA_BUNDLE,"`
	NixBuildMemoryMB        int64  `env:"OPENDEPLOY_NIX_BUILD_MEMORY_MB,0"`
	NixBuildCPUs            int    `env:"OPENDEPLOY_NIX_BUILD_CPUS,0"`
	NixBuildPids            int64  `env:"OPENDEPLOY_NIX_BUILD_PIDS,0"`
	NixBuildFileDescriptors int64  `env:"OPENDEPLOY_NIX_BUILD_FILE_DESCRIPTORS,0"`
	NixStoreSizeCapMB       int64  `env:"OPENDEPLOY_NIX_STORE_SIZE_CAP_MB,0"`
	NixStoreResetHours      int    `env:"OPENDEPLOY_NIX_STORE_RESET_HOURS,0"`
}

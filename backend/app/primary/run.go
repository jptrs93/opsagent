package primary

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"log/slog"
	"path/filepath"
	"time"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/secondary"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/backup"
	"github.com/jptrs93/opsagent/backend/app/primary/clusterhandler"
	"github.com/jptrs93/opsagent/backend/app/primary/clusterserver"
	"github.com/jptrs93/opsagent/backend/app/primary/nodepublisher"
	"github.com/jptrs93/opsagent/backend/app/primary/webuihandler"
	"github.com/jptrs93/opsagent/backend/app/primarybootstrap"
	"github.com/jptrs93/opsagent/backend/lib/middleware/clientaddr"
	"github.com/jptrs93/opsagent/backend/lib/middleware/ratelimit"
	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
	"github.com/jptrs93/opsagent/backend/util/version"
	"github.com/klauspost/compress/gzhttp"
	"golang.org/x/sync/errgroup"
	"golang.org/x/time/rate"
)

// ErrRestartRequired signals that listener configuration changed and the
// process supervisor should restart OpenDeploy.
var ErrRestartRequired = errors.New("primary restart required")

func Run(parentCtx context.Context, embeddedFS fs.FS) error {
	parentCtx = logu.AddTag(parentCtx, "Primary")
	ainit.WarnIfNotRoot(parentCtx)
	runtimebin.ReconcileAtStartup(parentCtx)
	lifecycleCtx, cancel := context.WithCancel(parentCtx)
	defer cancel()
	g, ctx := errgroup.WithContext(lifecycleCtx)
	staticFS, err := fs.Sub(embeddedFS, "web/dist")
	if err != nil {
		return fmt.Errorf("creating embedded sub fs: %w", err)
	}
	primaryRuntime, err := newRuntime()
	if err != nil {
		return fmt.Errorf("creating primary runtime: %w", err)
	}
	clusterMaterial, err := pki.LoadPrimary(primaryRuntime.secrets)
	if err != nil {
		return fmt.Errorf("loading cluster TLS material: %w", err)
	}
	initialConfig := primaryRuntime.configService.Snapshot()
	clusterListen := primaryRuntime.configService.MustLoadStringSetting(initialConfig.Settings.Cluster.Listen)
	underlayAddress, err := primarybootstrap.ResolvePrimaryUnderlayAddress(ainit.StaticConfig.UnderlayAddress, clusterListen)
	if err != nil {
		return err
	}
	nodeIdentifier := primaryRuntime.machineID
	nodeID := primaryRuntime.store.Self().ID
	slog.InfoContext(ctx, fmt.Sprintf("opendeploy starting primary version=%v nodeIdentifier=%v", version.Version, nodeIdentifier))
	webUIHandler, err := webuihandler.New(staticFS, primaryRuntime.webUIHandlerDependencies())
	if err != nil {
		return fmt.Errorf("creating web UI handler: %w", err)
	}
	projection, err := nodepublisher.New(primaryRuntime.store)
	if err != nil {
		return fmt.Errorf("creating node publisher: %w", err)
	}
	go projection.Run(ctx)
	primaryRuntime.start(ctx, nodeID)
	assetReconcileDone := primaryRuntime.assets.StartReconciler(ctx)
	backupDone := backup.StartReplication(ctx, backup.Replication{
		Source:  blockSource{primaryRuntime.store},
		Format:  pq.DataModelFormatVersion,
		WorkDir: filepath.Join(ainit.StaticConfig.DataDir, "backup-work"),
		DBPath:  filepath.Join(ainit.StaticConfig.DataDir, "primary.db"),
		Config:  primaryRuntime.configService,
		Secrets: primaryRuntime.secrets,
		Status:  primaryRuntime.backupStatus,
		Assets:  primaryRuntime.assets,
	})
	defer func() {
		cancel()
		<-backupDone
		<-assetReconcileDone
	}()
	clusterHandler := clusterhandler.New(primaryRuntime.store, primaryRuntime.assets, primaryRuntime.github, primaryRuntime.secrets, primaryRuntime.configService.NetworkPrefix(), projection, primaryRuntime.nixStores, primaryRuntime.issuedTLS)
	go clusterHandler.RunEvictionWatch(ctx)
	clusterHandler.Chunks = primaryRuntime.chunks
	clusterHandler.API = func() apigen.ApiEndpoint {
		return apiEndpoint(primaryRuntime.configService, primaryRuntime.secrets, underlayAddress.String())
	}
	webUIHandler.Chunks = primaryRuntime.chunks
	webUIHandler.Cluster = clusterHandler
	webUIHandler.IngressDiagnostics = projection
	// The node of the primary is the runtime of a worker. It reaches the
	// cluster handler over a connection inside the process, and the handler
	// knows it as it knows any node: by its session.
	if err := primaryRuntime.seedLocalNode(nodeID); err != nil {
		return fmt.Errorf("making the database of the primary's node: %w", err)
	}
	go secondary.RunLocal(ctx, secondary.Local{
		Primary:         clusterserver.ServeLocal(ctx, clusterHandler, nodeIdentifier),
		NodeIdentifier:  nodeIdentifier,
		NodeID:          nodeID,
		UnderlayAddress: underlayAddress.String(),
	})
	g.Go(func() error {
		return clusterserver.RunPrimary(ctx, clusterHandler, primaryRuntime.configService, clusterMaterial, initialConfig.Settings.Cluster.Listen)
	})
	middlewares := []apigen.MiddlewareFunc{
		clientaddr.Middleware(),
		ratelimit.PerIP(rate.Limit(40), 100, time.Minute),
		// Discovery is a cheap unauthenticated read every auth page fetches on
		// mount; counting it against the family would spend the burst on page
		// loads rather than credential attempts.
		ratelimit.PerIPAndPrefixExcept("/v1/auth", []string{"/v1/auth/methods"}, rate.Limit(1), 10, time.Minute),
		ratelimit.PerIPAndPrefix("/v1/auth/password/login", rate.Limit(0.2), 10, time.Minute),
		ratelimit.PerIPAndPrefix("/v1/auth/invite/accept", rate.Limit(0.2), 10, time.Minute),
		ratelimit.PerIPAndPrefix("/v1/auth/recovery/redeem", rate.Limit(0.2), 10, time.Minute),
		// Each check of a root key is an Argon2id run of 64 MiB.
		ratelimit.PerIPAndPrefix("/v1/root/", rate.Limit(0.2), 10, time.Minute),
		// The agent-session family is reachable without a credential.
		ratelimit.PerIPAndPrefix("/v1/agent-sessions", rate.Limit(2), 30, time.Minute),
		ratelimit.PerIPAndPrefix("/v1/agent-sessions/instructions", rate.Limit(0.2), 5, time.Minute),
		ratelimit.PerIPAndPrefix("/v1/agent-sessions/request-start", rate.Limit(0.05), 3, 10*time.Minute),
		ratelimit.PerIPAndPrefix("/v1/secrets/generate", rate.Limit(0.1), 10, time.Minute),
		// A request for enrolment is a write that carries no session. A
		// machine makes one, and then asks for its certificate at intervals.
		ratelimit.PerIPAndPrefix("/v1/nodes/enrollments/request", rate.Limit(0.2), 5, time.Minute),
		ratelimit.PerIPAndPrefix("/v1/nodes/enrollments/certificate", rate.Limit(10), 40, time.Minute),
	}
	m := apigen.CreateApiServerMux(webUIHandler, &apigen.MuxConfig{
		VerifyAuth:         webUIHandler.VerifyAuth,
		MaxRequestBodySize: 20_000_000,
		UnaryCompression:   erru.Must(gzhttp.NewWrapper(gzhttp.MinSize(2048))),
		StreamCompression:  erru.Must(gzhttp.NewWrapper(gzhttp.MinSize(0))),
		Middlewares:        middlewares,
	})
	g.Go(func() error { return webUIHandler.WebUI.RunHTTP(ctx, m) })
	g.Go(func() error { return webUIHandler.WebUI.RunHTTPS(ctx, m) })
	g.Go(func() error { return watchServerConfig(ctx, primaryRuntime.configService, initialConfig) })
	err1 := g.Wait()
	err2 := parentCtx.Err()
	return errors.Join(err1, err2)
}

// blockSource is the write log as the backup reads it.
type blockSource struct {
	*state.Engine
}

func (s blockSource) LastBlockSeq() int64 {
	var last int64
	s.View(func() { last = s.Engine.Head().Block.BlockSeq })
	return last
}

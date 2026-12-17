package webuihandler

import (
	"context"
	"errors"
	"io"
	"io/fs"
	"log/slog"
	"mime"
	"net/http"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"

	"github.com/jptrs93/goutil/authu"
	"github.com/jptrs93/goutil/pubsubu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/backup"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/chunks"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/grants"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nixstores"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primary/webui"
	"github.com/jptrs93/opsagent/backend/lib/engine/versionprovider"
	"github.com/jptrs93/opsagent/backend/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type GitSourceProvider interface {
	ListBranches(context.Context, string) ([]string, error)
	ListCommits(context.Context, string, string, int) ([]*apigen.Version, error)
	DiscoverVersions(context.Context, string, string, int) ([]string, string, []*apigen.Version, error)
	DefaultCommit(context.Context, string) (string, string, error)
	ValidateCommit(context.Context, string, string) error
	ValidateNixSource(context.Context, string, string, string) (bool, error)
}

type Handler struct {
	BackupStatus   *backup.StatusPublisher
	secretsUpdates pubsubu.PubSub[apigen.SecretsStatusResponse]
	staticFS       fs.FS
	PasskeyService *authu.PasskeyService[*apigen.User]
	linkPasskeys   linkPasskeys
	AgentSessions  *agentsessions.Service

	agentSessionsOnce sync.Once

	Queries               *pq.Queries
	Store                 *state.Engine
	treeRules             treeRules
	Authz                 *grants.Service
	Assets                *assets.Store
	SystemConfig          *systemconfig.Service
	Config                func() *apigen.ClusterSettings
	WebUI                 *webui.Manager
	GitVersions           GitSourceProvider
	GithubReleaseVersions *versionprovider.GithubReleaseVersionProvider
	GithubCredentials     githubcredentials.Provider
	NixStores             *nixstores.Service

	// Secrets is the primary-only encrypted secrets store. Deployment preparation
	// decrypts referenced secret IDs into the shared RuntimeInputs cache.
	Secrets *secrets.Manager

	// Migration is the storage of the next format this primary keeps.
	Migration *migration.Storage

	// Cluster reaches the nodes over their sessions: the logs and the metrics
	// of a node are read from the node, the node of the primary included.
	Cluster NodeSessions

	Chunks *chunks.Service

	// IngressDiagnostics supplies the ingress evaluation warnings shown per
	// deployment; nil when no publisher is wired (tests).
	IngressDiagnostics IngressDiagnosticsSource
}

// NodeSessions is the sessions of the nodes as the handler asks them. An
// error of a node that has no session is a *clusterhandler.NodeNotConnectedError.
type NodeSessions interface {
	ConnectedNodes() map[uint64]time.Time
	RequestLogs(nodeID uint64, req *apigen.MsgToSecondary) (io.ReadCloser, error)
	RequestLogQuery(ctx context.Context, nodeID uint64, req *apigen.LogQueryRequest) (*apigen.LogQueryResponse, error)
	RequestMetricsQuery(ctx context.Context, nodeID uint64, req *apigen.MetricsQueryRequest) (*apigen.MetricsQueryResponse, error)
	RequestMetricsLatest(ctx context.Context, nodeID uint64) (*apigen.MetricsLatestResponse, error)
	RequestNodeMetricsQuery(ctx context.Context, nodeID uint64, req *apigen.NodeMetricsQueryRequest) (*apigen.NodeMetricsQueryResponse, error)
	RequestNodeMetricsLatest(ctx context.Context, nodeID uint64) (*apigen.NodeMetricsLatestResponse, error)
}

func (h *Handler) agentSessions() *agentsessions.Service {
	h.agentSessionsOnce.Do(func() {
		if h.AgentSessions == nil {
			h.AgentSessions = agentsessions.New(h.Store)
		}
	})
	return h.AgentSessions
}

type IngressDiagnosticsSource interface {
	DiagnosticsSnapshotAndSubscribe() (*apigen.IngressDiagnosticList, <-chan *apigen.IngressDiagnosticList, func())
}

type Dependencies struct {
	BackupStatus          *backup.StatusPublisher
	Store                 *state.Engine
	AgentSessions         *agentsessions.Service
	Assets                *assets.Store
	SystemConfig          *systemconfig.Service
	GitVersions           GitSourceProvider
	GithubReleaseVersions *versionprovider.GithubReleaseVersionProvider
	GithubCredentials     githubcredentials.Provider
	Secrets               *secrets.Manager
	Migration             *migration.Storage
	NixStores             *nixstores.Service
	WebUI                 *webui.Manager
}

func (h *Handler) Get(ctx apigen.Context, request *http.Request, writer http.ResponseWriter) error {
	if h.staticFS == nil {
		return errors.New("static fs is not configured")
	}
	setStaticSecurityHeaders(request, writer)
	assetPath := strings.TrimPrefix(request.URL.Path, "/")
	if assetPath == "" {
		assetPath = "index.html"
	}
	b, err := fs.ReadFile(h.staticFS, assetPath)
	if err != nil {
		if !errors.Is(err, fs.ErrNotExist) {
			return err
		}
		assetPath = "index.html"
		b, err = fs.ReadFile(h.staticFS, assetPath)
		if err != nil {
			return err
		}
	}
	if contentType := mime.TypeByExtension(filepath.Ext(assetPath)); contentType != "" {
		writer.Header().Set("Content-Type", contentType)
	}
	_, err = writer.Write(b)
	return err
}

func setStaticSecurityHeaders(request *http.Request, writer http.ResponseWriter) {
	h := writer.Header()
	h.Set("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'")
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("X-Frame-Options", "DENY")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("Permissions-Policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), bluetooth=()")
	if request.TLS != nil {
		h.Set("Strict-Transport-Security", "max-age=31536000; includeSubDomains")
	}
}

func (h *Handler) GetV1Healthz(ctx apigen.Context, request *http.Request, writer http.ResponseWriter) error {
	writer.Header().Set("Content-Type", "text/plain; charset=utf-8")
	_, err := writer.Write([]byte("OK"))
	return err
}

// New constructs the Web UI handler without starting application services.
func New(staticFS fs.FS, deps Dependencies) (*Handler, error) {
	authzService := grants.Open(deps.Store)
	h := &Handler{
		BackupStatus:  deps.BackupStatus,
		staticFS:      staticFS,
		Store:         deps.Store,
		Queries:       deps.Store.Queries(),
		AgentSessions: deps.AgentSessions,
		Authz:         authzService,
		Assets:        deps.Assets,
		SystemConfig:  deps.SystemConfig,
		Config: func() *apigen.ClusterSettings {
			settings := deps.SystemConfig.Snapshot().Settings
			return &settings
		},
		WebUI:                 deps.WebUI,
		GitVersions:           deps.GitVersions,
		GithubReleaseVersions: deps.GithubReleaseVersions,
		GithubCredentials:     deps.GithubCredentials,
		Secrets:               deps.Secrets,
		Migration:             deps.Migration,
		NixStores:             deps.NixStores,
	}
	h.secretsUpdates.Notify(h.secretsStatus())
	if err := h.initPasskeyService(); err != nil {
		// A relying-party configuration the WebAuthn library rejects must not
		// take the whole UI down while passwords still sign in: passkeys
		// become unavailable and the login page says so.
		if h.requirePasskey() {
			return nil, err
		}
		slog.Error("passkeys unavailable: relying-party configuration rejected", "err", err)
		h.PasskeyService = nil
	}
	return h, nil
}

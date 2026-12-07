// Package secondary wires the runtime of a node: its core (package core),
// which follows the primary and holds the database, and its reconciler
// (package reconciler), which programs the machine. They meet through the
// values of package contract.
package secondary

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/app/secondary/core"
	"github.com/jptrs93/opsagent/backend/app/secondary/reconciler"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
	"github.com/jptrs93/opsagent/backend/util/certu"
	"github.com/jptrs93/opsagent/backend/util/version"
)

// Run runs a worker. A machine with no cluster certificate enrols first.
func Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "Secondary")
	cfg := ainit.StaticConfig
	slog.InfoContext(ctx, fmt.Sprintf("opendeploy secondary booting version=%v dataDir=%v", version.Version, cfg.DataDir))
	if core.EvictedMarkerExists(cfg.DataDir) {
		slog.ErrorContext(ctx, "this node was evicted from the cluster and will not start; reinstall the secondary to enroll a new identity")
		<-ctx.Done()
		return
	}
	ainit.WarnIfNotRoot(ctx)
	runtimebin.ReconcileAtStartup(ctx)
	if cfg.PrimaryClusterAddr == "" {
		panic("OPENDEPLOY_PRIMARY_CLUSTER_ADDR must be set when running secondary")
	}
	caPath, certPath, keyPath := certu.SecondaryTLSPaths(cfg.TLSDir)
	if !certu.SecondaryTLSMaterialExists(caPath, certPath, keyPath) {
		if cfg.NodeInvite == "" {
			panic("OPENDEPLOY_NODE_INVITE must be set before secondary enrollment")
		}
		slog.InfoContext(ctx, "secondary cluster certs missing; starting enrollment")
		observer := &reconciler.Observer{DataDir: cfg.DataDir, UnderlayAddress: cfg.UnderlayAddress, UnderlayTarget: cfg.PrimaryClusterAddr}
		err := core.Enroll(ctx, core.EnrollmentConfig{
			Invite:            cfg.NodeInvite,
			DataDir:           cfg.DataDir,
			ClusterCAPath:     caPath,
			ClusterCertPath:   certPath,
			ClusterKeyPath:    keyPath,
			OpendeployVersion: version.Version,
			Facts:             observer.Observe,
		})
		if errors.Is(err, core.ErrEnrollmentClosed) {
			slog.ErrorContext(ctx, "secondary enrollment ended and this node will not start", "err", err)
			<-ctx.Done()
			return
		}
		if ctx.Err() != nil {
			return
		}
		if err != nil {
			panic(fmt.Sprintf("secondary enrollment: %v", err))
		}
	}
	nodeIdentifier := certu.MustCertLoadCommonName(certPath)
	slog.InfoContext(ctx, fmt.Sprintf("opendeploy starting secondary version=%v nodeIdentifier=%v clusterAddr=%v", version.Version, nodeIdentifier, cfg.PrimaryClusterAddr))
	run(ctx, core.Config{
		TLS:                certu.MustLoadTLSConfig(caPath, certPath, keyPath),
		ClusterCertPath:    certPath,
		ClusterKeyPath:     keyPath,
		PrimaryClusterAddr: cfg.PrimaryClusterAddr,
		NodeIdentifier:     nodeIdentifier,
		DataDir:            cfg.DataDir,
	}, cfg.UnderlayAddress, cfg.PrimaryClusterAddr)
}

// Local is the node of a primary: what a worker reads from its enrolment and
// its certificate, as the primary states it of its own node.
type Local struct {
	// Primary reaches the cluster handler of the process
	// (clusterserver.ServeLocal).
	Primary         *http.Client
	NodeIdentifier  string
	NodeID          uint64
	UnderlayAddress string
}

// RunLocal runs the node of a primary in the process of the primary. It is
// the runtime of a worker: it holds a database of its own, takes what it
// runs from the projection the primary sends it, and states its statuses to
// the primary as writes. It differs from a worker in the connection alone,
// which takes no socket and no certificate, so it is not enrolled and renews
// no certificate. It runs until ctx ends.
func RunLocal(ctx context.Context, l Local) {
	ctx = logu.AddTag(ctx, "Node")
	cfg := ainit.StaticConfig
	run(ctx, core.Config{
		Primary:        l.Primary,
		MachineKey:     heldMachineKey{Path: filepath.Join(cfg.DataDir, machinekey.FileName)},
		NodeIdentifier: l.NodeIdentifier,
		NodeID:         l.NodeID,
		DataDir:        cfg.DataDir,
	}, l.UnderlayAddress, "")
}

// run opens the core, starts the reconciler and follows the primary. It
// runs forever; a fatal failure panics and the service manager restarts the
// process.
func run(ctx context.Context, cc core.Config, underlayAddress, underlayTarget string) {
	cfg := ainit.StaticConfig
	c := core.Open(ctx, cc)
	p := c.Provided()
	rc := reconciler.Config{
		NodeIdentifier:    cc.NodeIdentifier,
		DataDir:           cfg.DataDir,
		GitCacheDir:       cfg.GitCacheDir,
		ReleasesDir:       cfg.ReleasesDir,
		NetproxyStatePath: cfg.NetproxyStatePath,
		UnderlayAddress:   underlayAddress,
		UnderlayTarget:    underlayTarget,
		Report:            c.Report,
		Assets:            p.Assets,
		Secrets:           p.Secrets,
		PlainValues:       p.PlainValues,
		IssuedTLS:         p.IssuedTLS,
		GithubCredentials: p.GithubCredentials,
		AcmeWrites:        p.AcmeWrites,
		Metrics:           p.Metrics,
		NodeMetrics:       p.NodeMetrics,
	}
	if p.InputPersistence != nil {
		rc.InputPersistence = p.InputPersistence
	}
	c.Run(ctx, reconciler.Start(ctx, rc))
}

// heldMachineKey is the machine key of a primary as its node reads it. The
// key is the primary's: it wraps the keys of the secret store, so the node
// never establishes one.
type heldMachineKey struct{ Path string }

func (k heldMachineKey) Load() ([]byte, error) { return os.ReadFile(k.Path) }

func (k heldMachineKey) Establish() ([]byte, error) {
	return nil, fmt.Errorf("the machine key of a primary is not established by its node")
}

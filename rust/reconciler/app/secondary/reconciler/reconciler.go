// Package reconciler programs the machine of a node towards the desired
// state its core hands it. Host applies the profile and installs the
// dependencies of the capabilities, on every node. Reconciler runs the
// containers capability: the containers, the network, the files of
// opendeploy-net, the ACME orders, the volumes and the collection of
// metrics. Neither holds a database. Each reports what it does as statuses.
package reconciler

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strconv"
	"sync"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/ainit"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/app/netproxy"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/acmenode"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/nixdocker"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/nixstore"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/runner"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/metrics"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netaudit"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netmapstate"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/noderesources"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodesoftware"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/repo/git"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/wgkey"
)

type Config struct {
	NodeIdentifier    string
	DataDir           string
	GitCacheDir       string
	NetproxyStatePath string
	// Report receives every status. The statuses of an instance arrive in
	// the order they were written.
	Report func(apigen.ReconcilerStatus)

	// What the core provides behind an interface until the runtime inputs,
	// the ACME reports and the data component go through the contract.
	Assets            runtimeinputs.AssetProvider
	Secrets           runtimeinputs.SecretProvider
	PlainValues       runtimeinputs.PlainValueProvider
	InputPersistence  runtimeinputs.Persistence
	GithubCredentials githubcredentials.Provider
	AcmeWrites        acmenode.Primary
	Metrics           metrics.Consumer
}

type Reconciler struct {
	ctx context.Context
	cfg Config

	instances *instances
	nets      *netmapstate.Holder
	acme      *acmenode.Holder
	acmeNode  *acmenode.Node
	inputs    *runtimeinputs.RuntimeInputs
	volumes   *runner.VolumeSweeper
	nix       *nixdocker.Preparer
	releases  *opendeployrelease.Preparer
	software  *software

	// statusMu guards the version of the node's entity the last desired
	// state carried and the last status of the node that was reported.
	statusMu    sync.Mutex
	nodeVersion uint32
	nodeStatus  []byte

	// mu serialises Apply.
	mu         sync.Mutex
	started    bool
	nodeID     uint64
	pendingNix []apigen.NixStoreResetItem
}

// Start makes the reconciler. It does nothing on the machine until Apply
// hands it its first snapshot.
func Start(ctx context.Context, cfg Config) *Reconciler {
	ctx = logu.AddTag(ctx, "Reconciler")
	r := &Reconciler{
		ctx:  ctx,
		cfg:  cfg,
		nets: netmapstate.NewHolder(),
		acme: acmenode.NewHolder(),
	}
	r.releases = &opendeployrelease.Preparer{}
	r.software = &software{changed: r.reportNodeStatus}
	r.instances = newInstances(func(st apigen.InstanceStatus, config *apigen.DeploymentRecord) {
		cfg.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{Instance: &st}})
		if st.InstanceID == nodesoftware.NetproxyInstanceID {
			r.software.proxyStatus(st, config)
		}
	})
	// WireGuard is the only cross-node transport, so a key failure stops
	// the node. The key is held in memory here and programmed with the
	// network of the first snapshot.
	key, err := wgkey.LoadOrGenerate(cfg.DataDir)
	if err != nil {
		panic(fmt.Sprintf("loading WireGuard node key: %v", err))
	}
	network.Default.SetWGPrivateKey(key.Private)
	// A failure to read the persisted runtime inputs is not fatal: the
	// inputs start empty and are fetched again.
	inputs, err := runtimeinputs.NewPersistent(cfg.Assets, cfg.Secrets, cfg.PlainValues, cfg.InputPersistence)
	if err != nil {
		slog.WarnContext(ctx, "loading persisted runtime inputs failed; they will be refetched from the primary", "err", err)
	}
	r.inputs = inputs
	r.nix = nixdocker.New(git.NewManager(cfg.GitCacheDir, cfg.GithubCredentials))
	r.volumes = runner.NewVolumeSweeper(r.instances)
	runner.DefaultVolumes = r.volumes
	r.acmeNode = &acmenode.Node{
		Holder:         r.acme,
		Primary:        cfg.AcmeWrites,
		DirectoryURL:   acmenode.DirectoryURL(),
		AccountKeyPath: filepath.Join(cfg.DataDir, acmenode.AccountKeyFileName),
	}
	return r
}

// Apply takes a desired state. Before its first snapshot the reconciler
// keeps only the Nix store resets, which it applies with that snapshot.
func (r *Reconciler) Apply(d apigen.DesiredState) {
	r.apply(d, nil)
}

// ApplySnapshot takes the Rust core's full network and independent ingress
// at one block. An empty set withdraws all routes.
func (r *Reconciler) ApplySnapshot(d apigen.DesiredState, ingress []netmapstate.Ingress, proxy opendeployrelease.Release) {
	r.releases.Want(proxy)
	r.software.want(proxy.Version)
	r.apply(d, ingress)
}

func (r *Reconciler) apply(d apigen.DesiredState, ingress []netmapstate.Ingress) {
	r.mu.Lock()
	defer r.mu.Unlock()
	ctx := r.ctx
	if d.Evicted {
		r.evict(ctx)
		return
	}
	if !r.started {
		r.pendingNix = append(r.pendingNix, d.NixStoreResets...)
		if !d.Snapshot {
			return
		}
		prefix, err := network.ParsePrefix(d.Prefix)
		if err != nil {
			panic(fmt.Sprintf("the first snapshot states no cluster prefix: %v", err))
		}
		r.nodeID, r.acmeNode.NodeID = d.NodeID, d.NodeID
		network.Default.SetPrefix(prefix)
		network.Default.SetNodeID(int32(d.NodeID))
		d.NixStoreResets = r.pendingNix
		r.pendingNix = nil
	}
	if d.Snapshot {
		slog.InfoContext(ctx, fmt.Sprintf("applying a snapshot blockSeq=%d instances=%d stored=%v", d.BlockSeq, len(d.Instances), d.Stored))
	} else {
		for i := range d.Instances {
			item := &d.Instances[i]
			slog.InfoContext(ctx, fmt.Sprintf("applying an instance update blockSeq=%d version=%d targetState=%v",
				d.BlockSeq, item.Config.Version(), item.Instance.State),
				"instance_id", item.Instance.ID, "dep", item.Instance.Deployment.DeploymentID)
		}
	}
	if d.Live.Present {
		r.volumes.SetLive(d.Live.Value.Live)
	}
	if finalized := r.instances.apply(d.Instances, d.Snapshot); len(finalized) > 0 {
		slog.InfoContext(ctx, fmt.Sprintf("finalizing instances absent from the snapshot ids=%v", finalized))
	}
	if d.Snapshot || len(d.Instances) > 0 {
		r.volumes.Kick()
	}
	if d.Net.Present {
		net := &netmapstate.Snapshot{NodeNet: &d.Net.Value, Ingress: ingress}
		applied := applyNet(ctx, d.BlockSeq, net, int32(r.nodeID), r.nets, network.Default.ApplyRemote)
		r.cfg.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{Net: applied}})
	}
	if d.Acme.Present {
		r.acme.Set(d.Acme.Value.Attempts, d.Acme.Value.Live)
	}
	if d.SessionEnded {
		r.acme.EndSession()
	}
	for _, item := range d.NixStoreResets {
		nixstore.Default().RequestReset(item.Repo, item.RequestedAt)
	}
	if d.NodeVersion != 0 {
		r.statusMu.Lock()
		r.nodeVersion = d.NodeVersion
		r.statusMu.Unlock()
		r.reportNodeStatus()
	}
	if !r.started {
		r.started = true
		r.startLoops(ctx)
	}
}

// applyNet holds the network of a desired state and programs it for the
// node local. The prefix of a node is fixed by its first snapshot, so a
// network under another prefix is neither held nor programmed.
func applyNet(ctx context.Context, blockSeq int64, net *netmapstate.Snapshot, local int32, nets *netmapstate.Holder, program func(network.Remote) error) *apigen.NetApplied {
	applied := &apigen.NetApplied{BlockSeq: blockSeq}
	remote, err := network.RemoteOf(net.NodeNet, local)
	if err == nil {
		if configured, ok := network.Default.PrefixValue(); ok && remote.Topology.Prefix != configured {
			err = fmt.Errorf("the cluster prefix %s of the projection does not match the configured prefix %s", remote.Topology.Prefix, configured)
		}
	}
	if err != nil {
		applied.Err = err.Error()
		slog.WarnContext(ctx, fmt.Sprintf("the network of blockSeq=%d is left as it was: %s", blockSeq, applied.Err))
		return applied
	}
	nets.Set(net)
	if err := program(remote); err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("programming the network of blockSeq=%d failed", blockSeq), "err", err)
		applied.Err = err.Error()
	}
	return applied
}

// startLoops starts what acts on the machine, once the first snapshot is
// held.
func (r *Reconciler) startLoops(ctx context.Context) {
	prepareMemoryOrder(ctx)
	go r.acmeNode.Run(ctx)
	certsHeld := make(chan struct{}, 1)
	go runCertSecretFetch(ctx, r.instances, r.inputs, r.acme, r.nets, certsHeld)
	go netproxy.NetStateWriter{
		Store:          r.instances,
		NodeIdentifier: r.cfg.NodeIdentifier,
		Path:           r.cfg.NetproxyStatePath,
		Certs:          r.inputs,
		Acme:           r.acme,
		Nets:           r.nets,
		CertsHeld:      certsHeld,
		Served:         r.acmeNode.Served,
	}.Run(ctx)
	go netaudit.Run(ctx, network.Default, netaudit.DefaultInterval)
	go r.nix.RunMaintenance(ctx)
	go metrics.Default.Run(ctx, metrics.DefaultInterval, r.cfg.Metrics)
	go metrics.Default.RunVolumes(ctx, ainit.StaticConfig.VolumesDir, r.volumes.Holders)
	go runRuntimeInputRetention(ctx, r.instances, r.inputs, r.acme, r.nets)
	go r.volumes.Run(ctx)
	runner.SweepForeignContainers(ctx, r.instances)
	engine.DeploymentOperator{
		GithubCredentials: r.cfg.GithubCredentials,
		Store:             r.instances,
		OpendeployRelease: r.releases,
		NixDocker:         r.nix,
		RuntimeInputs:     r.inputs,
	}.RunAll()
}

// prepareMemoryOrder sets what the kernel takes last when the node runs out
// of memory, and makes the groups the containers stand under. The agent is
// killed after every container: a container states its own score, and what
// the agent starts on the host inherits the score of the agent.
func prepareMemoryOrder(ctx context.Context) {
	if err := os.WriteFile("/proc/self/oom_score_adj", []byte(strconv.Itoa(noderesources.OOMScoreAgent)), 0o644); err != nil {
		slog.ErrorContext(ctx, "setting the OOM score of the agent failed", "err", err)
	}
	if err := ctrd.Cgroups.Ensure(); err != nil {
		slog.ErrorContext(ctx, "preparing the cgroups of the containers failed", "err", err)
	}
}

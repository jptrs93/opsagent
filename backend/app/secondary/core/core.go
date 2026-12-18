// Package core is the core of a node. It holds the connection to the
// primary, the projection it follows and stores, the statuses it numbers
// and states, enrolment, the certificate of the node, the runtime inputs
// sealed under the machine key, and the data component: the storage of logs
// and metrics, their queries and the archive. It hands the reconciler a
// desired state and takes statuses back, the messages of the node contract
// (api-contract/model_node_contract.proto).
package core

import (
	"context"
	"crypto/tls"
	"fmt"
	"log/slog"
	"maps"
	"net/http"
	"path/filepath"
	"slices"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/secondary/core/localinputs"
	"github.com/jptrs93/opsagent/backend/lib/chunkarchive"
	"github.com/jptrs93/opsagent/backend/lib/founding"
	"github.com/jptrs93/opsagent/backend/lib/inproc"
	"github.com/jptrs93/opsagent/backend/lib/log"
	"github.com/jptrs93/opsagent/backend/lib/log/logmanager"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/lib/metrics"
	"github.com/jptrs93/opsagent/backend/lib/metrics/metricstore"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

// DBName is the file of the database of a node in its data directory.
const DBName = "secondary.db"

// bootSyncTimeout bounds how long a starting node waits for the primary's
// first snapshot. Past it the core hands the reconciler the snapshot of the
// tree it stored, so a node the primary cannot reach runs what it ran.
const bootSyncTimeout = 15 * time.Second

type Config struct {
	// TLS, the certificate paths and PrimaryClusterAddr are those of a
	// worker, which reaches the primary over the network. The node of a
	// primary has Primary in their place.
	TLS                *tls.Config
	ClusterCertPath    string
	ClusterKeyPath     string
	PrimaryClusterAddr string
	// Primary is the client of the node of a primary: it reaches the cluster
	// handler inside the process. MachineKey is the machine key of the
	// primary, which the node reads and does not establish.
	Primary        *http.Client
	MachineKey     machinekey.Provider
	NodeIdentifier string
	// NodeID is that of the node of a primary. A worker reads the id it
	// stored at enrolment.
	NodeID  uint64
	DataDir string
}

// Reconciler is the one way into the reconciler.
type Reconciler interface {
	Apply(apigen.DesiredState)
}

// Provided is what the core gives the reconciler behind an interface until
// it goes through the contract: the fetches of the runtime inputs and their
// sealed copies, the GitHub credentials, the writes of the ACME reports and
// the stores of the metrics collected. InputPersistence is nil when the
// machine key could not be read.
type Provided struct {
	Assets            *PrimaryAssetProvider
	Secrets           *PrimarySecretProvider
	PlainValues       *PrimaryPlainValueProvider
	InputPersistence  *localinputs.Store
	GithubCredentials *PrimaryGithubCredentialsProvider
	AcmeWrites        *SessionWrites
	Metrics           *metricstore.Store
	NodeMetrics       *metricstore.NodeStore
}

type Core struct {
	ctx      context.Context
	cfg      Config
	nodeID   uint64
	store    *state.Service
	client   *http.Client
	url      string
	certs    *clusterCertManager
	provided Provided
	logs     *logmanager.Manager
	// align hands the log manager the instances of the view.
	align func([]apigen.InstanceState)
	// writes states the writes of the node that wait for their answer.
	writes *SessionWrites
	// sessions answers the containers that ask for a session of a service
	// account.
	sessions *instanceSessions

	reconciler Reconciler

	signingPublicKey []byte

	// factsHeld is closed once the reconciler has reported the facts of the
	// node: a session states them in its hello.
	factsHeld chan struct{}
	factsOnce sync.Once

	// sessMu guards the facts, the open session and the last network status.
	sessMu    sync.Mutex
	facts     apigen.NodeFacts
	sess      *session
	netStatus *apigen.NetMapStatus
	// nodeStatus is the last status the reconciler reported of its
	// reconciliation, nil until it reported one.
	nodeStatus *apigen.NodeReportedStatus
	persisted  int64

	statusMu      sync.Mutex
	statusPending map[uint64]struct{}
	statusWake    chan struct{}

	// applyMu serialises the desired states handed to the reconciler.
	applyMu        sync.Mutex
	primaryApplied bool
	// software is the software the node's own entity states and nodeVersion
	// the version of that entity, guarded by applyMu. Every desired state
	// carries the version.
	software    apigen.Maybe[apigen.NodeSoftware]
	nodeVersion uint32
	// profile is the profile the node references with its version, guarded
	// by applyMu. Every desired state carries it.
	profile         apigen.Maybe[apigen.DesiredProfile]
	primarySnapshot chan struct{}

	// view is every instance of the desired state with its latest status.
	// The log manager and the streams of prepare output read it.
	viewMu sync.Mutex
	view   map[uint64]apigen.InstanceState
}

// Open opens the database of the node and starts the data component. It
// panics on a worker whose database holds no node id.
func Open(ctx context.Context, cfg Config) *Core {
	ctx = logu.AddTag(ctx, "Core")
	store := state.Open(filepath.Join(cfg.DataDir, DBName))
	nodeID := cfg.NodeID
	if nodeID == 0 {
		id, ok := store.NodeID()
		if !ok {
			panic("the database of this node holds no node id; reinstall the secondary to enroll a new identity")
		}
		nodeID = id
	}
	log.SetSystemLogNode(int32(nodeID))
	c := newCore(ctx, cfg, store, nodeID)
	c.client, c.url = cfg.Primary, inproc.URL
	machineKey := cfg.MachineKey
	if cfg.Primary == nil {
		certs, err := newClusterCertManager(cfg.ClusterCertPath, cfg.ClusterKeyPath)
		if err != nil {
			slog.WarnContext(ctx, "loading cluster cert for renewal failed; certificate renewal is disabled", "err", err)
		} else {
			cfg.TLS.GetClientCertificate = certs.getClientCertificate
			c.certs = certs
		}
		c.client, c.url = newPrimaryHTTPClient(cfg.TLS, certu.PrimaryServerName), "https://"+cfg.PrimaryClusterAddr
		machineKey = &machinekey.File{Path: filepath.Join(cfg.DataDir, machinekey.FileName)}
		if seed, err := founding.EstablishNodeKey(cfg.DataDir); err != nil {
			slog.ErrorContext(ctx, "establishing the signing key of the node failed; the node states none and cannot be migrated", "err", err)
		} else {
			c.signingPublicKey = founding.NodeSigningPublicKey(seed)
		}
	}
	c.provided = Provided{
		Assets:            NewPrimaryAssetProvider(c.url, c.client),
		Secrets:           NewPrimarySecretProvider(c.url, c.client),
		PlainValues:       NewPrimaryPlainValueProvider(c.url, c.client),
		GithubCredentials: NewPrimaryGithubCredentialsProvider(c.url, c.client),
		AcmeWrites:        c.writes,
	}
	// A node that reboots while the primary is unreachable still resolves
	// every secret and plain value its workloads need from the sealed
	// copies. Without the machine key they are fetched on every start.
	if inputs, err := localinputs.Open(ctx, store, machineKey); err != nil {
		slog.WarnContext(ctx, "opening local runtime input store failed; runtime inputs will be fetched from the primary on every restart", "err", err)
	} else {
		c.provided.InputPersistence = inputs
	}
	metricstore.Default = metricstore.Start(ctx, ainit.StaticConfig.MetricsDir, int32(nodeID))
	metricstore.Default.Volumes = metrics.Default.Volumes
	metricstore.DefaultNode = metricstore.StartNode(ctx, metricstore.NodeDir(ainit.StaticConfig.MetricsDir), int32(nodeID))
	c.provided.Metrics, c.provided.NodeMetrics = metricstore.Default, metricstore.DefaultNode
	c.logs = logmanager.StartManager(ctx)
	c.align = c.logs.Align
	go (&chunkarchive.Archiver{
		NodeID:     int32(nodeID),
		MetricsDir: ainit.StaticConfig.MetricsDir,
		Logs:       c.logs,
		Registry:   newPrimaryChunkRegistry(c.url, c.client),
	}).Run(ctx)
	return c
}

func newCore(ctx context.Context, cfg Config, store *state.Service, nodeID uint64) *Core {
	writes := &SessionWrites{}
	return &Core{
		ctx:             ctx,
		cfg:             cfg,
		nodeID:          nodeID,
		store:           store,
		writes:          writes,
		sessions:        newInstanceSessions(ctx, ainit.StaticConfig.InstanceSessionsDir, nodeID, writes),
		factsHeld:       make(chan struct{}),
		statusPending:   make(map[uint64]struct{}),
		statusWake:      make(chan struct{}, 1),
		primarySnapshot: make(chan struct{}),
		view:            make(map[uint64]apigen.InstanceState),
	}
}

func (c *Core) NodeID() uint64     { return c.nodeID }
func (c *Core) Provided() Provided { return c.provided }

// Run waits for the facts of the node, then follows the primary until ctx
// ends or the node is evicted. A node that holds no snapshot of the primary
// when the boot timeout passes hands the reconciler the snapshot of the
// tree it stored.
func (c *Core) Run(ctx context.Context, r Reconciler) {
	c.reconciler = r
	if c.certs != nil {
		go runClusterCertRenewal(ctx, c.certs, c.url, c.client)
	}
	select {
	case <-c.factsHeld:
	case <-ctx.Done():
		return
	}
	go func() {
		select {
		case <-c.primarySnapshot:
		case <-time.After(bootSyncTimeout):
			c.applyStored(ctx)
		case <-ctx.Done():
		}
	}()
	c.runPrimaryConnLoop(ctx)
}

// Report takes a status from the reconciler.
func (c *Core) Report(status apigen.ReconcilerStatus) {
	st := status.Value
	switch {
	case st.Instance != nil:
		c.store.WriteStatus(*st.Instance)
		c.viewMu.Lock()
		if held, ok := c.view[st.Instance.InstanceID]; ok {
			held.Status = apigen.Some(*st.Instance)
			c.view[st.Instance.InstanceID] = held
		}
		c.alignLogsLocked()
		c.viewMu.Unlock()
		if st.Instance.InstanceID == nodesoftware.NetproxyInstanceID {
			return
		}
		c.statusMu.Lock()
		c.statusPending[st.Instance.InstanceID] = struct{}{}
		c.statusMu.Unlock()
		select {
		case c.statusWake <- struct{}{}:
		default:
		}
	case st.Net != nil:
		c.sessMu.Lock()
		status := apigen.NetMapStatus{PersistedBlockSeq: c.persisted, ReconciliationError: st.Net.Err}
		if st.Net.Err == "" {
			status.AppliedBlockSeq = st.Net.BlockSeq
		}
		c.netStatus = &status
		sess := c.sess
		c.sessMu.Unlock()
		if sess != nil {
			sess.out.Send(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(status)})
		}
	case st.Node != nil:
		c.sessMu.Lock()
		c.facts = *st.Node
		sess := c.sess
		c.sessMu.Unlock()
		c.factsOnce.Do(func() { close(c.factsHeld) })
		if sess != nil {
			sess.reporter.observed()
		}
	case st.NodeStatus != nil:
		c.sessMu.Lock()
		c.nodeStatus = st.NodeStatus
		sess := c.sess
		c.sessMu.Unlock()
		if sess != nil {
			sess.node.changed()
		}
	}
}

// takeStatusesPending returns the instances whose status changed since the
// last call.
func (c *Core) takeStatusesPending() []uint64 {
	c.statusMu.Lock()
	defer c.statusMu.Unlock()
	ids := slices.Collect(maps.Keys(c.statusPending))
	clear(c.statusPending)
	return ids
}

func (c *Core) alignLogsLocked() {
	c.align(slices.Collect(maps.Values(c.view)))
}

// alignLocked hands the view to the log manager and to the session
// listeners. The reconciler mounts the session directory of an instance
// into its container, so the directory is made before the desired state
// that holds the instance is handed over.
func (c *Core) alignLocked() {
	items := slices.Collect(maps.Values(c.view))
	c.align(items)
	c.sessions.Align(items)
}

// viewOf returns the instances of the desired state with their latest
// status.
func (c *Core) viewOf() []apigen.InstanceState {
	c.viewMu.Lock()
	defer c.viewMu.Unlock()
	return slices.Collect(maps.Values(c.view))
}

// desired makes the instances of a desired state from those of the tree,
// each with the latest status the node holds of it, and updates the view.
func (c *Core) desired(rows []apigen.NodeInstance, snapshot bool) []apigen.InstanceState {
	out := make([]apigen.InstanceState, len(rows))
	c.viewMu.Lock()
	defer c.viewMu.Unlock()
	if snapshot {
		clear(c.view)
	}
	for i := range rows {
		out[i] = apigen.InstanceState{Instance: rows[i].Instance, Config: rows[i].Config}
		if st, ok := c.store.LatestStatus(rows[i].Instance.ID); ok {
			out[i].Status = apigen.Some(st)
		}
		if out[i].Instance.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			delete(c.view, out[i].Instance.ID)
			continue
		}
		c.view[out[i].Instance.ID] = out[i]
	}
	c.alignLocked()
	return out
}

// applyStored hands the reconciler the snapshot of the tree the node
// stored, unless a snapshot of the primary came first. Such a snapshot
// gives no live deployments, and its ACME attempts run no order.
func (c *Core) applyStored(ctx context.Context) {
	c.applyMu.Lock()
	defer c.applyMu.Unlock()
	if c.primaryApplied {
		return
	}
	held, ok, err := c.store.StoredProjectionTree(c.nodeID)
	if err != nil {
		slog.ErrorContext(ctx, "reading the stored projection failed; the node waits for the primary", "err", err)
		return
	}
	if !ok {
		slog.WarnContext(ctx, fmt.Sprintf("no primary snapshot after %s and no stored projection; the node waits for the primary", bootSyncTimeout))
		return
	}
	d, rows, err := storedDesired(held, c.nodeID)
	if err != nil {
		slog.ErrorContext(ctx, "the stored projection does not read; the node waits for the primary", "err", err)
		return
	}
	slog.WarnContext(ctx, fmt.Sprintf("no primary snapshot after %s; starting from the stored projection blockSeq=%d", bootSyncTimeout, held.BlockSeq))
	node, _ := projection.NodeOf(held.Tree, c.nodeID)
	var proxy []apigen.NodeInstance
	d.Software, proxy = c.softwareOf(node, true)
	d.Instances = c.desired(append(rows, proxy...), true)
	profile, err := projection.ProfileOf(held.Tree, c.nodeID)
	if err != nil {
		slog.ErrorContext(ctx, "the profile of the stored projection does not read; the machine keeps the profile it applied", "err", err)
		return
	}
	c.profile = apigen.FromPtr(profile)
	c.sessMu.Lock()
	c.persisted = held.BlockSeq
	c.sessMu.Unlock()
	c.hand(d)
}

func (c *Core) tell(d apigen.DesiredState) {
	c.applyMu.Lock()
	defer c.applyMu.Unlock()
	c.hand(d)
}

// A desired state with no profile tells the reconciler that the node
// references none, and the reconciler then removes the SSH keys and the
// sudo file it wrote.
func (c *Core) hand(d apigen.DesiredState) {
	d.Profile, d.NodeVersion = c.profile, c.nodeVersion
	c.reconciler.Apply(d)
}

func storedDesired(held *projection.Received, nodeID uint64) (apigen.DesiredState, []apigen.NodeInstance, error) {
	prefix, err := projection.ClusterPrefix(held.Tree)
	if err != nil {
		return apigen.DesiredState{}, nil, err
	}
	rows, err := projection.Assigned(held.Tree, nodeID)
	if err != nil {
		return apigen.DesiredState{}, nil, err
	}
	attempts, err := projection.ReadAcme(held.Tree)
	if err != nil {
		return apigen.DesiredState{}, nil, err
	}
	net, err := projection.ReadNet(held.Tree, nodeID, held.Scope, held.BlockSeq)
	if err != nil {
		return apigen.DesiredState{}, nil, err
	}
	return apigen.DesiredState{
		BlockSeq: held.BlockSeq,
		Snapshot: true,
		Stored:   true,
		NodeID:   nodeID,
		Prefix:   prefix.Bytes(),
		Net:      apigen.Some(*net),
		Acme:     apigen.Some(apigen.DesiredAcme{Attempts: attempts}),
	}, rows, nil
}

// softwareOf takes the node's own entity with its version, and returns the
// software it states for a desired state with the instance of the proxy: on
// a snapshot, and when the release of the proxy changed. A state with no
// software leaves what runs: the software held before stays. The core states
// no status of the proxy's instance to the primary; the reconciler reports
// the proxy in the status of the node.
func (c *Core) softwareOf(node *apigen.NodeEntityLeaf, snapshot bool) (apigen.Maybe[apigen.NodeSoftware], []apigen.NodeInstance) {
	next := c.software
	if node != nil {
		c.nodeVersion = node.Version
		if node.Node.Software.Present {
			next = node.Node.Software
		}
	}
	if !next.Present {
		return next, nil
	}
	changed := !c.software.Present || c.software.Value.Net.Version != next.Value.Net.Version
	c.software = next
	if !snapshot && !changed {
		return next, nil
	}
	return next, []apigen.NodeInstance{nodesoftware.NetproxyInstance(c.nodeID, next.Value.Net.Version)}
}

// applyFrame stores what a frame of the primary changed of the tree and
// hands the reconciler the desired state it derives. It returns an error
// for a frame the node cannot start from, which ends the session.
func (c *Core) applyFrame(ctx context.Context, sess *session, follower *projection.Follower, derived *projection.Derived, tree *projection.Stored) error {
	c.applyMu.Lock()
	defer c.applyMu.Unlock()
	d := apigen.DesiredState{BlockSeq: derived.BlockSeq, Snapshot: derived.Snapshot}
	if derived.Live != nil {
		d.Live = apigen.Some(*derived.Live)
	}
	if derived.Snapshot {
		prefix, err := projection.ClusterPrefix(follower.Held().Tree)
		if err != nil {
			return fmt.Errorf("reading the cluster prefix of the snapshot at block %d: %w", derived.BlockSeq, err)
		}
		d.NodeID, d.Prefix = c.nodeID, prefix.Bytes()
	}
	c.store.WriteProjectionTree(tree)
	c.sessMu.Lock()
	c.persisted = derived.BlockSeq
	c.sessMu.Unlock()
	if derived.AcmeChanged {
		d.Acme = apigen.Some(apigen.DesiredAcme{Attempts: derived.Acme, Live: true})
	}
	if derived.NetChanged {
		net, err := follower.Net()
		if err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("reading the network of the projection blockSeq=%d failed; the network is left as it was", derived.BlockSeq), "err", err)
			status := apigen.NetMapStatus{PersistedBlockSeq: derived.BlockSeq, ReconciliationError: err.Error()}
			c.sessMu.Lock()
			c.netStatus = &status
			c.sessMu.Unlock()
			sess.out.Send(&apigen.MsgToPrimary{NetMapStatus: apigen.Some(status)})
		} else {
			d.Net = apigen.Some(*net)
		}
	}
	var proxy []apigen.NodeInstance
	switch {
	case derived.Snapshot:
		node, _ := projection.NodeOf(follower.Held().Tree, c.nodeID)
		d.Software, proxy = c.softwareOf(node, true)
	case derived.NodeChanged:
		d.Software, proxy = c.softwareOf(derived.Node, false)
	}
	d.Instances = c.desired(append(derived.Instances, proxy...), derived.Snapshot)
	if derived.ProfileChanged {
		c.profile = apigen.FromPtr(derived.Profile)
	}
	c.hand(d)
	if derived.Snapshot && !c.primaryApplied {
		c.primaryApplied = true
		close(c.primarySnapshot)
	}
	return nil
}

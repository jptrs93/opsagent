package logmanager

import (
	"context"
	"fmt"
	"net/http"
	"os"
	"strconv"
	"sync"
	"time"

	"github.com/jptrs93/goutil/contextu"
	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/logdb"
)

var (
	deploymentScanInterval = fileListInterval
	defaultSearchLimit     = 5_000
	defaultSearchWindow    = 12 * time.Hour
	fieldStatsSample       = int64(5_000)
)

type Manager struct {
	ctx           context.Context
	db            *logdb.Queries
	collectors    map[int32]*LogStreamCollector
	mu            sync.Mutex
	scanStopped   chan struct{}
	maintStopped  chan struct{}
	nudge         chan struct{}
	unlinkWG      sync.WaitGroup
	unlinkMu      sync.Mutex
	pendingUnlink map[string]struct{}
	sealSkip      map[int64]bool

	alignMu   sync.Mutex
	producing map[uint64]int32
	scanOnce  sync.Once
}

func newManager(db *logdb.Queries) *Manager {
	return &Manager{
		ctx:           logu.AddTag(context.Background(), "LogManager"),
		db:            db,
		collectors:    map[int32]*LogStreamCollector{},
		scanStopped:   make(chan struct{}),
		maintStopped:  make(chan struct{}),
		nudge:         make(chan struct{}, 1),
		pendingUnlink: map[string]struct{}{},
		sealSkip:      map[int64]bool{},
		producing:     map[uint64]int32{},
	}
}

// StartManager starts the maintenance of the log files at once. The scan
// for new collectors starts with the first Align, so every producer the
// instances name is counted before a collector is made for its deployment.
func StartManager(ctx context.Context) *Manager {
	m := newManager(logdb.Open(logDBPath()))
	m.ctx = logu.AddTag(ctx, "LogManager")
	go m.runMaintenance(ctx)
	return m
}

// Align counts a producer for each instance whose runner is up, and drops
// the producers of the instances that are not. items is every instance of
// the node with its latest status.
func (m *Manager) Align(items []apigen.InstanceState) {
	m.alignMu.Lock()
	m.alignProducers(m.producing, items)
	m.alignMu.Unlock()
	m.scanOnce.Do(func() {
		go func() {
			defer close(m.scanStopped)
			for m.ctx.Err() == nil {
				m.startNewCollectors()
				contextu.Sleep(m.ctx, deploymentScanInterval)
			}
		}()
	})
}

func (m *Manager) alignProducers(producing map[uint64]int32, items []apigen.InstanceState) {
	desired := map[uint64]int32{}
	for _, it := range items {
		switch it.Status.Value.Runner.Value.Status {
		case apigen.RunningStatus_RUNNING_STATUS_STARTING, apigen.RunningStatus_RUNNING_STATUS_RUNNING, apigen.RunningStatus_RUNNING_STATUS_CRASHED:
			desired[it.Instance.ID] = int32(it.Instance.Deployment.DeploymentID)
		}
	}
	for id, dep := range desired {
		if _, ok := producing[id]; !ok {
			producing[id] = dep
			m.AlignCollecting(dep, 1)
		}
	}
	for id, dep := range producing {
		if _, ok := desired[id]; !ok {
			delete(producing, id)
			m.AlignCollecting(dep, -1)
		}
	}
}

func (m *Manager) startNewCollectors() {
	entries, err := os.ReadDir(ainit.StaticConfig.LogWALDir)
	if err != nil {
		return
	}
	for _, e := range entries {
		if !e.IsDir() {
			continue
		}
		id, err := strconv.ParseInt(e.Name(), 10, 32)
		if err != nil {
			continue
		}
		if m.collector(int32(id)) != nil {
			continue
		}
		m.AlignCollecting(int32(id), 0)
	}
}

func (m *Manager) AlignCollecting(deploymentID int32, runningCountChange int) {
	m.mu.Lock()
	c := m.collectors[deploymentID]
	if c == nil {
		c = NewLogStreamCollector(deploymentID, m.db)
		c.onCommit = m.nudgeMaintenance
		m.collectors[deploymentID] = c
	}
	m.mu.Unlock()
	c.AlignCollecting(runningCountChange)
}

func (m *Manager) collector(deploymentID int32) *LogStreamCollector {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.collectors[deploymentID]
}

func (m *Manager) queryCollector(ctx context.Context, deploymentID int32) (*LogStreamCollector, error) {
	if c := m.collector(deploymentID); c != nil {
		return c, nil
	}
	c := NewLogStreamCollector(deploymentID, m.db)
	committed, err := c.loadCommittedMarker(ctx)
	if err != nil {
		return nil, err
	}
	c.liveSpool.Reset(committed)
	return c, nil
}

// Query runs the one-shot structured log query: matching records plus the
// per-level histogram over the full range, the total match count, and
// per-field sampled value stats.
func (m *Manager) Query(ctx context.Context, req *apigen.LogQueryRequest) (*apigen.LogQueryResponse, error) {
	c, err := m.queryCollector(ctx, int32(req.DeploymentID))
	if err != nil {
		return nil, err
	}
	from, till, err := resolveQueryScope(req.TimeStart, req.TimeEnd)
	if err != nil {
		return nil, err
	}
	filters, err := compileFilters(req.Filters)
	if err != nil {
		return nil, err
	}
	limit := int(req.Limit)
	switch {
	case limit < 0:
		limit = 0
	case limit == 0 || limit > defaultSearchLimit:
		limit = defaultSearchLimit
	}
	buckets := int(req.HistogramBuckets)
	if buckets > maxHistogramBuckets {
		buckets = maxHistogramBuckets
	}
	newestFirst := true
	switch req.Order {
	case "", "desc":
	case "asc":
		newestFirst = false
	default:
		return nil, apigen.NewApiErr(fmt.Sprintf("Unknown order %q", req.Order), "invalid_order", http.StatusBadRequest)
	}
	return c.runQuery(ctx, queryParams{
		from:              from,
		till:              till,
		limit:             limit,
		newestFirst:       newestFirst,
		includeRaw:        req.IncludeRaw,
		buckets:           buckets,
		deploymentVersion: int32(req.DeploymentVersion),
		filters:           filters,
	})
}

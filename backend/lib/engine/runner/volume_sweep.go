package runner

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
)

const volumeDeletingSuffix = ".deleting"

var volumeSweepInterval = 5 * time.Minute

var DefaultVolumes *VolumeSweeper

type VolumeSweeper struct {
	root   string
	placed func() map[uint64]uint64
	wake   chan struct{}

	mu      sync.Mutex
	live    map[uint64]uint64
	holders map[uint64]uint64
	known   bool
}

func NewVolumeSweeper(store storage.OperatorStore, predicate storage.InstancePredicate) *VolumeSweeper {
	return newVolumeSweeper(ainit.StaticConfig.VolumesDir, func() map[uint64]uint64 {
		states, _, unsubscribe := store.MustFetchScheduledSnapshotAndSubscribe(predicate)
		unsubscribe()
		placed := make(map[uint64]uint64, len(states))
		for i := range states {
			deployment := states[i].Config.Deployment
			deployment.ID = states[i].Instance.Deployment.DeploymentID
			placed[deployment.ID] = deployment.ResolvedVolumeID()
		}
		return placed
	})
}

func newVolumeSweeper(root string, placed func() map[uint64]uint64) *VolumeSweeper {
	return &VolumeSweeper{root: root, placed: placed, wake: make(chan struct{}, 1)}
}

// SetLive must be called before the node learns of any instance of a
// deployment the set adds; the sweep relies on that order.
func (s *VolumeSweeper) SetLive(pairs []apigen.LiveDeployment) {
	live := make(map[uint64]uint64, len(pairs))
	holders := make(map[uint64]uint64, len(pairs))
	for _, pair := range pairs {
		live[pair.DeploymentID] = pair.VolumeID
		holders[pair.VolumeID] = pair.DeploymentID
	}
	s.mu.Lock()
	s.live, s.holders, s.known = live, holders, true
	s.mu.Unlock()
	s.Kick()
}

func (s *VolumeSweeper) VolumeOf(deploymentID uint64) uint64 {
	s.mu.Lock()
	volume, ok := s.live[deploymentID]
	s.mu.Unlock()
	if ok {
		return volume
	}
	if volume, ok := s.placed()[deploymentID]; ok {
		return volume
	}
	return deploymentID
}

// The returned map is shared with the sweeper and must not be changed.
func (s *VolumeSweeper) Holders() map[uint64]uint64 {
	s.mu.Lock()
	holders, known := s.holders, s.known
	s.mu.Unlock()
	if known {
		return holders
	}
	placed := s.placed()
	holders = make(map[uint64]uint64, len(placed))
	for deploymentID, volume := range placed {
		holders[volume] = deploymentID
	}
	return holders
}

func (s *VolumeSweeper) Kick() {
	select {
	case s.wake <- struct{}{}:
	default:
	}
}

func (s *VolumeSweeper) Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "VolumeSweep")
	ticker := time.NewTicker(volumeSweepInterval)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-s.wake:
		case <-ticker.C:
		}
		s.sweep(ctx)
	}
}

func (s *VolumeSweeper) sweep(ctx context.Context) {
	// The listing must be read before the live set. A volume directory only
	// exists once a deployment that holds it is in the set, so a directory
	// listed here that no deployment of the set read afterwards holds is the
	// volume of deleted deployments only.
	entries, err := os.ReadDir(s.root)
	if err != nil {
		slog.WarnContext(ctx, "listing volume directories failed", "err", err)
		return
	}
	var candidates []uint64
	for _, entry := range entries {
		name := entry.Name()
		if strings.HasSuffix(name, volumeDeletingSuffix) {
			s.remove(ctx, name)
			continue
		}
		if id, ok := volumeDirID(name); ok && entry.IsDir() {
			candidates = append(candidates, id)
		}
	}
	s.mu.Lock()
	holders, known := s.holders, s.known
	s.mu.Unlock()
	if !known {
		return
	}
	var placed map[uint64]struct{}
	for _, volume := range candidates {
		if _, ok := holders[volume]; ok {
			continue
		}
		if placed == nil {
			placed = map[uint64]struct{}{}
			for _, held := range s.placed() {
				placed[held] = struct{}{}
			}
		}
		if _, ok := placed[volume]; ok {
			continue
		}
		name := strconv.FormatUint(volume, 10)
		if err := os.Rename(filepath.Join(s.root, name), filepath.Join(s.root, name+volumeDeletingSuffix)); err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("marking volume directory %s for removal failed", name), "err", err)
			continue
		}
		s.remove(ctx, name+volumeDeletingSuffix)
	}
}

func (s *VolumeSweeper) remove(ctx context.Context, name string) {
	if err := os.RemoveAll(filepath.Join(s.root, name)); err != nil {
		slog.WarnContext(ctx, fmt.Sprintf("removing volume directory %s failed; the next sweep retries", name), "err", err)
		return
	}
	slog.InfoContext(ctx, fmt.Sprintf("removed volume directory %s, which no deployment holds", name))
}

func volumeDirID(name string) (uint64, bool) {
	id, err := strconv.ParseUint(name, 10, 64)
	if err != nil || id == 0 || strconv.FormatUint(id, 10) != name {
		return 0, false
	}
	return id, true
}

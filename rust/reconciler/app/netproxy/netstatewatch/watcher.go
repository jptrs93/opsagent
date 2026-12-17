// Package netstatewatch publishes decoded netproxy state snapshots from the
// atomically replaced netstate protobuf file.
package netstatewatch

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"sync"

	"github.com/fsnotify/fsnotify"
	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// Watcher watches one WorkerLocalNetState protobuf file. Snapshots are immutable after
// publication and may be shared by subscribers.
type Watcher struct {
	path string
	ctx  context.Context

	mu          sync.Mutex
	snapshot    *apigen.WorkerLocalNetState
	subscribers map[chan *apigen.WorkerLocalNetState]struct{}
}

func New(path string) *Watcher {
	return &Watcher{
		path:        filepath.Clean(path),
		ctx:         logu.AddTag(context.Background(), "NetstateWatch"),
		subscribers: make(map[chan *apigen.WorkerLocalNetState]struct{}),
	}
}

// SnapshotAndSubscribe atomically returns the latest snapshot and a channel
// for later snapshots. The channel is coalesced: a slow subscriber always
// receives the most recent state rather than blocking the file watcher.
func (w *Watcher) SnapshotAndSubscribe() (*apigen.WorkerLocalNetState, <-chan *apigen.WorkerLocalNetState, func()) {
	w.mu.Lock()
	defer w.mu.Unlock()

	updates := make(chan *apigen.WorkerLocalNetState, 1)
	w.subscribers[updates] = struct{}{}
	var once sync.Once
	return w.snapshot, updates, func() {
		once.Do(func() {
			w.mu.Lock()
			defer w.mu.Unlock()
			delete(w.subscribers, updates)
		})
	}
}

// Run watches the containing directory because the state writer updates path
// with write-rename. Watching the file itself would stop observing updates
// after its first replacement.
func (w *Watcher) Run(ctx context.Context) error {
	w.ctx = logu.AddTag(ctx, "NetstateWatch")
	watcher, err := fsnotify.NewWatcher()
	if err != nil {
		return fmt.Errorf("creating netstate watcher: %w", err)
	}
	defer watcher.Close()
	if err := watcher.Add(filepath.Dir(w.path)); err != nil {
		return fmt.Errorf("watching netstate directory: %w", err)
	}
	if err := w.reload(); err != nil && !errors.Is(err, os.ErrNotExist) {
		slog.WarnContext(w.ctx, fmt.Sprintf("loading initial netstate %s failed", w.path), "err", err)
	}

	for {
		select {
		case <-ctx.Done():
			return nil
		case err, ok := <-watcher.Errors:
			if !ok {
				return nil
			}
			return fmt.Errorf("watching netstate: %w", err)
		case event, ok := <-watcher.Events:
			if !ok {
				return nil
			}
			if filepath.Clean(event.Name) != w.path || event.Op&(fsnotify.Create|fsnotify.Write|fsnotify.Rename) == 0 {
				continue
			}
			if err := w.reload(); err != nil {
				slog.WarnContext(w.ctx, fmt.Sprintf("reloading netstate %s failed", w.path), "err", err)
			}
		}
	}
}

func (w *Watcher) reload() error {
	b, err := os.ReadFile(w.path)
	if err != nil {
		return err
	}
	next, err := apigen.DecodeWorkerLocalNetState(b)
	if err != nil {
		return err
	}
	w.publish(next)
	return nil
}

func (w *Watcher) publish(next *apigen.WorkerLocalNetState) {
	if next == nil {
		return
	}
	w.mu.Lock()
	if w.snapshot != nil && next.Seq <= w.snapshot.Seq {
		w.mu.Unlock()
		return
	}
	w.snapshot = next
	for updates := range w.subscribers {
		select {
		case updates <- next:
		default:
			<-updates
			updates <- next
		}
	}
	w.mu.Unlock()

	endpointCount := 0
	for _, service := range next.DnsServices {
		endpointCount += len(service.Endpoints)
	}
	slog.InfoContext(w.ctx, fmt.Sprintf("netstate loaded seq=%d node=%s dnsServices=%d dnsEndpoints=%d upstreamResolvers=%d ingressRoutes=%d",
		next.Seq, next.NodeIdentifier, len(next.DnsServices), endpointCount, len(next.UpstreamResolvers), len(next.Ingress)))
}

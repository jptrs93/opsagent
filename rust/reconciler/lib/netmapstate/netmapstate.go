// Package netmapstate holds the network the core of a node last derived,
// shared between the cluster session and the netstate writer.
package netmapstate

import (
	"sync"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// Ingress groups the paths a publisher serves for one deployment.
// Routes and the service catalog used to resolve their targets travel together.
type Ingress struct {
	DeploymentID uint64
	Routes       []apigen.Ingress
}

type Snapshot struct {
	*apigen.NodeNet
	// A nil slice is the Go core's assignment-derived ingress. The Rust
	// core always supplies the complete list, including an empty withdrawal.
	Ingress []Ingress
}

type Holder struct {
	mu          sync.Mutex
	state       *Snapshot
	subscribers map[chan *Snapshot]struct{}
}

func NewHolder() *Holder {
	return &Holder{subscribers: make(map[chan *Snapshot]struct{})}
}

func (h *Holder) Set(state *Snapshot) {
	if state == nil {
		return
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	h.state = state
	for updates := range h.subscribers {
		select {
		case updates <- state:
		default:
			select {
			case <-updates:
			default:
			}
			updates <- state
		}
	}
}

func (h *Holder) Get() *Snapshot {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.state
}

func (h *Holder) SnapshotAndSubscribe() (*Snapshot, <-chan *Snapshot, func()) {
	h.mu.Lock()
	defer h.mu.Unlock()
	updates := make(chan *Snapshot, 1)
	h.subscribers[updates] = struct{}{}
	var once sync.Once
	return h.state, updates, func() {
		once.Do(func() {
			h.mu.Lock()
			defer h.mu.Unlock()
			delete(h.subscribers, updates)
		})
	}
}

// Package netmapstate holds the network a node last read from its projection,
// shared between the cluster session and the netstate writer.
package netmapstate

import (
	"sync"

	"github.com/jptrs93/opsagent/backend/lib/projection"
)

type Holder struct {
	mu          sync.Mutex
	state       *projection.Net
	subscribers map[chan *projection.Net]struct{}
}

func NewHolder() *Holder {
	return &Holder{subscribers: make(map[chan *projection.Net]struct{})}
}

func (h *Holder) Set(state *projection.Net) {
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

func (h *Holder) Get() *projection.Net {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.state
}

func (h *Holder) SnapshotAndSubscribe() (*projection.Net, <-chan *projection.Net, func()) {
	h.mu.Lock()
	defer h.mu.Unlock()
	updates := make(chan *projection.Net, 1)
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

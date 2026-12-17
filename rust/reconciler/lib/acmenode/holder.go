// Package acmenode is what a node does for the ACME issuance attempts of its
// projection: it serves challenge answers, reports that it serves them, and
// runs the order of an attempt it initiates.
package acmenode

import (
	"slices"
	"sync"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// State is the attempts of a node's projection. Live says that the session
// with the primary that is open now delivered them. A node serves from any
// state and acts as an initiator on a live one alone.
type State struct {
	Attempts []apigen.AcmeIssuanceAttempt
	// Versions is the version the state of the primary holds each attempt
	// at, by the id of the attempt. A report of the node states the next.
	Versions map[uint64]uint32
	Live     bool
}

type Holder struct {
	mu          sync.Mutex
	state       State
	subscribers map[chan struct{}]struct{}
}

func NewHolder() *Holder {
	return &Holder{subscribers: make(map[chan struct{}]struct{})}
}

func (h *Holder) Set(held []apigen.NodeAcmeAttempt, live bool) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.state = State{Attempts: make([]apigen.AcmeIssuanceAttempt, len(held)), Versions: make(map[uint64]uint32, len(held)), Live: live}
	for i := range held {
		h.state.Attempts[i] = held[i].Attempt
		h.state.Versions[held[i].Attempt.ID] = held[i].Version
	}
	h.notifyLocked()
}

// EndSession marks the held attempts as no longer delivered by an open
// session.
func (h *Holder) EndSession() {
	h.mu.Lock()
	defer h.mu.Unlock()
	if !h.state.Live {
		return
	}
	h.state.Live = false
	h.notifyLocked()
}

func (h *Holder) notifyLocked() {
	for ch := range h.subscribers {
		select {
		case ch <- struct{}{}:
		default:
		}
	}
}

func (h *Holder) Get() State {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.state
}

func (h *Holder) Subscribe() (<-chan struct{}, func()) {
	h.mu.Lock()
	defer h.mu.Unlock()
	ch := make(chan struct{}, 1)
	h.subscribers[ch] = struct{}{}
	var once sync.Once
	return ch, func() {
		once.Do(func() {
			h.mu.Lock()
			defer h.mu.Unlock()
			delete(h.subscribers, ch)
		})
	}
}

// Bindings gives the certificate secret of each hostname: the one of its
// last issued attempt.
func Bindings(attempts []apigen.AcmeIssuanceAttempt) map[string]apigen.ValueRef {
	last := make(map[string]uint64)
	out := make(map[string]apigen.ValueRef)
	for i := range attempts {
		a := &attempts[i]
		if a.State != apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED || !a.Certificate.Present || !a.Certificate.Value.Secret.Valid() {
			continue
		}
		if a.ID < last[a.Hostname] {
			continue
		}
		last[a.Hostname] = a.ID
		out[a.Hostname] = a.Certificate.Value.Secret.Ref()
	}
	return out
}

// Answers gives the challenge answers a node serves: one for each attempt
// whose challenge is posted and not yet settled.
func Answers(attempts []apigen.AcmeIssuanceAttempt) []apigen.AcmeHttpChallenge {
	var out []apigen.AcmeHttpChallenge
	for i := range attempts {
		a := &attempts[i]
		if !a.State.ServesAnswer() || !a.Challenge.Present {
			continue
		}
		out = append(out, apigen.AcmeHttpChallenge{
			Token:            a.Challenge.Value.Token,
			KeyAuthorization: a.Challenge.Value.KeyAuthorization,
			Hostname:         a.Hostname,
			Method:           a.Method,
		})
	}
	slices.SortFunc(out, func(a, b apigen.AcmeHttpChallenge) int {
		if a.Hostname != b.Hostname {
			if a.Hostname < b.Hostname {
				return -1
			}
			return 1
		}
		if a.Token < b.Token {
			return -1
		}
		if a.Token > b.Token {
			return 1
		}
		return 0
	})
	return out
}

// Answered lists the attempts whose answers a rendered state carries.
func Answered(attempts []apigen.AcmeIssuanceAttempt) []uint64 {
	var out []uint64
	for i := range attempts {
		if attempts[i].State.ServesAnswer() && attempts[i].Challenge.Present {
			out = append(out, attempts[i].ID)
		}
	}
	return out
}

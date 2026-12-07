package core

import (
	"fmt"
	"log/slog"
	"slices"
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// reportedOf is what the node states of itself from the facts the
// reconciler reported, in its normal form. A fact the reconciler has not
// read is stated as held states it, what the state holds of the node; held
// is nil for a request for enrolment, which states every fact.
func reportedOf(identifier string, facts apigen.NodeFacts, held *apigen.NodeReported) (apigen.NodeReported, error) {
	if !facts.UnderlayAddress.Present {
		return apigen.NodeReported{}, fmt.Errorf("the underlay address of the node has not resolved")
	}
	r := apigen.NodeReported{
		Identifier:      identifier,
		UnderlayAddress: facts.UnderlayAddress.Value,
		WgPublicKey:     facts.WgPublicKey,
		HostAddresses:   apigen.CanonicalAddresses(facts.HostAddresses),
		Architecture:    facts.Architecture,
		Capacity:        facts.Capacity,
		Agent:           facts.Agent,
	}
	if held != nil {
		if facts.HostAddressesUnknown {
			r.HostAddresses = held.HostAddresses
		}
		if !r.Architecture.Present || !r.Capacity.Present {
			r.Architecture, r.Capacity = held.Architecture, held.Capacity
		}
		if !r.Agent.Present {
			r.Agent = held.Agent
		}
	}
	if !r.Architecture.Present || !r.Capacity.Present {
		return apigen.NodeReported{}, fmt.Errorf("the architecture and the capacity of the machine have not been read")
	}
	if !r.Agent.Present {
		return apigen.NodeReported{}, fmt.Errorf("the release of the agent has not been read")
	}
	r.Capacity.Value.Devices = slices.Clone(r.Capacity.Value.Devices)
	apigen.SortDevices(r.Capacity.Value.Devices)
	return r, nil
}

func sameReported(a, b *apigen.NodeReported) bool {
	return a.Identifier == b.Identifier && a.UnderlayAddress.Addr() == b.UnderlayAddress.Addr() && a.WgPublicKey == b.WgPublicKey &&
		slices.EqualFunc(a.HostAddresses, b.HostAddresses, func(x, y apigen.IpAddress) bool { return x.Addr() == y.Addr() }) &&
		a.Architecture == b.Architecture && apigen.SameCapacity(a.Capacity, b.Capacity) && apigen.SameRunningRelease(a.Agent, b.Agent)
}

// reporter states the report of the node over a session: what the node
// reads of itself, as an update of its own entity at the version after the
// one its projection holds, whenever the two differ. It states one report at
// a version, and another once the projection holds a later version or that
// report was refused. A stale refusal is answered by the next frame, which
// holds the node another write made.
type reporter struct {
	out   *outbox
	facts func() apigen.NodeFacts

	mu     sync.Mutex
	held   *apigen.NodeEntityLeaf
	stated uint32
}

// projected takes the node's own entity from a frame of its projection.
func (r *reporter) projected(held *apigen.NodeEntityLeaf) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.held = held
	r.state()
}

// observed states the report after the reconciler reported other facts.
func (r *reporter) observed() {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.state()
}

func (r *reporter) state() {
	held := r.held
	if held == nil || held.Version < r.stated {
		return
	}
	reported, err := reportedOf(held.Node.Reported.Identifier, r.facts(), &held.Node.Reported)
	if err != nil {
		slog.WarnContext(r.out.ctx, "the node states no report", "err", err)
		return
	}
	if sameReported(&reported, &held.Node.Reported) {
		return
	}
	node := held.Node
	node.Reported = reported
	version := held.Version + 1
	write := apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_NODE_REPORT, Mutations: []apigen.Mutation{apigen.NodeReportMutationOf(version, node)}}
	answer := make(chan *apigen.NodeWriteReply, 1)
	slog.InfoContext(r.out.ctx, fmt.Sprintf("stating the report of the node at version %d", version))
	if _, sent := r.out.stateWrite(write, answer); !sent {
		return
	}
	r.stated = version
	go r.answered(version, answer)
}

func (r *reporter) answered(version uint32, answer <-chan *apigen.NodeWriteReply) {
	select {
	case reply := <-answer:
		if !reply.Refused.Present {
			return
		}
		slog.WarnContext(r.out.ctx, fmt.Sprintf("the primary refused the report of the node at version %d: %+v", version, reply.Refused.Value.Rejection.Value))
		r.mu.Lock()
		if r.stated == version {
			r.stated = version - 1
		}
		r.mu.Unlock()
	case <-r.out.ctx.Done():
	}
}

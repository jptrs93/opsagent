package reconciler

import (
	"context"
	"fmt"
	"log/slog"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/nodecapacity"
	"github.com/jptrs93/opsagent/backend/lib/wgkey"
)

// underlayRetry is how soon the reconciler observes again while the route
// to the primary does not resolve.
const underlayRetry = 2 * time.Second

// capacityInterval is how often the reconciler reads the architecture and
// the capacity of the machine, which change rarely.
const capacityInterval = 10 * time.Minute

// Observer reads what a node states of itself in its request for enrolment
// and its report. A machine that enrols reads them before a reconciler runs.
type Observer struct {
	DataDir string
	// UnderlayAddress is the address peers reach the node on. When empty it
	// is the source address of the route to UnderlayTarget.
	UnderlayAddress string
	UnderlayTarget  string
	// Capacity reads the capacity of the machine. Its zero value reads this
	// machine.
	Capacity nodecapacity.Reader
	// Agent is the release of the agent that runs, read once when absent.
	Agent apigen.Maybe[apigen.RunningRelease]

	key          *wgkey.Key
	lastUnderlay string
	architecture apigen.Maybe[apigen.CpuArchitecture]
	capacity     apigen.Maybe[apigen.NodeCapacity]
	capacityAt   time.Time
	// The versions of the NVIDIA driver and toolkit, read with the capacity.
	nvidiaDriver  string
	nvidiaToolkit string
}

// Observe reads the facts of the node. It loads the WireGuard key of the
// node, or makes one; a key that cannot be loaded is the one error. A route
// to the primary that does not resolve leaves the last underlay address it
// resolved. The architecture and the capacity are read every
// capacityInterval, and on every observe until a read succeeds; a read that
// fails is logged and leaves the values last read.
func (o *Observer) Observe(ctx context.Context) (apigen.NodeFacts, error) {
	if o.key == nil {
		key, err := wgkey.LoadOrGenerate(o.DataDir)
		if err != nil {
			return apigen.NodeFacts{}, fmt.Errorf("loading WireGuard node key: %w", err)
		}
		o.key = &key
	}
	underlay := o.UnderlayAddress
	if underlay == "" {
		resolved, err := resolveDefaultUnderlayAddress(o.UnderlayTarget)
		if err != nil {
			slog.WarnContext(ctx, "resolving the underlay address failed", "err", err)
			resolved = o.lastUnderlay
		}
		o.lastUnderlay = resolved
		underlay = resolved
	}
	o.readCapacity(ctx)
	if !o.Agent.Present {
		agent, err := RunningAgent()
		if err != nil {
			return apigen.NodeFacts{}, err
		}
		o.Agent = apigen.Some(agent)
	}
	inventory := currentHostAddresses(ctx)
	facts := apigen.NodeFacts{
		WgPublicKey:          o.key.PublicBase64(),
		HostAddresses:        inventory.wire(),
		HostAddressesUnknown: inventory.unknown,
		Architecture:         o.architecture,
		Capacity:             o.capacity,
		Agent:                o.Agent,
	}
	if addr, err := apigen.ParseAddr(underlay); err == nil {
		facts.UnderlayAddress = apigen.Some(addr)
	}
	return facts, nil
}

func (o *Observer) readCapacity(ctx context.Context) {
	if o.capacity.Present && time.Since(o.capacityAt) < capacityInterval {
		return
	}
	o.capacityAt = time.Now()
	reader := o.Capacity
	if reader.Proc == "" {
		reader = nodecapacity.Host
	}
	o.nvidiaDriver, o.nvidiaToolkit = reader.NvidiaSoftware(ctx)
	arch, err := nodecapacity.Architecture()
	if err != nil {
		slog.ErrorContext(ctx, "reading the architecture of the machine failed; the node states the one it holds", "err", err)
		return
	}
	capacity, err := reader.Read(ctx, o.DataDir)
	if err != nil {
		slog.ErrorContext(ctx, "reading the capacity of the machine failed; the node states the capacity it holds", "err", err)
		return
	}
	o.architecture, o.capacity = apigen.Some(arch), apigen.Some(capacity)
}

func sameFacts(a, b apigen.NodeFacts) bool {
	return a.UnderlayAddress.Present == b.UnderlayAddress.Present && a.UnderlayAddress.Value.Addr() == b.UnderlayAddress.Value.Addr() &&
		a.WgPublicKey == b.WgPublicKey &&
		slices.EqualFunc(a.HostAddresses, b.HostAddresses, func(x, y apigen.IpAddress) bool { return x.Addr() == y.Addr() }) &&
		a.HostAddressesUnknown == b.HostAddressesUnknown &&
		a.Architecture == b.Architecture && apigen.SameCapacity(a.Capacity, b.Capacity) &&
		apigen.SameRunningRelease(a.Agent, b.Agent)
}

// runFacts reports the facts of the node at once, and again whenever a poll
// observes a change, so the primary's inventory follows interface changes
// without a reconnect.
func (r *Reconciler) runFacts(ctx context.Context) {
	var last *apigen.NodeFacts
	for {
		facts, err := r.observer.Observe(ctx)
		if err != nil {
			panic(err)
		}
		r.setNvidiaSoftware(r.observer.nvidiaDriver, r.observer.nvidiaToolkit)
		r.software.upgradeAgent(ctx)
		if facts.HostAddressesUnknown && last != nil {
			facts.HostAddresses, facts.HostAddressesUnknown = last.HostAddresses, last.HostAddressesUnknown
		}
		if last == nil || !sameFacts(facts, *last) {
			last = &facts
			r.cfg.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{Node: &facts}})
		}
		wait := network.HostAddressPollInterval
		if !facts.UnderlayAddress.Present {
			wait = underlayRetry
		}
		select {
		case <-ctx.Done():
			return
		case <-r.observeNow:
		case <-time.After(wait):
		}
	}
}

// hostAddressInventory is the addresses an ingress listen selector can
// expand to on this node. Unknown survives protobuf encoding separately from
// a successful inventory containing no addresses.
type hostAddressInventory struct {
	addresses []apigen.IpAddress
	unknown   bool
}

func (h hostAddressInventory) wire() []apigen.IpAddress {
	if h.unknown {
		return nil
	}
	return apigen.CanonicalAddresses(h.addresses)
}

func currentHostAddresses(ctx context.Context) hostAddressInventory {
	prefix, hasPrefix := network.Default.PrefixValue()
	addrs, err := network.EnumerateHostAddresses(prefix, hasPrefix)
	if err != nil {
		slog.WarnContext(ctx, "enumerating host addresses failed", "err", err)
		return hostAddressInventory{unknown: true}
	}
	out := make([]apigen.IpAddress, len(addrs))
	for i, addr := range addrs {
		out[i] = apigen.AddrOf(addr)
	}
	return hostAddressInventory{addresses: out}
}

// Command reconciler runs the machine-facing half of a node, as one process
// for the host and one for the containers capability. Its only authority to
// access the cluster is a request to the Rust parent.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"os"
	"os/signal"
	"slices"
	"sync"
	"syscall"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/ainit"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/app/installer"
	"github.com/jptrs93/opsagent/rust/reconciler/app/netproxy"
	"github.com/jptrs93/opsagent/rust/reconciler/app/secondary/core"
	"github.com/jptrs93/opsagent/rust/reconciler/app/secondary/reconciler"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/log/logconsumer"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/metrics"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodesoftware"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/rust/reconciler/util/version"
)

func main() {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	var err error
	switch ainit.Args.Command {
	case ainit.CommandContainers:
		out := os.Stdout
		os.Stdout = os.Stderr
		err = serve(ctx, os.Stdin, out)
	case ainit.CommandHost:
		out := os.Stdout
		os.Stdout = os.Stderr
		err = serveHost(ctx, os.Stdin, out)
	case ainit.CommandVersion:
		fmt.Printf("opendeploy-reconciler %s\n", version.Version)
	case ainit.CommandProvision:
		err = installer.ProvisionRuntime()
	case ainit.CommandNetproxy:
		err = netproxy.Run(ctx)
	case ainit.CommandRawLogConsumer:
		err = logconsumer.RunRawBinaryProcess(os.Args)
	default:
		err = fmt.Errorf("unsupported reconciler command %q", ainit.Args.Command)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

// One JSON object per line in each direction. Statuses, observations
// and snapshots are one-way. Provider requests alone carry nonzero IDs.
type frame struct {
	Kind  string          `json:"kind"`
	ID    uint64          `json:"id,omitempty"`
	Data  json.RawMessage `json:"data,omitempty"`
	Error string          `json:"error,omitempty"`
}

type bridge struct {
	out     *json.Encoder
	sendMu  sync.Mutex
	mu      sync.Mutex
	next    uint64
	pending map[uint64]chan frame
}

func (b *bridge) send(kind string, id uint64, data any) error {
	body, err := json.Marshal(data)
	if err != nil {
		return err
	}
	b.sendMu.Lock()
	defer b.sendMu.Unlock()
	return b.out.Encode(frame{Kind: kind, ID: id, Data: body})
}

func (b *bridge) push(kind string, data any) {
	if err := b.send(kind, 0, data); err != nil {
		slog.Error("reconciler send failed", "kind", kind, "err", err)
	}
}

func (b *bridge) call(ctx context.Context, kind string, data, result any) error {
	ch := make(chan frame, 1)
	b.mu.Lock()
	b.next++
	id := b.next
	b.pending[id] = ch
	b.mu.Unlock()
	defer func() { b.mu.Lock(); delete(b.pending, id); b.mu.Unlock() }()
	if err := b.send(kind, id, data); err != nil {
		return err
	}
	select {
	case <-ctx.Done():
		return ctx.Err()
	case f := <-ch:
		if f.Error != "" {
			return errors.New(f.Error)
		}
		return json.Unmarshal(f.Data, result)
	}
}

func (b *bridge) consume(f frame) {
	b.mu.Lock()
	ch := b.pending[f.ID]
	delete(b.pending, f.ID)
	b.mu.Unlock()
	if ch != nil {
		ch <- f
	}
}

func serve(ctx context.Context, in io.Reader, out io.Writer) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	b := &bridge{out: json.NewEncoder(out), pending: make(map[uint64]chan frame)}
	cfg := ainit.StaticConfig
	identifier := os.Getenv("OPENDEPLOY_NODE_IDENTIFIER")
	if identifier == "" {
		return errors.New("missing node identifier")
	}
	dec := json.NewDecoder(in)
	keys, err := readKeys(dec)
	if err != nil {
		return err
	}
	cache, err := b.inputs(ctx, keys.Inputs, dec)
	if err != nil {
		return err
	}
	r := reconciler.Start(ctx, reconciler.Config{
		WireGuardKey:     keys.WireGuard,
		InputPersistence: cache,
		NodeIdentifier:   identifier, DataDir: cfg.DataDir, GitCacheDir: cfg.GitCacheDir,
		NetproxyStatePath: cfg.NetproxyStatePath,
		Report: func(status apigen.ReconcilerStatus) {
			v := status.Value
			switch {
			case v.Instance != nil:
				if v.Instance.InstanceID != nodesoftware.NetproxyInstanceID {
					b.push("instance", v.Instance)
				}
			case v.Net != nil:
				b.push("network", v.Net)
			case v.NodeStatus != nil:
				b.push("node_status", v.NodeStatus)
			}
		},
		Assets: b, Secrets: b, PlainValues: b, GithubCredentials: b, AcmeWrites: b, Metrics: b,
	})
	var align func(apigen.ApiEndpoint, []apigen.InstanceState)
	var unreachable []int32
	for {
		var f frame
		if err := dec.Decode(&f); err != nil {
			if errors.Is(err, io.EOF) {
				return nil
			}
			return err
		}
		switch f.Kind {
		case "reply":
			b.consume(f)
		case "desired":
			d, api, err := desired(f.Data)
			if err != nil {
				return err
			}
			if !slices.Equal(d.Unreachable, unreachable) {
				unreachable = d.Unreachable
				if len(unreachable) > 0 {
					slog.WarnContext(ctx, fmt.Sprintf("leaving out the peers whose underlay address is of another family than this node's nodes=%v", unreachable))
				}
			}
			if align == nil {
				align = core.SessionSockets(ctx, cfg.InstanceSessionsDir, d.NodeID, b)
			}
			align(api, d.Instances)
			r.ApplySnapshot(d.DesiredState, d.Ingress, d.Proxy)
		case "resets":
			var items []struct {
				Repo string
				Time int64
			}
			if err := json.Unmarshal(f.Data, &items); err != nil {
				return err
			}
			d := apigen.DesiredState{}
			for _, item := range items {
				d.NixStoreResets = append(d.NixStoreResets, apigen.NixStoreResetItem{Repo: item.Repo, RequestedAt: time.UnixMilli(item.Time)})
			}
			r.Apply(d)
		case "disconnected":
			r.Apply(apigen.DesiredState{SessionEnded: true})
		case "rebase", "evicted":
			if align != nil {
				align(apigen.ApiEndpoint{}, nil)
			}
			if f.Kind == "rebase" {
				return r.Rebase(ctx)
			}
			r.Apply(apigen.DesiredState{Evicted: true})
			return nil
		default:
			return fmt.Errorf("unknown worker event %q", f.Kind)
		}
	}
}

// serveHost runs the host half: the facts, the profile and the dependencies
// of the capabilities.
func serveHost(ctx context.Context, in io.Reader, out io.Writer) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	b := &bridge{out: json.NewEncoder(out), pending: make(map[uint64]chan frame)}
	cfg := ainit.StaticConfig
	dec := json.NewDecoder(in)
	keys, err := readKeys(dec)
	if err != nil {
		return err
	}
	h := reconciler.StartHost(ctx, reconciler.HostConfig{
		DataDir: cfg.DataDir, UnderlayAddress: cfg.UnderlayAddress, UnderlayTarget: cfg.PrimaryClusterAddr,
		WgPublicKey: apigen.WgPublicKey(keys.WireGuard.PublicKey()),
		Facts:       func(facts apigen.NodeFacts) { b.push("facts", facts) },
		Status:      func(status reconciler.HostStatus) { b.push("host_status", status) },
		NodeMetrics: b,
		Runtime:     installer.ReconcileRuntime,
	})
	for {
		var f frame
		if err := dec.Decode(&f); err != nil {
			if errors.Is(err, io.EOF) {
				return nil
			}
			return err
		}
		switch f.Kind {
		case "desired":
			var d reconciler.HostDesired
			if err := json.Unmarshal(f.Data, &d); err != nil {
				return err
			}
			h.Apply(d)
		case "evicted":
			h.Evict(ctx)
			return nil
		default:
			return fmt.Errorf("unknown node event %q", f.Kind)
		}
	}
}

func (b *bridge) Consume(_ context.Context, s []metrics.Sample)       { b.push("metrics", s) }
func (b *bridge) ConsumeNode(_ context.Context, s metrics.NodeSample) { b.push("node_metrics", s) }

func (b *bridge) values(ctx context.Context, kind string, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	var rows []struct {
		ID      uint64
		Version uint32
		Value   []byte
	}
	if err := b.call(ctx, kind, refs, &rows); err != nil {
		return nil, err
	}
	result := make(map[apigen.ValueRef]string, len(rows))
	for _, row := range rows {
		result[apigen.ValueRef{ID: row.ID, Version: row.Version}] = string(row.Value)
	}
	return result, nil
}

func (b *bridge) FetchSecrets(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	return b.values(ctx, "secrets", refs)
}

func (b *bridge) FetchPlainValues(ctx context.Context, refs []apigen.ValueRef) (map[apigen.ValueRef]string, error) {
	return b.values(ctx, "plain_values", refs)
}

func (b *bridge) OpenAsset(ctx context.Context, ref apigen.ValueRef) (io.ReadCloser, error) {
	var path string
	if err := b.call(ctx, "asset", ref, &path); err != nil {
		return nil, err
	}
	file, err := os.Open(path)
	_ = os.Remove(path)
	return file, err
}

func (b *bridge) CheckSource(ctx context.Context, a githubcredentials.Assignment) error {
	return b.call(ctx, "source_available", a, &struct{}{})
}

func (b *bridge) LoadCredentials(ctx context.Context) (*githubcredentials.GithubCredentials, error) {
	a, ok := githubcredentials.FromContext(ctx)
	if !ok {
		return nil, errors.New("source fetch without assignment")
	}
	var reply githubcredentials.GithubCredentials
	if err := b.call(ctx, "source_credential", a, &reply); err != nil {
		return nil, err
	}
	return &reply, nil
}

func (b *bridge) CreateSession(ctx context.Context, req apigen.InstanceSession) (apigen.InstanceSessionGranted, error) {
	var grant apigen.InstanceSessionGranted
	err := b.call(ctx, "instance_session", req, &grant)
	return grant, err
}

func (b *bridge) Write(ctx context.Context, req *apigen.WriteRequest) (*apigen.OperationError, error) {
	var reply struct {
		Stale bool `json:"stale"`
	}
	if err := b.call(ctx, "acme", req.Mutations, &reply); err != nil {
		return nil, err
	}
	if reply.Stale {
		return &apigen.OperationError{Rejection: apigen.OperationRejection{Value: apigen.OperationRejectionValueOneof{Stale: &apigen.Stale{}}}}, nil
	}
	return nil, nil
}

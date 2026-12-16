// Command reconciler runs the machine-facing half of a worker. Its only
// authority to access the cluster is a request to the Rust parent.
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
	"path/filepath"
	"sync"
	"syscall"
	"time"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/installer"
	"github.com/jptrs93/opsagent/backend/app/netproxy"
	"github.com/jptrs93/opsagent/backend/app/secondary/core"
	"github.com/jptrs93/opsagent/backend/app/secondary/reconciler"
	"github.com/jptrs93/opsagent/backend/lib/log/logconsumer"
	"github.com/jptrs93/opsagent/backend/lib/metrics"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/lib/repo/githubcredentials"
	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
	"github.com/jptrs93/opsagent/backend/util/version"
)

func main() {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	var err error
	switch ainit.Args.Command {
	case ainit.CommandSecondary:
		out := os.Stdout
		os.Stdout = os.Stderr
		err = serve(ctx, os.Stdin, out)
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
	cfg.ReleasesDir = filepath.Join(cfg.ReleasesDir, "worker")
	runtimebin.ReconcileAtStartup(ctx)
	if err := installProxy(cfg.ReleasesDir, os.Getenv("OPENDEPLOY_WORKER_VERSION")); err != nil {
		return err
	}
	identifier := os.Getenv("OPENDEPLOY_NODE_IDENTIFIER")
	if identifier == "" {
		return errors.New("missing node identifier")
	}
	dec := json.NewDecoder(in)
	cache, err := b.inputs(ctx, cfg.DataDir, dec)
	if err != nil {
		return err
	}
	r := reconciler.Start(ctx, reconciler.Config{
		InputPersistence: cache,
		NodeIdentifier:   identifier, DataDir: cfg.DataDir, GitCacheDir: cfg.GitCacheDir, ReleasesDir: cfg.ReleasesDir,
		NetproxyStatePath: cfg.NetproxyStatePath, UnderlayAddress: cfg.UnderlayAddress, UnderlayTarget: cfg.PrimaryClusterAddr,
		Report: func(status apigen.ReconcilerStatus) {
			v := status.Value
			switch {
			case v.Instance != nil:
				if v.Instance.InstanceID != nodesoftware.NetproxyInstanceID {
					b.push("instance", v.Instance)
				}
			case v.Net != nil:
				b.push("network", v.Net)
			case v.Node != nil:
				b.push("facts", v.Node)
			case v.NodeStatus != nil:
				b.push("node_status", v.NodeStatus)
			}
		},
		Assets: b, Secrets: b, PlainValues: b, GithubCredentials: b, AcmeWrites: b, Metrics: b, NodeMetrics: b,
	})
	var align func(apigen.ApiEndpoint, []apigen.InstanceState)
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
			if align == nil {
				align = core.SessionSockets(ctx, cfg.InstanceSessionsDir, d.NodeID, b)
			}
			align(api, d.Instances)
			r.ApplySnapshot(d.DesiredState, d.Ingress)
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
		case "evicted":
			if align != nil {
				align(apigen.ApiEndpoint{}, nil)
			}
			r.Apply(apigen.DesiredState{Evicted: true})
			return nil
		default:
			return fmt.Errorf("unknown worker event %q", f.Kind)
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

func (b *bridge) LoadCredentials(ctx context.Context) (*githubcredentials.GithubCredentials, error) {
	var reply struct {
		Token     string
		ChangedAt int64
	}
	if err := b.call(ctx, "github", nil, &reply); err != nil {
		return nil, err
	}
	creds := &githubcredentials.GithubCredentials{Token: reply.Token}
	if reply.ChangedAt != 0 {
		creds.ChangedAt = time.UnixMilli(reply.ChangedAt)
	}
	return creds, nil
}

func (b *bridge) Create(ctx context.Context, req *apigen.WriteRequest) ([]uint64, *apigen.OperationError, error) {
	var ids []uint64
	err := b.call(ctx, "instance_session", req.Mutations[0].Body.Payload.Value.Value.InstanceSession, &ids)
	return ids, nil, err
}

func (b *bridge) Write(ctx context.Context, req *apigen.WriteRequest) (*apigen.OperationError, error) {
	var ids []uint64
	return nil, b.call(ctx, "acme", req.Mutations, &ids)
}

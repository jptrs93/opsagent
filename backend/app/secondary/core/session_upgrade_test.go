package core

import (
	"context"
	"iter"
	"net/http"
	"net/netip"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/inproc"
	"github.com/jptrs93/opsagent/backend/lib/network"
)

type rollingPrimary struct {
	apigen.OpsagentClusterV1Handler
	hello     chan uint32
	protocols chan uint32
	snapshot  *apigen.NodeProjection
}

func (p *rollingPrimary) PostV1ClusterConnect(ctx apigen.Context, requests iter.Seq2[*apigen.MsgToPrimary, error]) iter.Seq2[*apigen.MsgToSecondary, error] {
	return func(yield func(*apigen.MsgToSecondary, error) bool) {
		for msg, err := range requests {
			if err != nil {
				return
			}
			p.hello <- msg.ClusterHello.Value.ClusterProtocolVersion
			select {
			case version := <-p.protocols:
				if yield(&apigen.MsgToSecondary{ClusterProtocolVersion: version}, nil) {
					yield(&apigen.MsgToSecondary{NodeSnapshot: apigen.Some(*p.snapshot)}, nil)
				}
			case <-ctx.Done():
			}
			return
		}
	}
}

// During self-deployment the new secondary meets the old primary first.
// Only a session with the new primary can deliver a projection or take writes.
func TestSecondaryWaitsForPrimaryUpgrade(t *testing.T) {
	const nodeID = 4
	c := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	defer c.store.Close()
	c.facts.UnderlayAddress = apigen.Some(apigen.AddrOf(netip.MustParseAddr("192.0.2.1")))
	ctx, cancel := context.WithTimeout(t.Context(), 10*time.Second)
	defer cancel()
	p := &rollingPrimary{hello: make(chan uint32, 2), protocols: make(chan uint32, 2), snapshot: newTreeFixture(t, nodeID, network.GeneratePrefix()).snapshot()}
	mux := apigen.CreateOpsagentClusterV1Mux(p, &apigen.MuxConfig{
		VerifyAuth: func(ctx context.Context, _ http.ResponseWriter, _ *http.Request, _ apigen.AccessPolicy) (apigen.Context, error) {
			return apigen.Context{Ctx: ctx}, nil
		},
		MaxRequestBodySize: 16 << 20,
	})
	l := inproc.Listen()
	go inproc.Serve(ctx, l, mux)
	c.client, c.url = l.Client(), inproc.URL
	done := make(chan struct{})
	go func() { defer close(done); c.runPrimaryConnLoop(ctx) }()
	defer func() { cancel(); <-done }()
	for _, version := range []uint32{21, apigen.ClusterProtocolVersion} {
		select {
		case hello := <-p.hello:
			if hello != apigen.ClusterProtocolVersion || hello == 21 {
				t.Fatalf("secondary announced protocol %d", hello)
			}
		case <-ctx.Done():
			t.Fatal(ctx.Err())
		}
		if _, err := c.writes.Write(ctx, &apigen.WriteRequest{}); err != errNoSession {
			t.Fatalf("write before agreement: %v", err)
		}
		p.protocols <- version
	}
	select {
	case <-p.hello:
	case <-ctx.Done():
		t.Fatal(ctx.Err())
	}
	c.rec.mu.Lock()
	defer c.rec.mu.Unlock()
	got := c.rec.applied
	if len(got) != 3 || !got[0].SessionEnded || !got[1].Snapshot || !got[2].SessionEnded {
		t.Fatalf("wanted disconnect, snapshot, disconnect, got %+v", got)
	}
}

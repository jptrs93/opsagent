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
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

type profiledNode struct {
	t        *testing.T
	tree     *projection.Tree
	scope    []projection.Path
	node     apigen.NodeEntityLeaf
	blockSeq int64
}

func newProfiledNode(t *testing.T, nodeID uint64) *profiledNode {
	own := projection.Path{projection.BranchNodeExclusive, nodeID}
	f := &profiledNode{
		t:        t,
		tree:     projection.NewTree(),
		scope:    projection.NormalizeScope([]projection.Path{{projection.BranchCluster}, own}),
		node:     apigen.NodeEntityLeaf{Node: apigen.Node{ID: nodeID, Profile: apigen.Some[uint64](9)}, Version: 3},
		blockSeq: 1,
	}
	f.tree.Put(projection.Path{projection.BranchCluster}, network.GeneratePrefix().Bytes())
	f.tree.Put(append(own, projection.NodeSelf), (&apigen.ProjectionPeer{NodeID: nodeID, WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=", WgListenPort: 51833}).Encode())
	f.tree.Put(append(own, projection.NodeScope), projection.EncodeScope(f.scope))
	f.tree.Put(append(own, projection.NodeLive), (&apigen.NodeDeployments{}).Encode())
	f.tree.Hold(own)
	f.tree.Put(f.entityPath(), f.node.EncodeUnchecked())
	profile := apigen.DesiredProfile{Profile: apigen.NodeProfile{ID: 9, Name: "ops", Sudo: apigen.Some(apigen.Sudo{PasswordlessUsers: []string{"ops"}})}, Version: 1}
	f.tree.Put(f.profilePath(), profile.Encode())
	return f
}

func (f *profiledNode) entityPath() projection.Path {
	return projection.Path{projection.BranchNodeExclusive, f.node.Node.ID, projection.NodeEntity}
}

func (f *profiledNode) profilePath() projection.Path {
	return projection.Path{projection.BranchNodeExclusive, f.node.Node.ID, projection.NodeProfile}
}

func (f *profiledNode) wire(frame *apigen.ProjectionFrame, err error) *apigen.NodeProjection {
	f.t.Helper()
	if err != nil {
		f.t.Fatal(err)
	}
	decoded, err := apigen.DecodeProjectionFrame(frame.Encode())
	if err != nil {
		f.t.Fatal(err)
	}
	return &apigen.NodeProjection{BlockSeq: f.blockSeq, Tree: apigen.Some(*decoded)}
}

func (f *profiledNode) snapshot() *apigen.NodeProjection {
	return f.wire(projection.Snapshot(f.tree, f.scope, f.blockSeq))
}

type closingPrimary struct {
	apigen.OpsagentClusterV1Handler
	hello    chan struct{}
	snapshot *apigen.NodeProjection
}

func (p *closingPrimary) PostV1ClusterConnect(ctx apigen.Context, requests iter.Seq2[*apigen.MsgToPrimary, error]) iter.Seq2[*apigen.MsgToSecondary, error] {
	return func(yield func(*apigen.MsgToSecondary, error) bool) {
		for _, err := range requests {
			if err != nil {
				return
			}
			p.hello <- struct{}{}
			resets := apigen.NixStoreResets{Items: []apigen.NixStoreResetItem{{Repo: "github.com/acme/app"}}}
			_ = yield(&apigen.MsgToSecondary{ClusterProtocolVersion: apigen.ClusterProtocolVersion}, nil) &&
				yield(&apigen.MsgToSecondary{NodeSnapshot: apigen.Some(*p.snapshot)}, nil) &&
				yield(&apigen.MsgToSecondary{NixStoreResets: apigen.Some(resets)}, nil)
			return
		}
	}
}

// A desired state with no profile has the reconciler remove the SSH keys
// and the sudo file of the node. The end of a session and a reset of a Nix
// store state nothing of the profile, so they carry the one the node holds.
func TestTheEndOfASessionAndAResetOfANixStoreCarryTheProfileOfTheNode(t *testing.T) {
	const nodeID = 4
	c := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	defer c.store.Close()
	c.facts.UnderlayAddress = apigen.Some(apigen.AddrOf(netip.MustParseAddr("192.0.2.1")))
	ctx, cancel := context.WithTimeout(t.Context(), 10*time.Second)
	defer cancel()
	p := &closingPrimary{hello: make(chan struct{}, 2), snapshot: newProfiledNode(t, nodeID).snapshot()}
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
	for range 2 {
		select {
		case <-p.hello:
		case <-ctx.Done():
			t.Fatal(ctx.Err())
		}
	}
	c.rec.mu.Lock()
	defer c.rec.mu.Unlock()
	got := c.rec.applied
	if len(got) < 3 || !got[0].Snapshot || len(got[1].NixStoreResets) != 1 || !got[2].SessionEnded {
		t.Fatalf("wanted a snapshot, a reset and the end of the session, got %+v", got)
	}
	for i, d := range got[:3] {
		if !d.Profile.Present || d.Profile.Value.Profile.ID != 9 || d.Profile.Value.Version != 1 || d.NodeVersion != 3 {
			t.Fatalf("desired state %d carries the profile %+v at version %d of the node, want profile 9 at version 1 and the node at version 3", i, d.Profile, d.NodeVersion)
		}
	}
}

func TestAFrameOfANodeThatReferencesNoProfileCarriesNone(t *testing.T) {
	const nodeID uint64 = 4
	f := newProfiledNode(t, nodeID)
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	defer tc.store.Close()
	sess := tc.newSession()
	if d := tc.frame(t, sess, f.snapshot()); !d.Profile.Present {
		t.Fatalf("the profile of a snapshot: %+v", d.Profile)
	}

	f.blockSeq = 2
	f.node.Node.Profile = apigen.Maybe[uint64]{}
	f.node.Version = 4
	f.tree.Put(f.entityPath(), f.node.EncodeUnchecked())
	f.tree.Delete(f.profilePath())
	changes := []projection.Change{{Path: f.entityPath()}, {Path: f.profilePath(), Removed: true}}
	d := tc.frame(t, sess, f.wire(projection.Update(f.tree, f.scope, f.blockSeq, changes)))
	if d.Profile.Present || d.NodeVersion != 4 {
		t.Fatalf("a node that references no profile: %+v at version %d of the node, want no profile at version 4", d.Profile, d.NodeVersion)
	}

	sess.dispatch(tc.ctx, &apigen.MsgToSecondary{NixStoreResets: apigen.Some(apigen.NixStoreResets{Items: []apigen.NixStoreResetItem{{Repo: "github.com/acme/app"}}})})
	if d := tc.rec.take(t); d.Profile.Present || len(d.NixStoreResets) != 1 {
		t.Fatalf("a reset of a Nix store after it: %+v with %d resets, want no profile and one reset", d.Profile, len(d.NixStoreResets))
	}
}

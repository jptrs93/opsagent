package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/backend/lib/netmapstate"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/lib/repo/github"
	"github.com/jptrs93/opsagent/backend/util/version"
)

// The Rust parent owns the node's view. The Go network planner consumes
// these decoded tuples in the same order as its existing ReadNet call.
type networkEntry struct {
	Path  projection.Path              `json:"path"`
	Peer  *apigen.ProjectionPeer       `json:"peer"`
	Route *apigen.ProjectionRoute      `json:"route"`
	DNS   *apigen.ProjectionDnsService `json:"dns"`
	Rule  *apigen.NetPolicyRule        `json:"rule"`
}

type snapshot struct {
	apigen.DesiredState
	Ingress []netmapstate.Ingress
}

func desired(raw []byte) (snapshot, apigen.ApiEndpoint, error) {
	var in struct {
		State struct {
			apigen.DesiredState
			Ingress []nodeIngress `json:"ingress"`
		} `json:"state"`
		API     apigen.ApiEndpoint `json:"api"`
		Network []networkEntry     `json:"network"`
		Proxy   string             `json:"proxy"`
	}
	if err := json.Unmarshal(raw, &in); err != nil {
		return snapshot{}, in.API, err
	}
	d := snapshot{DesiredState: in.State.DesiredState, Ingress: make([]netmapstate.Ingress, len(in.State.Ingress))}
	if !d.Snapshot || d.NodeID == 0 {
		return d, in.API, errors.New("expected full node snapshot")
	}
	for i, held := range in.State.Ingress {
		publication, err := held.publication()
		if err != nil {
			return d, in.API, err
		}
		d.Ingress[i] = publication
	}
	// Pre-split offline snapshots can still contain deployment routes.
	// They grant no current publication or certificate input.
	for i := range d.Instances {
		d.Instances[i].Config.Deployment.Spec.Networking.Ingress = nil
	}
	t := projection.NewTree()
	t.Put(projection.Path{projection.BranchCluster}, d.Prefix)
	var paths []projection.Path
	for _, e := range in.Network {
		var value []byte
		switch {
		case e.Peer != nil:
			value = e.Peer.Encode()
			if e.Path[0] == projection.BranchPeers {
				paths = append(paths, e.Path[:3])
			}
		case e.Route != nil:
			value = e.Route.Encode()
		case e.DNS != nil:
			value = e.DNS.Encode()
		case e.Rule != nil:
			value = e.Rule.Encode()
		default:
			return d, in.API, fmt.Errorf("unknown network entry %v", e.Path)
		}
		t.Put(e.Path, value)
	}
	for _, branch := range []uint64{projection.BranchRoutes, projection.BranchDns, projection.BranchRules} {
		paths = append(paths, projection.Path{branch})
	}
	net, err := projection.ReadNet(t, d.NodeID, paths, d.BlockSeq)
	if err != nil {
		return d, in.API, err
	}
	if d.Stored && in.State.Ingress == nil {
		// An older cache has no standalone records to justify its listeners.
		net.Publish = nil
		d.Acme = apigen.Some(apigen.DesiredAcme{})
	}
	d.Net = apigen.Some(*net)
	if in.Proxy != "" {
		// Keep the existing proxy outcome checks. The Rust parent owns
		// upgrades, so the Go agent always targets its own running release.
		d.Software = apigen.Some(apigen.NodeSoftware{
			Agent: apigen.SoftwareRelease{Version: version.Version},
			Net:   apigen.SoftwareRelease{Version: in.Proxy},
		})
		proxy := nodesoftware.NetproxyInstance(d.NodeID, in.Proxy)
		d.Instances = append(d.Instances, apigen.InstanceState{Instance: proxy.Instance, Config: proxy.Config})
	}
	return d, in.API, nil
}

// The proxy image is built from the local reconciler shipped with this
// release. Only the worker parent downloads and activates a new pair.
func installProxy(dir, version string) error {
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	dst, err := opendeployrelease.New(dir, github.NewClient()).BinaryPath(version)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		return err
	}
	stage := dst + ".new"
	if err := os.Remove(stage); err != nil && !os.IsNotExist(err) {
		return err
	}
	if err := os.Symlink(exe, stage); err != nil {
		return err
	}
	return os.Rename(stage, dst)
}

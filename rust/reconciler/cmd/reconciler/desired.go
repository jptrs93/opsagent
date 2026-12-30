package main

import (
	"encoding/json"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netmapstate"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodesoftware"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/projection"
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
	Ingress     []netmapstate.Ingress
	Proxy       opendeployrelease.Release
	Unreachable []int32
}

func desired(raw []byte) (snapshot, apigen.ApiEndpoint, error) {
	var in struct {
		State struct {
			apigen.DesiredState
			Ingress []nodeIngress `json:"ingress"`
		} `json:"state"`
		API     apigen.ApiEndpoint `json:"api"`
		Network []networkEntry     `json:"network"`
		Proxy   struct {
			opendeployrelease.Release
			Status *apigen.ProxyStatus `json:"status"`
		} `json:"proxy"`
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
		spec := &d.Instances[i].Config.Deployment.Spec
		spec.Networking.Ingress = nil
		if spec.ServiceAccount.Present {
			if err := spec.ServiceAccount.Value.Validate(); err != nil {
				return d, in.API, fmt.Errorf("invalid service account of instance %d: %w", d.Instances[i].Instance.ID, err)
			}
		}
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
	net, unreachable, err := projection.ReadNet(t, d.NodeID, paths, d.BlockSeq)
	if err != nil {
		return d, in.API, err
	}
	d.Unreachable = unreachable
	if d.Stored && in.State.Ingress == nil {
		// An older cache has no standalone records to justify its listeners.
		net.Publish = nil
		d.Acme = apigen.Some(apigen.DesiredAcme{})
	}
	d.Net = apigen.Some(*net)
	proxy := nodesoftware.NetproxyInstance(d.NodeID, in.Proxy.Version)
	item := apigen.InstanceState{Instance: proxy.Instance, Config: proxy.Config}
	if st := in.Proxy.Status; st != nil && st.Version == in.Proxy.Version {
		item.Status = apigen.Some(apigen.InstanceStatus{InstanceID: proxy.Instance.ID, Preparer: st.Preparer, Runner: st.Runner})
	}
	d.Instances = append(d.Instances, item)
	d.Proxy = in.Proxy.Release
	return d, in.API, nil
}

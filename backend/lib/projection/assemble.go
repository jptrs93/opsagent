package projection

import (
	"cmp"
	"fmt"
	"maps"
	"net/netip"
	"slices"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
)

func ClusterPrefix(t *Tree) (network.Prefix, error) {
	leaf, ok := t.Leaf(Path{BranchCluster})
	if !ok {
		return network.Prefix{}, fmt.Errorf("projection tree has no cluster prefix")
	}
	return network.ParsePrefix(leaf)
}

func peerOf(t *Tree, nodeID uint64, scope []Path, id uint64) (apigen.ClusterNetMapNode, error) {
	var leaf []byte
	found := false
	if id == nodeID {
		leaf, found = t.Leaf(Path{BranchNodeExclusive, nodeID, NodeSelf})
	}
	for _, p := range scope {
		if found {
			break
		}
		if p[0] == BranchPeers && len(p) == 3 {
			leaf, found = t.Leaf(Path{p[0], p[1], p[2], id})
		}
	}
	if !found {
		return apigen.ClusterNetMapNode{}, nil
	}
	node, err := apigen.DecodeClusterNetMapNode(leaf)
	if err != nil {
		return apigen.ClusterNetMapNode{}, fmt.Errorf("decoding peer %d: %w", id, err)
	}
	return *node, nil
}

func AssembleMap(t *Tree, nodeID uint64, scope []Path, seq int64) (*apigen.ClusterNetMap, error) {
	prefix, err := ClusterPrefix(t)
	if err != nil {
		return nil, err
	}
	peers := map[uint64]struct{}{nodeID: {}}
	routes := []apigen.ClusterNetMapRoute{}
	services := []apigen.ClusterNetMapService{}
	ruleByPolicy := make(map[uint64]apigen.NetPolicyRule)
	var failure error
	fail := func(at Path, what string, err error) {
		if failure == nil {
			failure = fmt.Errorf("%s %v: %w", what, at, err)
		}
	}
	for _, p := range scope {
		switch p[0] {
		case BranchRoutes:
			t.Walk(p, func(at Path, leaf []byte) {
				route, err := apigen.DecodeProjectionRoute(leaf)
				placed := err == nil && len(at) == 5 && at[3] == RoutePlacement
				served := err == nil && len(at) == 6 && at[3] == RouteServing
				if !placed && !served {
					fail(at, "decoding route", cmp.Or(err, fmt.Errorf("path has %d elements", len(at))))
					return
				}
				space, deployment := int32(at[1]), int32(at[2])
				var logical netip.Prefix
				if placed {
					logical, err = prefix.PlacementCIDR(space, deployment, int32(route.Ordinal), int32(at[4]))
				} else {
					logical, err = prefix.InstanceCIDR(space, deployment, int32(at[4]))
				}
				if err != nil {
					fail(at, "deriving route prefix", err)
					return
				}
				peers[route.HostingNodeID] = struct{}{}
				routes = append(routes, apigen.ClusterNetMapRoute{LogicalPrefix: logical.String(), HostingNodeID: route.HostingNodeID})
			})
		case BranchDns:
			t.Walk(p, func(at Path, leaf []byte) {
				service, err := apigen.DecodeClusterNetMapService(leaf)
				if err != nil {
					fail(at, "decoding dns service", err)
					return
				}
				services = append(services, *service)
			})
		case BranchRules:
			t.Walk(p, func(at Path, leaf []byte) {
				rule, err := apigen.DecodeNetPolicyRule(leaf)
				if err != nil {
					fail(at, "decoding policy rule", err)
					return
				}
				ruleByPolicy[at[len(at)-1]] = *rule
			})
		}
	}
	if failure != nil {
		return nil, failure
	}

	nodes := make([]apigen.ClusterNetMapNode, 0, len(peers))
	for id := range peers {
		node, err := peerOf(t, nodeID, scope, id)
		if err != nil {
			return nil, err
		}
		nodes = append(nodes, node)
	}
	slices.SortFunc(nodes, func(a, b apigen.ClusterNetMapNode) int { return cmp.Compare(a.NodeID, b.NodeID) })
	slices.SortFunc(routes, func(a, b apigen.ClusterNetMapRoute) int {
		if c := strings.Compare(a.LogicalPrefix, b.LogicalPrefix); c != 0 {
			return c
		}
		return cmp.Compare(a.HostingNodeID, b.HostingNodeID)
	})
	slices.SortFunc(services, func(a, b apigen.ClusterNetMapService) int {
		if c := cmp.Compare(a.SpaceID, b.SpaceID); c != 0 {
			return c
		}
		if c := strings.Compare(a.Name, b.Name); c != 0 {
			return c
		}
		return cmp.Compare(a.DeploymentID, b.DeploymentID)
	})
	rules := make([]apigen.NetPolicyRule, 0, len(ruleByPolicy))
	for _, id := range slices.Sorted(mapKeys(ruleByPolicy)) {
		rules = append(rules, ruleByPolicy[id])
	}
	slices.SortStableFunc(rules, compareRules)

	return &apigen.ClusterNetMap{
		TargetNodeID:   nodeID,
		UlaPrefix:      prefix.Bytes(),
		Nodes:          nodes,
		Routes:         routes,
		NodeChangedSeq: seq,
		PolicyRules:    rules,
		DnsServices:    services,
	}, nil
}

func mapKeys[V any](m map[uint64]V) func(yield func(uint64) bool) {
	return func(yield func(uint64) bool) {
		for k := range m {
			if !yield(k) {
				return
			}
		}
	}
}

func compareRules(a, b apigen.NetPolicyRule) int {
	if c := comparePeers(a.Source, b.Source); c != 0 {
		return c
	}
	if c := comparePeers(a.Destination, b.Destination); c != 0 {
		return c
	}
	if c := cmp.Compare(len(a.Ports), len(b.Ports)); c != 0 {
		return c
	}
	for i := range a.Ports {
		if c := cmp.Compare(a.Ports[i].Protocol, b.Ports[i].Protocol); c != 0 {
			return c
		}
		if c := cmp.Compare(a.Ports[i].Range.Start, b.Ports[i].Range.Start); c != 0 {
			return c
		}
		if c := cmp.Compare(a.Ports[i].Range.End, b.Ports[i].Range.End); c != 0 {
			return c
		}
	}
	return 0
}

func comparePeers(a, b apigen.NetPolicyPeer) int {
	if c := cmp.Compare(a.SpaceID, b.SpaceID); c != 0 {
		return c
	}
	return cmp.Compare(a.DeploymentID, b.DeploymentID)
}

func Assigned(t *Tree, nodeID uint64) ([]apigen.NodeInstance, error) {
	out := []apigen.NodeInstance{}
	var failure error
	t.Walk(Path{BranchNodeExclusive, nodeID, NodeAssigned}, func(at Path, leaf []byte) {
		row, err := apigen.DecodeNodeInstance(leaf)
		if err != nil {
			failure = fmt.Errorf("decoding assignment %v: %w", at, err)
			return
		}
		out = append(out, *row)
	})
	return out, failure
}

func Live(t *Tree, nodeID uint64) (apigen.NodeDeployments, error) {
	leaf, ok := t.Leaf(Path{BranchNodeExclusive, nodeID, NodeLive})
	if !ok {
		return apigen.NodeDeployments{}, fmt.Errorf("projection tree has no live deployments for node %d", nodeID)
	}
	live, err := apigen.DecodeNodeDeployments(leaf)
	if err != nil {
		return apigen.NodeDeployments{}, err
	}
	if live.LiveIds == nil {
		live.LiveIds = []uint64{}
	}
	return *live, nil
}

type Derived struct {
	Seq       int64
	Snapshot  bool
	Instances []apigen.NodeInstance
	Live      *apigen.NodeDeployments
	Map       *apigen.ClusterNetMap
}

type Follower struct {
	nodeID   uint64
	held     *Received
	spine    *apigen.ProjectionFrame
	changed  []Path
	snapshot bool
}

func NewFollower(nodeID uint64) *Follower { return &Follower{nodeID: nodeID} }

func (f *Follower) Held() *Received { return f.held }

func assignedUnder(t *Tree, at Path) (map[uint64]apigen.NodeInstance, error) {
	out := make(map[uint64]apigen.NodeInstance)
	var failure error
	t.Walk(at, func(p Path, leaf []byte) {
		row, err := apigen.DecodeNodeInstance(leaf)
		if err != nil {
			failure = fmt.Errorf("decoding assignment %v: %w", p, err)
			return
		}
		out[p[len(p)-1]] = *row
	})
	return out, failure
}

// After an error the follower holds nothing, and the next frame it accepts is
// a snapshot.
func (f *Follower) Apply(in *apigen.ProjectionFrame) (*Derived, error) {
	out, err := f.apply(in)
	if err != nil {
		f.held, f.spine, f.changed = nil, nil, nil
	}
	return out, err
}

func (f *Follower) apply(in *apigen.ProjectionFrame) (*Derived, error) {
	out := &Derived{Seq: in.Seq, Snapshot: in.Snapshot, Instances: []apigen.NodeInstance{}}
	assigned := Path{BranchNodeExclusive, f.nodeID, NodeAssigned}
	live := Path{BranchNodeExclusive, f.nodeID, NodeLive}
	liveChanged, mapChanged := in.Snapshot, in.Snapshot
	var regions []Path
	before := make(map[uint64]apigen.NodeInstance)
	if !in.Snapshot && f.held != nil {
		for i := range in.Changes {
			at := Path(in.Changes[i].Path.Elements)
			switch {
			case at.HasPrefix(assigned):
				regions = append(regions, at)
			case assigned.HasPrefix(at):
				regions = append(regions, assigned)
				liveChanged, mapChanged = true, true
			case ComparePaths(at, live) == 0:
				liveChanged = true
			default:
				mapChanged = true
			}
		}
		for _, region := range regions {
			rows, err := assignedUnder(f.held.Tree, region)
			if err != nil {
				return nil, err
			}
			maps.Copy(before, rows)
		}
	}
	held, err := Receive(f.held, f.nodeID, in)
	if err != nil {
		return nil, err
	}
	f.held = held
	f.remember(in)
	if in.Snapshot {
		regions = []Path{assigned}
	}
	after := make(map[uint64]apigen.NodeInstance)
	for _, region := range regions {
		rows, err := assignedUnder(held.Tree, region)
		if err != nil {
			return nil, err
		}
		maps.Copy(after, rows)
	}
	watermarks := make(map[uint64]apigen.Maybe[time.Time], len(in.StatusWatermarks))
	for i := range in.StatusWatermarks {
		watermarks[in.StatusWatermarks[i].InstanceID] = in.StatusWatermarks[i].UpdatedAt
	}
	for _, id := range slices.Sorted(maps.Keys(after)) {
		row := after[id]
		row.StatusWatermark = watermarks[id]
		out.Instances = append(out.Instances, row)
	}
	for _, id := range slices.Sorted(maps.Keys(before)) {
		if _, still := after[id]; still {
			continue
		}
		row := before[id]
		row.Instance.State = apigen.ScheduledInstanceTarget_SCHEDULED_INSTANCE_TARGET_FINALIZED
		out.Instances = append(out.Instances, row)
	}
	if liveChanged {
		value, err := Live(held.Tree, f.nodeID)
		if err != nil {
			return nil, err
		}
		out.Live = &value
	}
	if mapChanged {
		out.Map, err = AssembleMap(held.Tree, f.nodeID, held.Scope, in.Seq)
		if err != nil {
			return nil, err
		}
	}
	return out, nil
}

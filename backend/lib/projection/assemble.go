package projection

import (
	"fmt"
	"maps"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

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
	if live.Live == nil {
		live.Live = []apigen.LiveDeployment{}
	}
	return *live, nil
}

// ProfileOf reads the profile the node references with its version, and nil
// when the tree holds none.
func ProfileOf(t *Tree, nodeID uint64) (*apigen.DesiredProfile, error) {
	leaf, ok := t.Leaf(Path{BranchNodeExclusive, nodeID, NodeProfile})
	if !ok {
		return nil, nil
	}
	held, err := apigen.DecodeDesiredProfile(leaf)
	if err != nil {
		return nil, fmt.Errorf("decoding the profile of node %d: %w", nodeID, err)
	}
	return held, nil
}

// NodeOf reads the node's own entity and the version the state holds it at,
// and nil when the tree holds none.
func NodeOf(t *Tree, nodeID uint64) (*apigen.NodeEntityLeaf, error) {
	leaf, ok := t.Leaf(Path{BranchNodeExclusive, nodeID, NodeEntity})
	if !ok {
		return nil, nil
	}
	held, err := apigen.DecodeNodeEntityLeaf(leaf)
	if err != nil {
		return nil, fmt.Errorf("decoding the entity of node %d: %w", nodeID, err)
	}
	held.Node.ID = nodeID
	return held, nil
}

type Derived struct {
	BlockSeq int64
	Snapshot bool
	// NodeStatusVersion is, on a snapshot, the version of the latest status
	// the primary holds of the reconciliation of the node, 0 for none.
	NodeStatusVersion uint32
	Instances         []apigen.NodeInstance
	Live              *apigen.NodeDeployments
	// NetChanged reports that the frame changed a path the node's network
	// reads. Follower.Net reads it.
	NetChanged bool
	// AcmeChanged reports that the frame changed an attempt the node holds.
	// Acme is then every attempt the node holds, in order of id.
	AcmeChanged bool
	Acme        []apigen.NodeAcmeAttempt
	// NodeChanged reports that the frame changed the node's own entity.
	// Node is then that entity, nil when the tree holds none.
	NodeChanged bool
	Node        *apigen.NodeEntityLeaf
	// ProfileChanged reports that the frame changed the profile the node
	// references. Profile is then that profile, nil when it references none.
	ProfileChanged bool
	Profile        *apigen.DesiredProfile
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
	out := &Derived{BlockSeq: in.BlockSeq, Snapshot: in.Snapshot, NodeStatusVersion: in.NodeStatusVersion, Instances: []apigen.NodeInstance{}}
	assigned := Path{BranchNodeExclusive, f.nodeID, NodeAssigned}
	live := Path{BranchNodeExclusive, f.nodeID, NodeLive}
	entity := Path{BranchNodeExclusive, f.nodeID, NodeEntity}
	profile := Path{BranchNodeExclusive, f.nodeID, NodeProfile}
	liveChanged, netChanged, acmeChanged, nodeChanged := in.Snapshot, in.Snapshot, in.Snapshot, in.Snapshot
	profileChanged := in.Snapshot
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
				liveChanged, netChanged, nodeChanged, profileChanged = true, true, true, true
			case ComparePaths(at, live) == 0:
				liveChanged = true
			case ComparePaths(at, entity) == 0:
				nodeChanged = true
			case ComparePaths(at, profile) == 0:
				profileChanged = true
			case at[0] == BranchAcme:
				acmeChanged = true
			default:
				netChanged = true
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
	watermarks := make(map[uint64]uint32, len(in.StatusWatermarks))
	for i := range in.StatusWatermarks {
		watermarks[in.StatusWatermarks[i].InstanceID] = in.StatusWatermarks[i].Version
	}
	for _, id := range slices.Sorted(maps.Keys(after)) {
		row := after[id]
		row.StatusVersion = watermarks[id]
		out.Instances = append(out.Instances, row)
	}
	for _, id := range slices.Sorted(maps.Keys(before)) {
		if _, still := after[id]; still {
			continue
		}
		row := before[id]
		row.Instance.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
		out.Instances = append(out.Instances, row)
	}
	if liveChanged {
		value, err := Live(held.Tree, f.nodeID)
		if err != nil {
			return nil, err
		}
		out.Live = &value
	}
	out.NetChanged = netChanged
	if acmeChanged {
		attempts, err := ReadAcme(held.Tree)
		if err != nil {
			return nil, err
		}
		out.AcmeChanged, out.Acme = true, attempts
	}
	if nodeChanged {
		node, err := NodeOf(held.Tree, f.nodeID)
		if err != nil {
			return nil, err
		}
		out.NodeChanged, out.Node = true, node
	}
	if profileChanged {
		desired, err := ProfileOf(held.Tree, f.nodeID)
		if err != nil {
			return nil, err
		}
		out.ProfileChanged, out.Profile = true, desired
	}
	return out, nil
}

package projection

import (
	"fmt"
	"maps"
	"slices"
	"time"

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

type Derived struct {
	BlockSeq  int64
	Snapshot  bool
	Instances []apigen.NodeInstance
	Live      *apigen.NodeDeployments
	// NetChanged reports that the frame changed a path the node's network
	// reads. Follower.Net reads it.
	NetChanged bool
	// AcmeChanged reports that the frame changed an attempt the node holds.
	// Acme is then every attempt the node holds, in order of id.
	AcmeChanged bool
	Acme        []apigen.AcmeIssuanceAttempt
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
	out := &Derived{BlockSeq: in.BlockSeq, Snapshot: in.Snapshot, Instances: []apigen.NodeInstance{}}
	assigned := Path{BranchNodeExclusive, f.nodeID, NodeAssigned}
	live := Path{BranchNodeExclusive, f.nodeID, NodeLive}
	liveChanged, netChanged, acmeChanged := in.Snapshot, in.Snapshot, in.Snapshot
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
				liveChanged, netChanged = true, true
			case ComparePaths(at, live) == 0:
				liveChanged = true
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
	return out, nil
}

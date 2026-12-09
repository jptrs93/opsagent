package state

import (
	"context"
	"maps"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/noderesources"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const defaultInstanceOrdinal uint32 = 0
const drainTimeout = 30 * time.Second

// scheduler is what the rules read beside the tables. It is built with the
// engine and edited on the engine's goroutine alone.
type scheduler struct {
	bootSeq  int64
	bootTime time.Time
	// routeChanged is the number of the last block that changed the routes
	// of each member node. applied is how far each node that reports has
	// applied.
	routeChanged map[uint64]int64
	applied      map[uint64]int64
	held         bool
}

func newScheduler(seq int64, fold *projection.Fold) scheduler {
	sc := scheduler{bootSeq: seq, bootTime: time.Now(), routeChanged: map[uint64]int64{}, applied: map[uint64]int64{}}
	fold.Take()
	for _, nodeID := range fold.Members() {
		sc.routeChanged[nodeID] = seq
	}
	return sc
}

// routesChanged stamps the nodes whose routes the block at seq changed.
func (sc *scheduler) routesChanged(fold *projection.Fold, changes projection.Changes, seq int64) {
	for _, nodeID := range changes.Nodes {
		if !fold.IsMember(nodeID) {
			delete(sc.routeChanged, nodeID)
			continue
		}
		delta := changes.Deltas[nodeID]
		if delta == nil {
			continue
		}
		if _, known := sc.routeChanged[nodeID]; !known || projection.NodeRouteChanged(delta) {
			sc.routeChanged[nodeID] = seq
		}
	}
}

// decisionInForce reports whether every node whose routes changed at or after
// seq has applied that change. A node that has not reported holds no routes
// and is not counted.
func (sc *scheduler) decisionInForce(seq int64) bool {
	for nodeID, at := range sc.routeChanged {
		if at < seq {
			continue
		}
		if applied, ok := sc.applied[nodeID]; ok && applied < at {
			return false
		}
	}
	return true
}

// RouteChanged is, for each member node, the number of the last block that
// changed its routes.
func (s *Engine) RouteChanged() map[uint64]int64 {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	return maps.Clone(s.scheduler.routeChanged)
}

// DecisionInForce reports whether the routing of the block numbered seq is
// applied by every node whose routes it changed.
func (s *Engine) DecisionInForce(seq int64) bool {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	return s.scheduler.decisionInForce(seq)
}

// HoldScheduler is for tests. While held, the rules do not run at the cut of
// a block, so a test can write instances by hand, as the state a start
// would find.
func (s *Engine) HoldScheduler(held bool) {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	s.scheduler.held = held
}

// RecordApplied notes how far a node has applied, as the stamp of the newest
// map it reports cleanly applied, and has the rules look at every draining
// deployment.
func (s *Engine) RecordApplied(nodeID uint64, appliedSeq int64) {
	<-s.QueueOperation(s.Self(), func(q *pq.Queries, b *Block) {
		if current, ok := s.scheduler.applied[nodeID]; ok && current >= appliedSeq {
			return
		}
		s.scheduler.applied[nodeID] = appliedSeq
		b.Schedule(must(q.ListDrainingDeploymentIDs(context.Background()))...)
	})
}

// ForgetNode drops what a node reported when its session ends. A node that
// is not connected holds no decision back: it takes a whole snapshot when it
// connects again.
func (s *Engine) ForgetNode(nodeID uint64) {
	<-s.QueueOperation(s.Self(), func(q *pq.Queries, b *Block) {
		if _, tracked := s.scheduler.applied[nodeID]; !tracked {
			return
		}
		delete(s.scheduler.applied, nodeID)
		b.Schedule(must(q.ListDrainingDeploymentIDs(context.Background()))...)
	})
}

// reconcile runs the rules for the deployments the operation wrote to and
// those it marked on the block, until nothing changes. What the rules write
// is the events of the primary, at the time of the operation. It returns no
// error: nothing in it rejects a write, and a storage failure has stopped the
// process.
func (s *Engine) reconcile(ctx context.Context, q *pq.Queries, b *Block, written []apigen.Applied) {
	if s.scheduler.held {
		return
	}
	affected := map[uint64]bool{}
	freed := map[uint64]bool{}
	for i := range written {
		m := &written[i].Mutation
		switch m.Type() {
		case apigen.CoreEntityType_CORE_ENTITY_NODE:
			freed[m.EntityID()] = true
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			affected[m.EntityID()] = true
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			if e := m.Entity(); e != nil && e.Value.Instance != nil {
				affected[e.Value.Instance.Deployment.DeploymentID] = true
			}
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			if inst := found(q.GetInstance(ctx, m.EntityID())); inst != nil {
				affected[inst.Value.Deployment.DeploymentID] = true
			}
		}
	}
	for _, id := range b.schedule {
		affected[id] = true
	}
	ids := make([]uint64, 0, len(affected))
	for id := range affected {
		if id != 0 {
			ids = append(ids, id)
		}
	}
	slices.Sort(ids)
	if len(ids)+len(freed) == 0 {
		return
	}
	evicted := evictedNodeIDs(ctx, q)
	for {
		for _, id := range ids {
			for {
				cfg, instances := readSchedulingState(ctx, q, id)
				pass := schedulerPass{ctx: ctx, q: q, seq: b.Seq(), block: b, now: b.now, scheduler: &s.scheduler, evicted: evicted, freed: freed}
				pass.step(cfg, instances)
				if !pass.changed {
					break
				}
			}
		}
		if len(freed) == 0 {
			return
		}
		ids = pendingOn(ctx, q, freed)
		clear(freed)
	}
}

// pendingOn is the deployments that hold a pending instance on one of the
// nodes.
func pendingOn(ctx context.Context, q *pq.Queries, nodes map[uint64]bool) []uint64 {
	var ids []uint64
	for _, nodeID := range slices.Sorted(maps.Keys(nodes)) {
		ids = append(ids, must(q.ListPendingDeploymentIDsForNode(ctx, nodeID))...)
	}
	slices.Sort(ids)
	return slices.Compact(ids)
}

type schedulerPass struct {
	ctx       context.Context
	q         *pq.Queries
	seq       int64
	block     *Block
	now       time.Time
	scheduler *scheduler
	evicted   map[uint64]bool
	// freed is the nodes on which the pass finalised an instance that held
	// what it reserves. The pending instances of each are looked at next.
	freed   map[uint64]bool
	changed bool
}

func evictedNodeIDs(ctx context.Context, q *pq.Queries) map[uint64]bool {
	rows := must(q.ListNodeRows(ctx, []int64{int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED)}))
	out := make(map[uint64]bool, len(rows))
	for _, row := range rows {
		out[row.Event.NodeID] = true
	}
	return out
}

func (p *schedulerPass) write(kind apigen.MutationKind, inst *apigen.Instance) apigen.WriteMetadata {
	p.changed = true
	return p.block.Apply(p.ctx, pq.InstanceMutation(kind, inst))[0].Metadata
}

func (p *schedulerPass) set(instance *schedulingInstance, target apigen.InstanceTarget) {
	if instance.Event.Value.State == target {
		return
	}
	instance.Event.Value.State = target
	instance.Event.Value.PendingResource = 0
	instance.Event.Meta = p.write(pq.Update, &instance.Event.Value)
}

func (p *schedulerPass) finalize(instance *schedulingInstance, ending apigen.InstanceEnding) {
	if instance.Event.Value.State.OnNode() {
		p.freed[instance.Event.Value.NodeID] = true
	}
	instance.Event.Value.Ending = ending
	p.set(instance, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
}

// short is the resource the node of a deployment is short of for one more
// instance of it, or 0 when the instance fits. It reads what the instances
// placed on the node reserve, each by the version it pins, against the
// capacity the node states less the memory reserve.
func (p *schedulerPass) short(cfg *apigen.DeploymentRecord) apigen.PendingResource {
	need := noderesources.Of(cfg.Deployment.Resources())
	if need.Zero() {
		return 0
	}
	nodeID := cfg.Deployment.PlacementNodeID()
	node := must(p.q.GetNodeRowByID(p.ctx, nodeID))
	var used noderesources.Amount
	for _, event := range must(p.q.ListPlacedInstancesForNode(p.ctx, nodeID)) {
		pinned := must(p.q.GetDeploymentVersion(p.ctx, event.Value.Deployment.DeploymentID, event.Value.Deployment.Version))
		used.Add(noderesources.Of(pinned.Deployment.Resources()))
	}
	return noderesources.Short(need, used, noderesources.Placeable(node.Event.Value.Reported.Capacity.Value))
}

func (p *schedulerPass) step(cfg *apigen.DeploymentRecord, instances []schedulingInstance) {
	running := cfg != nil && !cfg.Deleted && cfg.WorkloadRunning()
	for i := range instances {
		entry := &instances[i]
		inst := entry.Event.Value
		obsolete := cfg != nil && inst.Deployment.Version != cfg.Version() && inst.InstanceOrdinal == defaultInstanceOrdinal
		if inst.State == apigen.InstanceTarget_INSTANCE_TARGET_PENDING {
			if !running || obsolete {
				p.finalize(entry, apigen.InstanceEnding_INSTANCE_ENDING_NEVER_PLACED)
			}
			continue
		}
		retire := !running || obsolete && (cfg.EffectiveUpgradeStrategy() == apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE || inst.State == apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY)
		if retire && inst.State.WantsRunning() {
			p.set(entry, apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE)
		}
		p.finalizeStopped(entry)
	}
	if running && cfg.Deployment.PlacementNodeID() > 0 && !p.evicted[cfg.Deployment.PlacementNodeID()] {
		var exact *schedulingInstance
		serving, blocked := false, false
		for i := range instances {
			entry := &instances[i]
			inst := entry.Event.Value
			if inst.InstanceOrdinal != defaultInstanceOrdinal {
				continue
			}
			if inst.State == apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING {
				serving = true
			}
			if inst.Deployment.Version == cfg.Version() && (inst.State.WantsRunning() || inst.State == apigen.InstanceTarget_INSTANCE_TARGET_PENDING) {
				exact = entry
			}
			if cfg.EffectiveUpgradeStrategy() == apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE && inst.State == apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE {
				blocked = true
			}
		}
		placed := apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
		if serving {
			placed = apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY
		}
		if exact == nil && !blocked {
			inst := newInstance(p.ctx, p.q, cfg, defaultInstanceOrdinal, placed)
			if short := p.short(cfg); short != 0 {
				inst.State, inst.PendingResource = apigen.InstanceTarget_INSTANCE_TARGET_PENDING, short
			}
			p.write(pq.Create, inst)
		}
		if exact != nil && exact.Event.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_PENDING {
			if short := p.short(cfg); short == 0 {
				p.set(exact, placed)
			} else if short != exact.Event.Value.PendingResource {
				exact.Event.Value.PendingResource = short
				exact.Event.Meta = p.write(pq.Update, &exact.Event.Value)
			}
		} else if exact != nil {
			target := exact.Event.Value.State
			ready := exact.Status.Runner.Present && exact.Status.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_RUNNING
			if ready && (target == apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY || target == apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING) {
				p.promote(exact, instances)
			} else if target == apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY {
				for i := range instances {
					old := &instances[i]
					if old.Event.Value.ID < exact.Event.Value.ID && old.Event.Value.InstanceOrdinal == exact.Event.Value.InstanceOrdinal && old.Event.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING && terminalRunnerStatus(old.Status.Runner) {
						p.promote(exact, instances)
						break
					}
				}
			}
		}
	}
	for i := range instances {
		entry := &instances[i]
		if entry.Event.Value.State != apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING {
			continue
		}
		drained := entry.Event.Meta.Acceptance
		if drained.BlockSeq >= p.seq {
			continue
		}
		adopted := drained.BlockSeq <= p.scheduler.bootSeq
		deadline := time.UnixMilli(drained.Time).Add(drainTimeout)
		if adopted {
			deadline = p.scheduler.bootTime.Add(drainTimeout)
		}
		applied := !adopted && p.scheduler.decisionInForce(drained.BlockSeq)
		if !applied && p.now.Before(deadline) {
			continue
		}
		p.set(entry, apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE)
		p.finalizeStopped(entry)
	}
}

func (p *schedulerPass) promote(current *schedulingInstance, instances []schedulingInstance) {
	for i := range instances {
		old := &instances[i]
		inst := old.Event.Value
		if inst.ID >= current.Event.Value.ID || inst.InstanceOrdinal != current.Event.Value.InstanceOrdinal || !inst.State.WantsRunning() || inst.State == apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING {
			continue
		}
		p.set(old, apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING)
	}
	p.set(current, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
}

func terminalRunnerStatus(runner apigen.Maybe[apigen.RunnerStatus]) bool {
	if !runner.Present {
		return false
	}
	status := runner.Value.Status
	return status == apigen.RunningStatus_RUNNING_STATUS_STOPPED || status == apigen.RunningStatus_RUNNING_STATUS_NO_DEPLOYMENT
}

func (p *schedulerPass) finalizeStopped(instance *schedulingInstance) {
	if instance.Event.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE && terminalRunnerStatus(instance.Status.Runner) {
		p.finalize(instance, apigen.InstanceEnding_INSTANCE_ENDING_CONFIRMED)
	}
}

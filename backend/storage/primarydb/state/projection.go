package state

import (
	"context"
	"database/sql"
	"errors"
	"log/slog"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// Projection is the fold that holds the node projection tree. The mutations
// of a block edit it as b.Apply writes the tables, so it is read only under
// the write lock: inside a Subscribe callback, or inside View.
func (s *Engine) Projection() *projection.Fold { return s.fold }

func (s *Engine) View(read func()) {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	read()
}

// CheckProjection compares what a run of blocks left in memory with what a
// start builds from the tables: the node projection tree and the state trees.
func (s *Engine) CheckProjection(ctx context.Context) error {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	fresh := projection.NewFold()
	if err := seedProjection(ctx, s.q, fresh, s.fold.BlockSeq()); err != nil {
		return err
	}
	if err := projection.Diff(s.fold, fresh); err != nil {
		return err
	}
	return s.checkStateTrees(ctx)
}

func (s *Engine) foldApplied(ctx context.Context, q *pq.Queries, seq int64, applied []apigen.Applied) {
	err := s.fold.Apply(seq, applied)
	if err == nil {
		return
	}
	slog.ErrorContext(ctx, "node projection fold failed; rebuilding the tree from the tables", "err", err)
	if err := seedProjection(ctx, q, s.fold, seq); err != nil {
		s.fatal(ctx, err)
	}
}

func seedProjection(ctx context.Context, q *pq.Queries, fold *projection.Fold, seq int64) error {
	var in projection.Inputs
	config, err := q.GetSystemConfig(ctx)
	switch {
	case errors.Is(err, sql.ErrNoRows):
	case err != nil:
		return err
	default:
		decoded, err := apigen.DecodeSystemConfig(config.ConfigBlob)
		if err != nil {
			return err
		}
		in.Prefix = decoded.NetworkUlaPrefix
	}
	nodes, err := q.ListNodeRows(ctx, pq.MemberNodeStatuses)
	if err != nil {
		return err
	}
	in.NodeVersions = make(map[uint64]uint32, len(nodes))
	for i := range nodes {
		node := nodes[i].Event.Value
		node.ID = nodes[i].Event.NodeID
		in.Nodes = append(in.Nodes, &node)
		in.NodeVersions[node.ID] = nodes[i].Event.Meta.Authorship.Version
	}
	if in.Deployments, err = q.ListActiveDeployments(ctx); err != nil {
		return err
	}
	if in.Instances, err = q.ListLiveInstanceStates(ctx); err != nil {
		return err
	}
	if in.StatusVersions, err = q.LiveInstanceStatusVersions(ctx); err != nil {
		return err
	}
	if in.NodeStatusVersions, err = q.NodeReportedStatusVersions(ctx); err != nil {
		return err
	}
	policies, err := q.ListNetworkPolicies(ctx)
	if err != nil {
		return err
	}
	for _, event := range policies {
		policy := event.Value
		policy.ID = event.NetworkPolicyID
		in.Policies = append(in.Policies, &policy)
	}
	attempts, err := q.ListAcmeIssuanceAttempts(ctx)
	if err != nil {
		return err
	}
	for _, event := range attempts {
		in.Attempts = append(in.Attempts, &apigen.NodeAcmeAttempt{Attempt: event.Value, Version: event.Meta.Authorship.Version})
	}
	profiles, err := q.ListNodeProfiles(ctx)
	if err != nil {
		return err
	}
	for _, event := range profiles {
		in.Profiles = append(in.Profiles, &apigen.DesiredProfile{Profile: event.Value, Version: uint64(event.Meta.Authorship.Version)})
	}
	fold.Seed(seq, in)
	return nil
}

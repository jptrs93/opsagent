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
// of a commit edit it as q.Apply writes the tables, so it is read only under
// the write lock: inside a Subscribe callback, or inside View.
func (s *Service) Projection() *projection.Fold { return s.fold }

func (s *Service) View(read func()) {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	read()
}

func (s *Service) CheckProjection(ctx context.Context) error {
	s.Mu.Lock()
	defer s.Mu.Unlock()
	fresh := projection.NewFold()
	if err := seedProjection(ctx, s.q, fresh, s.fold.Seq()); err != nil {
		return err
	}
	return projection.Diff(s.fold, fresh)
}

func (s *Service) foldApplied(ctx context.Context, q *pq.Queries, seq int64, applied []apigen.CoreMutation) {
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
	for i := range nodes {
		node := nodes[i].Event.Value
		node.ID = nodes[i].Event.NodeID
		in.Nodes = append(in.Nodes, &node)
	}
	if in.Deployments, err = q.ListActiveDeployments(ctx); err != nil {
		return err
	}
	if in.Instances, err = q.ListLiveInstanceStates(ctx); err != nil {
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
		attempt := event.Value
		in.Attempts = append(in.Attempts, &attempt)
	}
	fold.Seed(seq, in)
	return nil
}

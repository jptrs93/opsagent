package deployments

import (
	"context"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func Active(q *pq.Queries, predicate storage.DeploymentPredicate) []apigen.DeploymentRecord {
	records := erru.Must(q.ListActiveDeployments(context.Background()))
	out := make([]apigen.DeploymentRecord, 0, len(records))
	for _, cfg := range records {
		if predicate != nil && !predicate(*cfg) {
			continue
		}
		out = append(out, *cfg)
	}
	return out
}

func Deleted(q *pq.Queries, predicate storage.DeploymentPredicate, limit int) []pq.DeletedDeployment {
	records := erru.Must(q.ListDeletedDeployments(context.Background()))
	out := make([]pq.DeletedDeployment, 0, limit)
	for _, d := range records {
		if predicate != nil && !predicate(*d.Last) {
			continue
		}
		out = append(out, d)
		if limit > 0 && len(out) == limit {
			break
		}
	}
	return out
}

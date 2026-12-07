package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// ReducedTypes is every entity type the tables hold.
func ReducedTypes() []apigen.CoreEntityType { return reducedTypes }

// DeploymentTally is what a deployment holds, as the prune classes of its
// versions, its instances and their statuses are counted from.
type DeploymentTally struct {
	Deleted bool
	// Versions is every version, the one that deleted the deployment
	// included. CurrentVersions is the current version of a deployment that
	// is not deleted and each version an instance that is not final runs.
	Versions        uint64
	CurrentVersions uint64
	// Instances is every instance, and RunningInstances those that are not
	// final.
	Instances        uint64
	RunningInstances uint64
	// Statuses is every status of every instance. RunningStatuses is those
	// of the instances that are not final, and RunningReported how many of
	// those instances have a status.
	Statuses        uint64
	RunningStatuses uint64
	RunningReported uint64
}

type deploymentTallying struct {
	DeploymentTally
	newest  uint32
	running map[uint32]struct{}
}

// DeploymentTallies counts what each deployment holds, the deleted ones
// included. With an id it counts that deployment alone, which has no entry
// when the tables hold no version of it. The statuses of an instance are
// counted as the version of its latest status: the versions number from 1
// with no gap and no rule prunes one.
func (q *Queries) DeploymentTallies(ctx context.Context, id uint64) (map[uint64]DeploymentTally, error) {
	where, args := ``, []any{}
	if id != 0 {
		where, args = ` WHERE deployment_id = ?`, []any{id}
	}
	tallies := map[uint64]*deploymentTallying{}
	versions, err := q.db.QueryContext(ctx, `SELECT deployment_id, COUNT(*), MAX(version), MAX(deleted) FROM deployment_versions`+where+` GROUP BY deployment_id`, args...)
	if err != nil {
		return nil, err
	}
	defer versions.Close()
	for versions.Next() {
		t := &deploymentTallying{running: map[uint32]struct{}{}}
		var deployment uint64
		if err := versions.Scan(&deployment, &t.Versions, &t.newest, &t.Deleted); err != nil {
			return nil, err
		}
		tallies[deployment] = t
	}
	if err := versions.Err(); err != nil {
		return nil, err
	}
	instances, err := q.db.QueryContext(ctx, `SELECT deployment_id, deployment_version, state != ?,
COALESCE((SELECT MAX(n) FROM scheduled_instance_status_history h WHERE h.scheduled_instance_id = scheduled_instances.id), 0)
FROM scheduled_instances`+where, append([]any{int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)}, args...)...)
	if err != nil {
		return nil, err
	}
	defer instances.Close()
	for instances.Next() {
		var deployment, statuses uint64
		var version uint32
		var running bool
		if err := instances.Scan(&deployment, &version, &running, &statuses); err != nil {
			return nil, err
		}
		t := tallies[deployment]
		t.Instances++
		t.Statuses += statuses
		if !running {
			continue
		}
		t.RunningInstances++
		t.RunningStatuses += statuses
		if statuses > 0 {
			t.RunningReported++
		}
		t.running[version] = struct{}{}
	}
	if err := instances.Err(); err != nil {
		return nil, err
	}
	out := make(map[uint64]DeploymentTally, len(tallies))
	for deployment, t := range tallies {
		if !t.Deleted {
			t.running[t.newest] = struct{}{}
		}
		t.CurrentVersions = uint64(len(t.running))
		out[deployment] = t.DeploymentTally
	}
	return out, nil
}

// Pruned is what the prune rules removed of one entity type: the entities,
// and the versions of them. A status is counted as a version.
type Pruned struct {
	Entities uint64
	Versions uint64
}

// PrunedCounts is what the prune rules removed, by entity type.
func (q *Queries) PrunedCounts(ctx context.Context) (map[apigen.CoreEntityType]Pruned, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT entity_type, entities, versions FROM pruned_counts`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[apigen.CoreEntityType]Pruned{}
	for rows.Next() {
		var t int64
		var p Pruned
		if err := rows.Scan(&t, &p.Entities, &p.Versions); err != nil {
			return nil, err
		}
		out[apigen.CoreEntityType(t)] = p
	}
	return out, rows.Err()
}

func (q *Queries) addPruned(ctx context.Context, t apigen.CoreEntityType, entities, versions int64) error {
	if entities == 0 && versions == 0 {
		return nil
	}
	return q.exec(ctx, `INSERT INTO pruned_counts (entity_type, entities, versions) VALUES (?, ?, ?)
ON CONFLICT (entity_type) DO UPDATE SET entities = entities + excluded.entities, versions = versions + excluded.versions`, int64(t), entities, versions)
}

var statusParents = map[apigen.CoreEntityType]apigen.CoreEntityType{
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:      apigen.CoreEntityType_CORE_ENTITY_INSTANCE,
	apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS: apigen.CoreEntityType_CORE_ENTITY_NODE,
	apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS: apigen.CoreEntityType_CORE_ENTITY_NODE,
}

// versionTables is the table that holds the versions of an entity type whose
// delete prunes them, with the column that names the entity.
var versionTables = map[apigen.CoreEntityType][2]string{
	apigen.CoreEntityType_CORE_ENTITY_SECRET:               {"secret_versions", "secret_id"},
	apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:          {"config_versions", "config_id"},
	apigen.CoreEntityType_CORE_ENTITY_ASSET:                {"asset_versions", "asset_id"},
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:      {"scheduled_instance_status_history", "scheduled_instance_id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS: {"node_observed_status_history", "node_id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS: {"node_reported_status_history", "node_id"},
}

// countDelete counts what the delete of an entity prunes, before its rows
// go: the entity when the tables hold it, and its versions. The delete of a
// deployment prunes nothing.
func (q *Queries) countDelete(ctx context.Context, t apigen.CoreEntityType, id uint64, held bool) error {
	if t == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT {
		return nil
	}
	var entities, versions int64
	if _, status := statusParents[t]; held && !status {
		entities = 1
	}
	if table, ok := versionTables[t]; ok {
		if err := q.db.QueryRowContext(ctx, fmt.Sprintf(`SELECT COUNT(*) FROM %s WHERE %s = ?`, table[0], table[1]), id).Scan(&versions); err != nil {
			return err
		}
	}
	return q.addPruned(ctx, t, entities, versions)
}

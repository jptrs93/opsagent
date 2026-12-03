package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"reflect"
	"sort"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
)

// ErrDeploymentUnchanged reports an update that changes no facet of the
// deployment. Nothing is written.
var ErrDeploymentUnchanged = errors.New("deployment unchanged")

const deploymentVersionColumns = `v.deployment_id, v.value, v.deleted, v.metadata`

const liveDeploymentVersionsFrom = `FROM deployments d JOIN deployment_versions v ON v.deployment_id = d.id AND v.version = d.version`

type deploymentVersionScan struct {
	id    uint64
	value []byte
	r     apigen.DeploymentRecord
}

func (s *deploymentVersionScan) fields() []any {
	return []any{&s.id, &s.value, &s.r.Deleted, metadataInto(&s.r.Metadata)}
}

// record decodes a version row. The version that deletes a deployment holds
// no document: its record carries the id and the metadata alone.
func (s *deploymentVersionScan) record() (*apigen.DeploymentRecord, error) {
	if !s.r.Deleted {
		def, err := apigen.DecodeDeployment(s.value)
		if err != nil {
			return nil, err
		}
		s.r.Deployment = *def
	}
	s.r.Deployment.ID = s.id
	return &s.r, nil
}

func scanDeploymentRecord(row scanner) (*apigen.DeploymentRecord, error) {
	var s deploymentVersionScan
	if err := row.Scan(s.fields()...); err != nil {
		return nil, err
	}
	return s.record()
}

func (q *Queries) NextDeploymentID(ctx context.Context) (uint64, error) {
	return q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
}

// GetDeploymentVersion returns a retained version: the current one of a
// deployment or one a retained instance pins.
func (q *Queries) GetDeploymentVersion(ctx context.Context, deploymentID uint64, version uint32) (*apigen.DeploymentRecord, error) {
	return scanDeploymentRecord(q.db.QueryRowContext(ctx, `SELECT `+deploymentVersionColumns+` FROM deployment_versions v WHERE v.deployment_id = ? AND v.version = ?`, deploymentID, version))
}

// GetLatestDeployment returns the current version of a live deployment, or
// sql.ErrNoRows when the deployment is deleted or unknown.
func (q *Queries) GetLatestDeployment(ctx context.Context, deploymentID uint64) (*apigen.DeploymentRecord, error) {
	return scanDeploymentRecord(q.db.QueryRowContext(ctx, `SELECT `+deploymentVersionColumns+` `+liveDeploymentVersionsFrom+` WHERE d.id = ?`, deploymentID))
}

// ListActiveDeployments returns the current version of every live deployment.
func (q *Queries) ListActiveDeployments(ctx context.Context) ([]*apigen.DeploymentRecord, error) {
	return q.queryDeploymentRecords(ctx, `SELECT `+deploymentVersionColumns+` `+liveDeploymentVersionsFrom+` ORDER BY d.id`)
}

// ListRetainedDeploymentVersions returns every retained version row in
// (deployment, version) order. The last row of a deleted deployment is the
// version that deleted it.
func (q *Queries) ListRetainedDeploymentVersions(ctx context.Context) ([]*apigen.DeploymentRecord, error) {
	return q.queryDeploymentRecords(ctx, `SELECT `+deploymentVersionColumns+` FROM deployment_versions v ORDER BY v.deployment_id, v.version`)
}

// ListRetainedVersionsOf returns the retained version rows of one deployment
// in version order.
func (q *Queries) ListRetainedVersionsOf(ctx context.Context, deploymentID uint64) ([]*apigen.DeploymentRecord, error) {
	return q.queryDeploymentRecords(ctx, `SELECT `+deploymentVersionColumns+` FROM deployment_versions v WHERE v.deployment_id = ? ORDER BY v.version`, deploymentID)
}

func (q *Queries) queryDeploymentRecords(ctx context.Context, query string, args ...any) ([]*apigen.DeploymentRecord, error) {
	rows, err := q.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var records []*apigen.DeploymentRecord
	for rows.Next() {
		record, err := scanDeploymentRecord(rows)
		if err != nil {
			return nil, err
		}
		records = append(records, record)
	}
	return records, rows.Err()
}

// deploymentLogRecords is a deployment's history, oldest first, read from
// the write log: every write states the version it makes. A delete is the
// version after the last one; its record carries the document it removed,
// which the version itself does not hold.
func (q *Queries) deploymentLogRecords(ctx context.Context, deploymentID uint64) ([]*apigen.DeploymentRecord, error) {
	events, err := q.storedEvents(ctx, StreamCore, `m.entity_type = ? AND m.entity_id = ?`, int64(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT), deploymentID)
	if err != nil {
		return nil, err
	}
	var records []*apigen.DeploymentRecord
	var previous *apigen.Deployment
	var created int64
	for _, e := range events {
		for i := range e.mutations {
			m, err := decodeStoredMutation(&e.mutations[i])
			if err != nil {
				return nil, fmt.Errorf("deployment %d in block %d: %w", deploymentID, e.blockSeq, err)
			}
			deleted := m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE
			if deleted && previous == nil {
				continue
			}
			if !deleted {
				entity := m.Entity()
				if entity.Value.Deployment == nil {
					return nil, fmt.Errorf("deployment %d in block %d: payload has no deployment", deploymentID, e.blockSeq)
				}
				if previous == nil {
					created = e.header.Time
				}
				previous = entity.Value.Deployment
			}
			record := &apigen.DeploymentRecord{Deployment: *previous, Metadata: e.metadata(m.Header.Version, created), Deleted: deleted}
			record.Deployment.ID = deploymentID
			records = append(records, record)
		}
	}
	return records, nil
}

// GetLoggedDeploymentVersion is one version of a deployment read from the write
// log, for a version the tables no longer retain.
func (q *Queries) GetLoggedDeploymentVersion(ctx context.Context, deploymentID uint64, version uint32) (*apigen.DeploymentRecord, error) {
	records, err := q.deploymentLogRecords(ctx, deploymentID)
	if err != nil {
		return nil, err
	}
	for _, r := range records {
		if r.Version() == version && !r.Deleted {
			return r, nil
		}
	}
	return nil, sql.ErrNoRows
}

// ListDeploymentHistory is a deployment's history, oldest first.
func (q *Queries) ListDeploymentHistory(ctx context.Context, deploymentID uint64) ([]*apigen.DeploymentRecord, error) {
	return q.deploymentLogRecords(ctx, deploymentID)
}

// GetDeletedDeployment returns the version that deleted a deployment, with
// the document it removed.
func (q *Queries) GetDeletedDeployment(ctx context.Context, deploymentID uint64) (*apigen.DeploymentRecord, error) {
	deleted, err := q.deletedDeployment(ctx, deploymentID)
	if err != nil {
		return nil, err
	}
	if deleted == nil {
		return nil, sql.ErrNoRows
	}
	return deleted.Deleted, nil
}

// DeletedDeployment is a deleted deployment as its log ends: the last
// version with a document, and the version that deleted it.
type DeletedDeployment struct {
	Last    *apigen.DeploymentRecord
	Deleted *apigen.DeploymentRecord
}

func (q *Queries) deletedDeployment(ctx context.Context, deploymentID uint64) (*DeletedDeployment, error) {
	history, err := q.deploymentLogRecords(ctx, deploymentID)
	if err != nil {
		return nil, err
	}
	if n := len(history); n > 1 && history[n-1].Deleted {
		return &DeletedDeployment{Last: history[n-2], Deleted: history[n-1]}, nil
	}
	return nil, nil
}

// ListDeletedDeployments returns every deleted deployment, newest deletion
// first, read from the write log.
func (q *Queries) ListDeletedDeployments(ctx context.Context) ([]DeletedDeployment, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT DISTINCT entity_id FROM core_write_event_mutations WHERE entity_type = ? AND kind = ? ORDER BY entity_id`,
		int64(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT), int64(Delete))
	if err != nil {
		return nil, err
	}
	var ids []uint64
	for rows.Next() {
		var id uint64
		if err := rows.Scan(&id); err != nil {
			rows.Close()
			return nil, err
		}
		ids = append(ids, id)
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		return nil, err
	}
	var records []DeletedDeployment
	for _, id := range ids {
		deleted, err := q.deletedDeployment(ctx, id)
		if err != nil {
			return nil, err
		}
		if deleted != nil {
			records = append(records, *deleted)
		}
	}
	sort.SliceStable(records, func(i, j int) bool {
		a, b := records[i].Deleted, records[j].Deleted
		if a.Metadata.Acceptance.Time != b.Metadata.Acceptance.Time {
			return a.Metadata.Acceptance.Time > b.Metadata.Acceptance.Time
		}
		return a.Deployment.ID > b.Deployment.ID
	})
	return records, nil
}

// DeploymentUpdate is the document of the next version of a live
// deployment, or ErrDeploymentUnchanged when no facet differs from the
// current one. Nothing is written.
func (q *Queries) DeploymentUpdate(ctx context.Context, deploymentID uint64, d *apigen.Deployment) (*apigen.Deployment, error) {
	prev, err := q.GetLatestDeployment(ctx, deploymentID)
	if err != nil {
		return nil, err
	}
	next, changed := BuildDeploymentUpdate(prev, d)
	if !changed {
		return nil, ErrDeploymentUnchanged
	}
	return next, nil
}

// BuildDeploymentUpdate is the document an update writes, and whether any
// facet changed. The volume id is the previous version's whatever updated
// carries.
func BuildDeploymentUpdate(prev *apigen.DeploymentRecord, updated *apigen.Deployment) (*apigen.Deployment, bool) {
	prevDef := &prev.Deployment
	value := *updated
	value.ID = prev.Deployment.ID
	value.VolumeID = prev.Deployment.VolumeID
	changed := !DeploymentSpecsEqual(&updated.Spec, &prevDef.Spec) || !DeploymentSchedulingEqual(&updated.Scheduling, &prevDef.Scheduling) || updated.SpaceID != prevDef.SpaceID || updated.Name != prevDef.Name
	return &value, changed
}

func DeploymentSpecsEqual(a, b *apigen.DeploymentSpec) bool {
	da := erru.Must(apigen.DecodeDeploymentSpec(a.Encode()))
	db := erru.Must(apigen.DecodeDeploymentSpec(b.Encode()))
	return reflect.DeepEqual(da, db)
}

func DeploymentSchedulingEqual(a, b *apigen.Scheduling) bool {
	da := erru.Must(apigen.DecodeScheduling(a.Encode()))
	db := erru.Must(apigen.DecodeScheduling(b.Encode()))
	return reflect.DeepEqual(da, db)
}

// reduceDeployment writes the document as the version the write makes.
func (q *Queries) reduceDeployment(ctx context.Context, md *apigen.WriteMetadata, id uint64, d *apigen.Deployment) error {
	if d == nil {
		return fmt.Errorf("payload has no deployment")
	}
	value := *d
	value.ID = 0
	version := md.Authorship.Version
	if err := q.exec(ctx, `INSERT INTO deployment_versions (deployment_id, version, value, metadata)
VALUES (?, ?, ?, ?) ON CONFLICT (deployment_id, version) DO NOTHING`,
		id, version, value.Encode(), metadataBlob(md)); err != nil {
		return err
	}
	return q.exec(ctx, `INSERT INTO deployments (id, space_id, name, version, metadata)
VALUES (?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET space_id = excluded.space_id, name = excluded.name, version = excluded.version, metadata = excluded.metadata`,
		id, d.SpaceID, d.Name, version, metadataBlob(md))
}

// deleteDeploymentRow removes the row of a deployment and writes the version
// that deletes it: the version the write makes, with no document.
func (q *Queries) deleteDeploymentRow(ctx context.Context, md *apigen.WriteMetadata, id uint64) error {
	res, err := q.db.ExecContext(ctx, `DELETE FROM deployments WHERE id = ?`, id)
	if err != nil {
		return err
	}
	if n, err := res.RowsAffected(); err != nil || n == 0 {
		return err
	}
	return q.exec(ctx, `INSERT INTO deployment_versions (deployment_id, version, value, deleted, metadata)
VALUES (?, ?, x'', 1, ?) ON CONFLICT (deployment_id, version) DO NOTHING`, id, md.Authorship.Version, metadataBlob(md))
}

// retainDeployment applies the retention rules to one deployment after its
// rows changed: finals of an ordinal go when the deployment is deleted, when
// the ordinal has a non-final instance, or when a newer final exists; a
// version stays while it is the current one or a retained instance pins it.
// The version that deletes a deployment stays while another version of it
// does. It returns the instances it pruned.
func (q *Queries) retainDeployment(ctx context.Context, id uint64) ([]uint64, error) {
	var current sql.NullInt64
	if err := q.db.QueryRowContext(ctx, `SELECT version FROM deployments WHERE id = ?`, id).Scan(&current); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return nil, err
	}
	final := int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	rows, err := q.db.QueryContext(ctx, `SELECT s.id FROM scheduled_instances s WHERE s.deployment_id = ? AND s.state = ? AND (? = 0
  OR EXISTS (SELECT 1 FROM scheduled_instances o WHERE o.deployment_id = s.deployment_id AND o.instance_ordinal = s.instance_ordinal AND o.state != ?)
  OR s.id < (SELECT MAX(n.id) FROM scheduled_instances n WHERE n.deployment_id = s.deployment_id AND n.instance_ordinal = s.instance_ordinal AND n.state = ?))`,
		id, final, boolToInt(current.Valid), final, final)
	if err != nil {
		return nil, err
	}
	var pruned []uint64
	for rows.Next() {
		var instance uint64
		if err := rows.Scan(&instance); err != nil {
			rows.Close()
			return nil, err
		}
		pruned = append(pruned, instance)
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		return nil, err
	}
	for _, instance := range pruned {
		if err := q.deleteInstanceRow(ctx, instance); err != nil {
			return nil, err
		}
	}
	if _, err = q.db.ExecContext(ctx, `DELETE FROM deployment_versions WHERE deployment_id = ? AND version != ? AND deleted = 0
  AND version NOT IN (SELECT deployment_version FROM scheduled_instances WHERE deployment_id = ?)`, id, current.Int64, id); err != nil {
		return nil, err
	}
	_, err = q.db.ExecContext(ctx, `DELETE FROM deployment_versions WHERE deployment_id = ? AND deleted = 1
  AND NOT EXISTS (SELECT 1 FROM deployment_versions o WHERE o.deployment_id = ? AND o.deleted = 0)`, id, id)
	return pruned, err
}

func boolToInt(b bool) int64 {
	if b {
		return 1
	}
	return 0
}

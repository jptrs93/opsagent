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

// GetDeploymentVersion returns one version of a deployment. The version that
// deletes a deployment holds no document.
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

// ListAllDeploymentVersions returns every version of every deployment in
// (deployment, version) order. The last row of a deleted deployment is the
// version that deleted it.
func (q *Queries) ListAllDeploymentVersions(ctx context.Context) ([]*apigen.DeploymentRecord, error) {
	return q.queryDeploymentRecords(ctx, `SELECT `+deploymentVersionColumns+` FROM deployment_versions v ORDER BY v.deployment_id, v.version`)
}

// ListViewDeploymentVersions returns the versions of the view state in
// (deployment, version) order.
func (q *Queries) ListViewDeploymentVersions(ctx context.Context) ([]*apigen.DeploymentRecord, error) {
	return q.queryDeploymentRecords(ctx, `SELECT `+deploymentVersionColumns+` FROM deployment_versions v WHERE v.in_view = 1 ORDER BY v.deployment_id, v.version`)
}

// ListViewVersionsOf returns the versions of one deployment that are in the
// view state, in version order.
func (q *Queries) ListViewVersionsOf(ctx context.Context, deploymentID uint64) ([]*apigen.DeploymentRecord, error) {
	return q.queryDeploymentRecords(ctx, `SELECT `+deploymentVersionColumns+` FROM deployment_versions v WHERE v.deployment_id = ? AND v.in_view = 1 ORDER BY v.version`, deploymentID)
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

// ListDeploymentVersions is every version of a deployment, oldest first. The
// version that deletes a deployment is the last one: its record carries the
// document it removed, which the version itself does not hold.
func (q *Queries) ListDeploymentVersions(ctx context.Context, deploymentID uint64) ([]*apigen.DeploymentRecord, error) {
	records, err := q.queryDeploymentRecords(ctx, `SELECT `+deploymentVersionColumns+` FROM deployment_versions v WHERE v.deployment_id = ? ORDER BY v.version`, deploymentID)
	if err != nil {
		return nil, err
	}
	for i, r := range records {
		if r.Deleted && i > 0 {
			r.Deployment = records[i-1].Deployment
		}
	}
	return records, nil
}

// DeletedDeployment is a deleted deployment as its versions end: the last
// version with a document, and the version that deleted it, which carries
// that document.
type DeletedDeployment struct {
	Last    *apigen.DeploymentRecord
	Deleted *apigen.DeploymentRecord
}

const deletedDeploymentVersionsFrom = `FROM deployment_versions x JOIN deployment_versions v ON v.deployment_id = x.deployment_id AND v.version = x.version - 1 WHERE x.deleted = 1`

func (q *Queries) queryDeletedDeployments(ctx context.Context, where string, args ...any) ([]DeletedDeployment, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+deploymentVersionColumns+`, x.metadata `+deletedDeploymentVersionsFrom+where+` ORDER BY x.deployment_id`, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []DeletedDeployment
	for rows.Next() {
		var last deploymentVersionScan
		deleted := &apigen.DeploymentRecord{Deleted: true}
		if err := rows.Scan(append(last.fields(), metadataInto(&deleted.Metadata))...); err != nil {
			return nil, err
		}
		record, err := last.record()
		if err != nil {
			return nil, err
		}
		deleted.Deployment = record.Deployment
		out = append(out, DeletedDeployment{Last: record, Deleted: deleted})
	}
	return out, rows.Err()
}

// GetDeletedDeployment returns the version that deleted a deployment, with
// the document it removed, or sql.ErrNoRows for a deployment that is not
// deleted.
func (q *Queries) GetDeletedDeployment(ctx context.Context, deploymentID uint64) (*apigen.DeploymentRecord, error) {
	deleted, err := q.queryDeletedDeployments(ctx, ` AND x.deployment_id = ?`, deploymentID)
	if err != nil {
		return nil, err
	}
	if len(deleted) == 0 {
		return nil, sql.ErrNoRows
	}
	return deleted[0].Deleted, nil
}

// ListDeletedDeployments returns every deleted deployment, newest deletion
// first.
func (q *Queries) ListDeletedDeployments(ctx context.Context) ([]DeletedDeployment, error) {
	records, err := q.queryDeletedDeployments(ctx, ``)
	if err != nil {
		return nil, err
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

// markDeploymentView sets the marks of the view state on one deployment
// after its rows changed. A final instance leaves the view state when the
// deployment is deleted, when its ordinal has a non-final instance, or when
// the ordinal has a newer final one in the view state. A version leaves it
// when it is not the current one and no instance of the view state pins it,
// and the version that deletes a deployment leaves it with the last other
// version. Nothing returns to the view state, and no row is removed.
func (q *Queries) markDeploymentView(ctx context.Context, id uint64) error {
	var current sql.NullInt64
	if err := q.db.QueryRowContext(ctx, `SELECT version FROM deployments WHERE id = ?`, id).Scan(&current); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	final := int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	if err := q.exec(ctx, `UPDATE scheduled_instances SET in_view = 0 WHERE deployment_id = ? AND in_view = 1 AND state = ? AND (? = 0
  OR EXISTS (SELECT 1 FROM scheduled_instances o WHERE o.deployment_id = scheduled_instances.deployment_id AND o.instance_ordinal = scheduled_instances.instance_ordinal AND o.state != ?)
  OR id < (SELECT MAX(n.id) FROM scheduled_instances n WHERE n.deployment_id = scheduled_instances.deployment_id AND n.instance_ordinal = scheduled_instances.instance_ordinal AND n.state = ? AND n.in_view = 1))`,
		id, final, boolToInt(current.Valid), final, final); err != nil {
		return err
	}
	if err := q.exec(ctx, `UPDATE deployment_versions SET in_view = 0 WHERE deployment_id = ? AND in_view = 1 AND version != ? AND deleted = 0
  AND version NOT IN (SELECT deployment_version FROM scheduled_instances WHERE deployment_id = ? AND in_view = 1)`, id, current.Int64, id); err != nil {
		return err
	}
	return q.exec(ctx, `UPDATE deployment_versions SET in_view = 0 WHERE deployment_id = ? AND in_view = 1 AND deleted = 1
  AND NOT EXISTS (SELECT 1 FROM deployment_versions o WHERE o.deployment_id = ? AND o.deleted = 0 AND o.in_view = 1)`, id, id)
}

func boolToInt(b bool) int64 {
	if b {
		return 1
	}
	return 0
}

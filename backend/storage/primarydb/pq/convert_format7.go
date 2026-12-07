package pq

import (
	"bytes"
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/binary"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"slices"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// The conversion from storage format 6, which v0.0.641 to v0.0.643 write, to
// format 7. Format 7 holds no system deployment: the agent and the proxy of
// a node are the software the node states, and no deployment is in space 0.
// The conversion rewrites the log so that the system deployments never
// existed. It removes every write of them, of their instances, of the
// statuses and the chunk records of those instances, of the built-in node
// access policy of the system space and of a network policy that names a
// system deployment, and the system deployments from every grant. It states
// the software of every member node with the last versions of its system
// deployments and no hash, and drops the bytes of the fields that only
// releases up to v0.0.643 wrote from every node, node status and setting.
// Every block and every event keeps its number: an event that lost every
// mutation stays with none. In format 7 a block states the time of its
// writes and the header of an event states none, so the conversion moves the
// time of the events of each block to the block. It seals every block again,
// builds every entity table from the log, and compares each table with the
// table it replaced.

const preFormat7Suffix = ".pre-format-7"

const format6Prefix = "format6_"

// format6Names is the name a table had in format 6, for the tables whose
// name is another one now.
var format6Names = map[string]string{
	"node_observed_status":         "node_status",
	"node_observed_status_history": "node_status_history",
}

const (
	format6SelfName       = "opendeploy"
	format6NetproxyName   = "opendeploy-net"
	format6SystemPolicy   = 1
	format6ExpiredRequest = 3
)

type format7Result struct {
	blocks, mutations                                                             int64
	deployments, instances, chunks, policies, networkPolicies                     int
	nodePayloads, nodeObservedStatusPayloads, grantPayloads, systemConfigPayloads int
}

type systemDeployment struct {
	node    uint64
	netName bool
	version string
}

type payloadRewrite struct {
	stream   Stream
	writeSeq uint64
	idx      int64
	payload  []byte
}

// format7Plan is what the conversion removes and rewrites: the entities
// whose every write it removes, by type, and the payloads it rewrites.
type format7Plan struct {
	system   map[uint64]*systemDeployment
	removed  map[apigen.CoreEntityType]map[uint64]bool
	rewrites []payloadRewrite
	result   format7Result
}

func (p *format7Plan) remove(t apigen.CoreEntityType, id uint64) {
	if p.removed[t] == nil {
		p.removed[t] = map[uint64]bool{}
	}
	p.removed[t][id] = true
}

type storedRow struct {
	writeSeq uint64
	idx      int64
	id       uint64
	kind     apigen.MutationKind
	payload  []byte
}

// eachPayload visits every mutation of one entity type in the order of the
// log, with its payload decoded; a delete has none.
func eachPayload(ctx context.Context, q *Queries, t apigen.CoreEntityType, visit func(r *storedRow, e *apigen.CoreEntity) error) error {
	rows, err := q.db.QueryContext(ctx, `SELECT write_seq, idx, entity_id, kind, payload FROM `+mutationsOf(t)+` WHERE entity_type = ? ORDER BY write_seq, idx`, int64(t))
	if err != nil {
		return err
	}
	var all []storedRow
	for rows.Next() {
		var r storedRow
		var kind int64
		if err := rows.Scan(&r.writeSeq, &r.idx, &r.id, &kind, &r.payload); err != nil {
			rows.Close()
			return err
		}
		r.kind = apigen.MutationKind(kind)
		all = append(all, r)
	}
	if err := errors.Join(rows.Err(), rows.Close()); err != nil {
		return err
	}
	for i := range all {
		r := &all[i]
		var e *apigen.CoreEntity
		if r.kind != apigen.MutationKind_MUTATION_KIND_DELETE {
			if e, err = apigen.DecodeCoreEntity(r.payload); err != nil {
				return fmt.Errorf("%v %d at event %d: %w", t, r.id, r.writeSeq, err)
			}
		}
		if err := visit(r, e); err != nil {
			return err
		}
	}
	return nil
}

// rewrite states the payload of a write again when the conversion changed
// its entity. It does not validate the entity: the log holds bodies that a
// release before this one wrote and its validation refuses, such as settings
// from before a setting existed.
func (p *format7Plan) rewrite(t apigen.CoreEntityType, r *storedRow, e *apigen.CoreEntity) {
	payload := e.EncodeUnchecked()
	if bytes.Equal(payload, r.payload) {
		return
	}
	p.rewrites = append(p.rewrites, payloadRewrite{StreamOf(t), r.writeSeq, r.idx, payload})
}

// planFormat7 reads the log and finds what the conversion removes and
// rewrites. It refuses a log it cannot convert.
func planFormat7(ctx context.Context, q *Queries) (*format7Plan, error) {
	system := map[uint64]*systemDeployment{}
	p := &format7Plan{system: system, removed: map[apigen.CoreEntityType]map[uint64]bool{}}
	referrers := map[uint64][]uint64{}
	err := eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, func(r *storedRow, e *apigen.CoreEntity) error {
		if e == nil {
			return nil
		}
		d := e.Value.Deployment
		if d.SpaceID != 0 {
			for _, ref := range e.References() {
				if ref.Type == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT && !slices.Contains(referrers[ref.ID], r.id) {
					referrers[ref.ID] = append(referrers[ref.ID], r.id)
				}
			}
			return nil
		}
		if d.Name != format6SelfName && d.Name != format6NetproxyName {
			return fmt.Errorf("deployment %d %q is in space 0 and is no system deployment", r.id, d.Name)
		}
		system[r.id] = &systemDeployment{node: d.PlacementNodeID(), netName: d.Name == format6NetproxyName, version: d.Spec.WorkloadVersion()}
		return nil
	})
	if err != nil {
		return nil, err
	}
	if system[1] == nil {
		return nil, fmt.Errorf("deployment 1 is no system deployment, and this release holds the proxy of every node as deployment 1")
	}
	for id := range system {
		if users := referrers[id]; len(users) > 0 {
			return nil, fmt.Errorf("the deployments %v reference the system deployment %d: start the previous release, remove the reference, and upgrade again", users, id)
		}
		p.remove(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, id)
	}
	p.result.deployments = len(system)

	err = eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_INSTANCE, func(r *storedRow, e *apigen.CoreEntity) error {
		if e != nil && system[e.Value.Instance.Deployment.DeploymentID] != nil {
			p.remove(apigen.CoreEntityType_CORE_ENTITY_INSTANCE, r.id)
			p.remove(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, r.id)
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	instances := p.removed[apigen.CoreEntityType_CORE_ENTITY_INSTANCE]
	if !instances[1] {
		return nil, fmt.Errorf("instance 1 is no instance of a system deployment, and this release holds the proxy of every node as instance 1")
	}
	p.result.instances = len(instances)

	for _, t := range []apigen.CoreEntityType{apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK} {
		err := eachPayload(ctx, q, t, func(r *storedRow, e *apigen.CoreEntity) error {
			if e == nil {
				return nil
			}
			if c, ok := chunkRowOfEntity(&e.Value); ok && system[c.DeploymentID] != nil && !p.removed[t][r.id] {
				p.remove(t, r.id)
				p.result.chunks++
			}
			return nil
		})
		if err != nil {
			return nil, err
		}
	}

	err = eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, func(r *storedRow, e *apigen.CoreEntity) error {
		if e != nil && e.Value.NodeAccessPolicy.Builtin == format6SystemPolicy {
			p.remove(apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, r.id)
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	p.result.policies = len(p.removed[apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY])

	err = eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, func(r *storedRow, e *apigen.CoreEntity) error {
		if e == nil {
			return nil
		}
		for _, ref := range e.References() {
			if ref.Type == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT && system[ref.ID] != nil {
				p.remove(apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, r.id)
			}
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	p.result.networkPolicies = len(p.removed[apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY])

	if err := p.planGrants(ctx, q, system); err != nil {
		return nil, err
	}
	if err := p.planNodes(ctx, q, system); err != nil {
		return nil, err
	}
	err = eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, func(r *storedRow, e *apigen.CoreEntity) error {
		if e == nil {
			return nil
		}
		e.Value.NodeObservedStatus.DropRemovedFields()
		before := len(p.rewrites)
		p.rewrite(apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, r, e)
		p.result.nodeObservedStatusPayloads += len(p.rewrites) - before
		return nil
	})
	if err != nil {
		return nil, err
	}
	err = eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, func(r *storedRow, e *apigen.CoreEntity) error {
		if e == nil {
			return nil
		}
		e.Value.SystemConfig.DropRemovedFields()
		before := len(p.rewrites)
		p.rewrite(apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, r, e)
		p.result.systemConfigPayloads += len(p.rewrites) - before
		return nil
	})
	return p, err
}

// scrubRefs removes the refs of the system deployments from refs, and
// reports whether it removed one.
func scrubRefs(refs []apigen.AuthzEntityRef, system map[uint64]*systemDeployment) ([]apigen.AuthzEntityRef, bool) {
	kept := slices.DeleteFunc(slices.Clone(refs), func(r apigen.AuthzEntityRef) bool {
		d := r.Target.Value.Value.Deployment
		return d != nil && system[*d] != nil
	})
	return kept, len(kept) != len(refs)
}

// scrubGrant removes the system deployments from the refs a grant names. It
// reports whether it changed the grant, and whether a list of refs that must
// name one is left empty.
func scrubGrant(g *apigen.AuthzGrant, system map[uint64]*systemDeployment) (changed, empty bool) {
	switch source := g.Grant.Value; {
	case source.Rule != nil:
		sel := &source.Rule.Selector.EntityRefs
		if sel.ExactEntityRefs.Present {
			var removed bool
			sel.ExactEntityRefs.Value.Values, removed = scrubRefs(sel.ExactEntityRefs.Value.Values, system)
			changed = changed || removed
			empty = removed && len(sel.ExactEntityRefs.Value.Values) == 0
		}
		if sel.AllEntityRefsExcluding.Present {
			var removed bool
			sel.AllEntityRefsExcluding.Value.Values, removed = scrubRefs(sel.AllEntityRefsExcluding.Value.Values, system)
			changed = changed || removed
		}
	case source.Template != nil:
		for i := range source.Template.Args {
			values := source.Template.Args[i].Values.Value.EntityRefs
			if values == nil {
				continue
			}
			var removed bool
			values.Values, removed = scrubRefs(values.Values, system)
			changed = changed || removed
			empty = empty || removed && len(values.Values) == 0
		}
	}
	return changed, empty
}

func (p *format7Plan) planGrants(ctx context.Context, q *Queries, system map[uint64]*systemDeployment) error {
	emptied := map[uint64]bool{}
	err := eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, func(r *storedRow, e *apigen.CoreEntity) error {
		if e == nil {
			delete(emptied, r.id)
			return nil
		}
		changed, empty := scrubGrant(e.Value.AuthzGrant, system)
		emptied[r.id] = empty
		if !changed {
			return nil
		}
		p.result.grantPayloads++
		p.rewrite(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, r, e)
		return nil
	})
	if err != nil {
		return err
	}
	var named []uint64
	for id, empty := range emptied {
		if empty {
			named = append(named, id)
		}
	}
	if len(named) > 0 {
		slices.Sort(named)
		return fmt.Errorf("the grants %v name system deployments alone, and this release has none: start the previous release, delete each grant or name a deployment of a user in it, and upgrade again", named)
	}
	return nil
}

// memberStatus is a status of a node that has been accepted.
func memberStatus(s apigen.NodeLifecycleStatus) bool {
	switch s {
	case apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_UNHEALTHY,
		apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_MISSING,
		apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED:
		return true
	}
	return false
}

// planNodes rewrites every payload of a node: the bytes of the removed
// fields dropped, an expired request cancelled, and a member stating the
// software of the last versions of its system deployments, with no hash. A
// node that had one system deployment alone runs the release of it for
// both, as the two are one binary.
func (p *format7Plan) planNodes(ctx context.Context, q *Queries, system map[uint64]*systemDeployment) error {
	type versions struct{ agent, net string }
	held := map[uint64]*versions{}
	for _, d := range system {
		v := held[d.node]
		if v == nil {
			v = &versions{}
			held[d.node] = v
		}
		if d.netName {
			v.net = d.version
		} else {
			v.agent = d.version
		}
	}
	return eachPayload(ctx, q, apigen.CoreEntityType_CORE_ENTITY_NODE, func(r *storedRow, e *apigen.CoreEntity) error {
		if e == nil {
			return nil
		}
		n := e.Value.Node
		n.DropRemovedFields()
		if n.Status == format6ExpiredRequest {
			n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
		}
		if v := held[r.id]; v != nil && memberStatus(n.Status) {
			agent, net := cmpOr(v.agent, v.net), cmpOr(v.net, v.agent)
			if agent != "" {
				n.Software = apigen.Some(apigen.NodeSoftware{Agent: apigen.SoftwareRelease{Version: agent}, Net: apigen.SoftwareRelease{Version: net}})
			}
		}
		before := len(p.rewrites)
		p.rewrite(apigen.CoreEntityType_CORE_ENTITY_NODE, r, e)
		p.result.nodePayloads += len(p.rewrites) - before
		return nil
	})
}

func cmpOr(a, b string) string {
	if a != "" {
		return a
	}
	return b
}

// format7RemovedRows names, for each entity table that holds rows of a
// removed entity, the column that holds its id and the type of the entity.
var format7RemovedRows = []struct {
	table, column string
	t             apigen.CoreEntityType
}{
	{"deployments", "id", apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT},
	{"deployment_versions", "deployment_id", apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT},
	{"scheduled_instances", "id", apigen.CoreEntityType_CORE_ENTITY_INSTANCE},
	{"scheduled_instance_status", "scheduled_instance_id", apigen.CoreEntityType_CORE_ENTITY_INSTANCE},
	{"scheduled_instance_status_history", "scheduled_instance_id", apigen.CoreEntityType_CORE_ENTITY_INSTANCE},
	{"log_chunks", "id", apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK},
	{"deployment_metrics_chunks", "id", apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK},
	{"node_access_policies", "id", apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY},
	{"network_policies", "id", apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY},
}

// removeFormat6Writes deletes every mutation of a removed entity from both
// streams, and rewrites the payloads of the plan in place.
func removeFormat6Writes(ctx context.Context, tx *sql.Tx, p *format7Plan) error {
	if _, err := tx.ExecContext(ctx, `CREATE TEMP TABLE format7_removed (entity_type INTEGER NOT NULL, entity_id INTEGER NOT NULL, PRIMARY KEY (entity_type, entity_id))`); err != nil {
		return err
	}
	for t, ids := range p.removed {
		for id := range ids {
			if _, err := tx.ExecContext(ctx, `INSERT INTO format7_removed (entity_type, entity_id) VALUES (?, ?)`, int64(t), id); err != nil {
				return err
			}
		}
	}
	for _, s := range Streams {
		res, err := tx.ExecContext(ctx, `DELETE FROM `+s.mutations()+` WHERE EXISTS (SELECT 1 FROM format7_removed r WHERE r.entity_type = `+s.mutations()+`.entity_type AND r.entity_id = `+s.mutations()+`.entity_id)`)
		if err != nil {
			return err
		}
		n, err := res.RowsAffected()
		if err != nil {
			return err
		}
		p.result.mutations += n
	}
	for _, w := range p.rewrites {
		if _, err := tx.ExecContext(ctx, `UPDATE `+w.stream.mutations()+` SET payload = ? WHERE write_seq = ? AND idx = ?`, w.payload, w.writeSeq, w.idx); err != nil {
			return err
		}
	}
	return nil
}

// moveFormat6TimesToBlocks gives the tables of the log the form of this
// format: a block holds the time its events held, and an event holds none.
// It refuses a block whose events are of different times. v0.0.641 to
// v0.0.643 cut a block after one operation, which read the clock once, and
// the conversions before them made each block of events of one time.
func moveFormat6TimesToBlocks(ctx context.Context, tx *sql.Tx) error {
	var differing sql.NullInt64
	if err := tx.QueryRowContext(ctx, `SELECT MIN(block_seq) FROM (
SELECT block_seq FROM (SELECT block_seq, time FROM core_write_events UNION ALL SELECT block_seq, time FROM reported_write_events)
GROUP BY block_seq HAVING MIN(time) <> MAX(time))`).Scan(&differing); err != nil {
		return err
	}
	if differing.Valid {
		return fmt.Errorf("block %d holds events of different times", differing.Int64)
	}
	if _, err := tx.ExecContext(ctx, `ALTER TABLE blocks RENAME TO `+format6Prefix+`blocks`); err != nil {
		return err
	}
	sqlitedb.ApplySchema(tx, schemaFiles, "sql/schema_write_events.sql")
	for _, stmt := range []string{
		`INSERT INTO blocks (` + blockColumns + `)
SELECT b.block_seq, b.epoch, MAX(
  COALESCE((SELECT MAX(time) FROM core_write_events WHERE block_seq = b.block_seq), 0),
  COALESCE((SELECT MAX(time) FROM reported_write_events WHERE block_seq = b.block_seq), 0)),
  b.core_write_seq, b.core_hash, b.reported_write_seq, b.reported_hash
FROM ` + format6Prefix + `blocks b`,
		`DROP TABLE ` + format6Prefix + `blocks`,
		`ALTER TABLE core_write_events DROP COLUMN time`,
		`ALTER TABLE reported_write_events DROP COLUMN time`,
	} {
		if _, err := tx.ExecContext(ctx, stmt); err != nil {
			return err
		}
	}
	return nil
}

// format6StreamHash is the hash of a stream as format 6 gave it: the header
// of an event stated the time of the block as its field 1, and the time was
// no input of its own.
func format6StreamHash(before []byte, s Stream, b *storedBlock) []byte {
	h := sha256.New()
	h.Write(before)
	h.Write([]byte{byte(s)})
	h.Write(binary.BigEndian.AppendUint64(nil, uint64(b.seq)))
	for _, e := range b.events[s] {
		var header []byte
		if b.time != 0 {
			header = appendVarintField(nil, 1, uint64(b.time))
		}
		hash := hashEvent(append(header, e.header.Encode()...), e)
		h.Write(hash[:])
	}
	return h.Sum(nil)
}

// resealLog writes the seal of every block again from the log as it now
// stands. The numbers of the events are the ones the log had, so only the
// hashes change.
func resealLog(ctx context.Context, q *Queries) error {
	return q.walkLog(ctx, streamHash, func(b *storedBlock, s Stream, head *apigen.StreamHead) error {
		if bytes.Equal(headOf(&b.seal, s).Hash, head.Hash) {
			return nil
		}
		_, err := q.db.ExecContext(ctx, `UPDATE blocks SET `+s.String()+`_hash = ? WHERE block_seq = ?`, head.Hash, b.seq)
		return err
	})
}

// moveFormat6TablesAside renames the entity tables a database of format 6
// holds with a prefix, and creates the tables of this format in their place.
// An index keeps its name when its table is renamed, so the indexes go
// first: the schema creates them again on the new tables.
func moveFormat6TablesAside(ctx context.Context, tx *sql.Tx) ([]string, error) {
	var moved []string
	for _, table := range materialisedTables {
		was := table
		if name, renamed := format6Names[table]; renamed {
			was = name
		}
		var present int64
		if err := tx.QueryRowContext(ctx, `SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?`, was).Scan(&present); err != nil {
			return nil, err
		}
		if present == 0 {
			continue
		}
		rows, err := tx.QueryContext(ctx, `SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = ? AND sql IS NOT NULL`, was)
		if err != nil {
			return nil, err
		}
		var indexes []string
		for rows.Next() {
			var name string
			if err := rows.Scan(&name); err != nil {
				rows.Close()
				return nil, err
			}
			indexes = append(indexes, name)
		}
		if err := errors.Join(rows.Err(), rows.Close()); err != nil {
			return nil, err
		}
		for _, name := range indexes {
			if _, err := tx.ExecContext(ctx, `DROP INDEX "`+name+`"`); err != nil {
				return nil, err
			}
		}
		if _, err := tx.ExecContext(ctx, `ALTER TABLE `+was+` RENAME TO `+format6Prefix+table); err != nil {
			return nil, err
		}
		moved = append(moved, table)
	}
	if _, err := tx.ExecContext(ctx, `CREATE TABLE `+format6Prefix+`entity_ids AS SELECT entity_type, next FROM entity_ids`); err != nil {
		return nil, err
	}
	sqlitedb.ApplySchema(tx, schemaFiles, "sql/schema*.sql")
	return moved, nil
}

// restateFormat6Table gives a table of format 6 the form the conversion gives
// the log: the rows of the removed entities left out, an expired request
// cancelled, and each payload a column holds rewritten as the log's.
func restateFormat6Table(ctx context.Context, tx *sql.Tx, table string, system map[uint64]*systemDeployment) error {
	aside := format6Prefix + table
	for _, r := range format7RemovedRows {
		if r.table != table {
			continue
		}
		if _, err := tx.ExecContext(ctx, `DELETE FROM `+aside+` WHERE `+r.column+` IN (SELECT entity_id FROM format7_removed WHERE entity_type = ?)`, int64(r.t)); err != nil {
			return err
		}
	}
	switch table {
	case "nodes":
		_, err := tx.ExecContext(ctx, `UPDATE `+aside+` SET status = ? WHERE status = ?`, int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED), format6ExpiredRequest)
		return err
	case "authz_grants":
		return restateBlobs(ctx, tx, aside, "data_blob", func(b []byte) ([]byte, error) {
			g, err := apigen.DecodeAuthzGrant(b)
			if err != nil {
				return nil, err
			}
			scrubGrant(g, system)
			return g.EncodeChecked()
		})
	case "system_config":
		return restateBlobs(ctx, tx, aside, "config_blob", func(b []byte) ([]byte, error) {
			c, err := apigen.DecodeSystemConfig(b)
			if err != nil {
				return nil, err
			}
			c.DropRemovedFields()
			return c.EncodeUnchecked(), nil
		})
	}
	return nil
}

func restateBlobs(ctx context.Context, tx *sql.Tx, table, column string, restate func([]byte) ([]byte, error)) error {
	rows, err := tx.QueryContext(ctx, `SELECT rowid, `+column+` FROM `+table)
	if err != nil {
		return err
	}
	type again struct {
		rowid int64
		value []byte
	}
	var changed []again
	for rows.Next() {
		var r again
		if err := rows.Scan(&r.rowid, &r.value); err != nil {
			rows.Close()
			return err
		}
		value, err := restate(r.value)
		if err != nil {
			rows.Close()
			return fmt.Errorf("table %s row %d: %w", table, r.rowid, err)
		}
		if !bytes.Equal(value, r.value) {
			changed = append(changed, again{r.rowid, value})
		}
	}
	if err := errors.Join(rows.Err(), rows.Close()); err != nil {
		return err
	}
	for _, r := range changed {
		if _, err := tx.ExecContext(ctx, `UPDATE `+table+` SET `+column+` = ? WHERE rowid = ?`, r.value, r.rowid); err != nil {
			return err
		}
	}
	return nil
}

func columnNames(ctx context.Context, tx *sql.Tx, table string) ([]string, error) {
	rows, err := tx.QueryContext(ctx, `SELECT name FROM pragma_table_info(?) ORDER BY cid`, table)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []string
	for rows.Next() {
		var name string
		if err := rows.Scan(&name); err != nil {
			return nil, err
		}
		out = append(out, name)
	}
	return out, rows.Err()
}

// checkFormat7Tables compares each table built from the log with the table
// of format 6 it replaced, on every column both hold, once the old table is
// given the form of the log. The id counter of a type the conversion removed
// entities of may fall back, and the others are equal. Every member that is
// not evicted states its software.
func checkFormat7Tables(ctx context.Context, tx *sql.Tx, moved []string, system map[uint64]*systemDeployment) error {
	for _, table := range moved {
		if err := restateFormat6Table(ctx, tx, table, system); err != nil {
			return err
		}
		was, err := columnNames(ctx, tx, format6Prefix+table)
		if err != nil {
			return err
		}
		now, err := columnNames(ctx, tx, table)
		if err != nil {
			return err
		}
		common := slices.DeleteFunc(was, func(c string) bool { return !slices.Contains(now, c) })
		cols := strings.Join(common, ", ")
		kept := `SELECT ` + cols + ` FROM ` + format6Prefix + table
		rebuilt := `SELECT ` + cols + ` FROM ` + table
		var differing int64
		if err := tx.QueryRowContext(ctx, `SELECT (SELECT COUNT(*) FROM (`+kept+` EXCEPT `+rebuilt+`)) + (SELECT COUNT(*) FROM (`+rebuilt+` EXCEPT `+kept+`))`).Scan(&differing); err != nil {
			return fmt.Errorf("table %s: %w", table, err)
		}
		if differing != 0 {
			return fmt.Errorf("table %s: %d rows differ between the table and the table built from the log", table, differing)
		}
	}
	rows, err := tx.QueryContext(ctx, `SELECT o.entity_type, o.next, COALESCE(n.next, 0) FROM `+format6Prefix+`entity_ids o LEFT JOIN entity_ids n ON n.entity_type = o.entity_type
UNION ALL SELECT n.entity_type, 0, n.next FROM entity_ids n WHERE n.entity_type NOT IN (SELECT entity_type FROM `+format6Prefix+`entity_ids)`)
	if err != nil {
		return err
	}
	type counter struct {
		t        apigen.CoreEntityType
		was, now int64
	}
	var counters []counter
	for rows.Next() {
		var c counter
		var t int64
		if err := rows.Scan(&t, &c.was, &c.now); err != nil {
			rows.Close()
			return err
		}
		c.t = apigen.CoreEntityType(t)
		counters = append(counters, c)
	}
	if err := errors.Join(rows.Err(), rows.Close()); err != nil {
		return err
	}
	for _, c := range counters {
		switch c.t {
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS:
			continue
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, apigen.CoreEntityType_CORE_ENTITY_INSTANCE, apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK,
			apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
			if c.now <= c.was {
				continue
			}
		default:
			if c.now == c.was {
				continue
			}
		}
		return fmt.Errorf("the id counter of %v is %d, and %d in the table built from the log", c.t, c.was, c.now)
	}
	var bare []uint64
	missing, err := tx.QueryContext(ctx, `SELECT id FROM nodes WHERE software IS NULL AND status IN (?, ?, ?, ?) ORDER BY id`,
		int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL), int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_UNHEALTHY),
		int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING), int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_MISSING))
	if err != nil {
		return err
	}
	for missing.Next() {
		var id uint64
		if err := missing.Scan(&id); err != nil {
			missing.Close()
			return err
		}
		bare = append(bare, id)
	}
	if err := errors.Join(missing.Err(), missing.Close()); err != nil {
		return err
	}
	if len(bare) > 0 {
		return fmt.Errorf("the member nodes %v hold no system deployment to take their software from", bare)
	}
	return nil
}

func convertFormat6(ctx context.Context, tx *sql.Tx) (format7Result, error) {
	q := &Queries{db: &conn{raw: tx, inTx: true}}
	if err := moveFormat6TimesToBlocks(ctx, tx); err != nil {
		return format7Result{}, err
	}
	if err := q.verifyLog(ctx, format6StreamHash); err != nil {
		return format7Result{}, fmt.Errorf("the log before the conversion: %w", err)
	}
	p, err := planFormat7(ctx, q)
	if err != nil {
		return format7Result{}, err
	}
	moved, err := moveFormat6TablesAside(ctx, tx)
	if err != nil {
		return p.result, err
	}
	if err := removeFormat6Writes(ctx, tx, p); err != nil {
		return p.result, err
	}
	if err := resealLog(ctx, q); err != nil {
		return p.result, err
	}
	if err := q.VerifyLog(ctx); err != nil {
		return p.result, fmt.Errorf("the log after the conversion: %w", err)
	}
	if err := q.RebuildFromLog(ctx); err != nil {
		return p.result, err
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM log_size`); err != nil {
		return p.result, err
	}
	if err := checkFormat7Tables(ctx, tx, moved, p.system); err != nil {
		return p.result, err
	}
	for _, table := range append(moved, "entity_ids") {
		if _, err := tx.ExecContext(ctx, `DROP TABLE `+format6Prefix+table); err != nil {
			return p.result, err
		}
	}
	if _, err := tx.ExecContext(ctx, `DROP TABLE format7_removed`); err != nil {
		return p.result, err
	}
	err = tx.QueryRowContext(ctx, `SELECT COUNT(*) FROM blocks`).Scan(&p.result.blocks)
	return p.result, err
}

func runFormat7Conversion(ctx context.Context, db *sql.DB) (out format7Result, err error) {
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		return out, err
	}
	defer tx.Rollback()
	if out, err = convertFormat6(ctx, tx); err != nil {
		return out, err
	}
	if _, err := tx.ExecContext(ctx, `UPDATE format_version SET version = ? WHERE id = 1`, DataModelFormatVersion); err != nil {
		return out, err
	}
	return out, tx.Commit()
}

func backupBeforeConversion(db *sql.DB, target string) error {
	partial := target + ".partial"
	if err := os.Remove(partial); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	if _, err := db.Exec(`VACUUM INTO ?`, partial); err != nil {
		return err
	}
	return os.Rename(partial, target)
}

// convertFromFormat6 converts a database of format 6 in one transaction,
// after a copy of it at <db>.pre-format-7. A conversion that fails leaves
// the database at format 6 and stops the process.
func convertFromFormat6(ctx context.Context, db *sql.DB, dbPath string) {
	start := time.Now()
	left := "conversion from format 6: the database is left at format 6"
	err := backupBeforeConversion(db, dbPath+preFormat7Suffix)
	if err != nil {
		err = fmt.Errorf("backup to %s: %w", dbPath+preFormat7Suffix, err)
	}
	var r format7Result
	if err == nil {
		left += ", with a copy at " + dbPath + preFormat7Suffix
		r, err = runFormat7Conversion(ctx, db)
	}
	if err != nil {
		db.Close()
		panic(fmt.Errorf("%s: %w", left, err))
	}
	slog.InfoContext(ctx, fmt.Sprintf("database converted from format 6 to format %d in %s: blocks=%d, mutations removed=%d, system deployments=%d, their instances=%d, their chunk records=%d, node access policies=%d, network policies=%d, node payloads rewritten=%d, node status payloads rewritten=%d, grant payloads rewritten=%d, settings payloads rewritten=%d",
		DataModelFormatVersion, time.Since(start).Round(time.Millisecond), r.blocks, r.mutations, r.deployments, r.instances, r.chunks, r.policies, r.networkPolicies,
		r.nodePayloads, r.nodeObservedStatusPayloads, r.grantPayloads, r.systemConfigPayloads))
}

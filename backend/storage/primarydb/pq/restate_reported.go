package pq

import (
	"context"
	"database/sql"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// A log of format 5 or earlier holds reports of a status that gave the
// instance or the node no status: a report on an instance or a node that was
// not in the tables, and a report with an older clock than the latest
// status. The fold of those formats gave neither a row, and it counted no
// version for a write to the reported stream. In this format a status is a
// version its write states. A conversion removes those reports from the
// log, states the first status of an instance or a node as a create, has the
// reducer count the version of every write to the reported stream into its
// header, and seals every block again. An event keeps its number, and may be
// left with no mutation.

type entityRef struct {
	t  apigen.CoreEntityType
	id uint64
}

var statusParents = map[apigen.CoreEntityType]apigen.CoreEntityType{
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS: apigen.CoreEntityType_CORE_ENTITY_INSTANCE,
	apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS:     apigen.CoreEntityType_CORE_ENTITY_NODE,
}

var statusOfParent = map[apigen.CoreEntityType]apigen.CoreEntityType{
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE: apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_NODE:     apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS,
}

var reportedTypes = []apigen.CoreEntityType{
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK,
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK,
	apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK,
}

// unheldStatuses follows the log in order and decides, as the fold of an
// earlier format did, whether a report of a status gave its parent a
// status.
type unheldStatuses struct {
	parents map[entityRef]struct{}
	clocks  map[entityRef]int64
}

func (u *unheldStatuses) core(m *storedMutation) {
	status, ok := statusOfParent[m.header.EntityType]
	if !ok {
		return
	}
	parent := entityRef{m.header.EntityType, m.header.EntityID}
	if m.header.Kind == Delete {
		delete(u.parents, parent)
		delete(u.clocks, entityRef{status, m.header.EntityID})
		return
	}
	u.parents[parent] = struct{}{}
}

// reported is whether a mutation of the reported stream is kept, and whether
// it is the first status of its parent.
func (u *unheldStatuses) reported(m *storedMutation) (keep, first bool, err error) {
	parent, ok := statusParents[m.header.EntityType]
	if !ok {
		return true, false, nil
	}
	key := entityRef{m.header.EntityType, m.header.EntityID}
	if m.header.Kind == Delete {
		delete(u.clocks, key)
		return true, false, nil
	}
	if _, ok := u.parents[entityRef{parent, m.header.EntityID}]; !ok {
		return false, false, nil
	}
	entity, err := apigen.DecodeCoreEntity(m.payload)
	if err != nil {
		return false, false, err
	}
	var clock int64
	switch {
	case entity.Value.InstanceStatus != nil:
		clock = clockToNanos(entity.Value.InstanceStatus.UpdatedAt)
	case entity.Value.NodeStatus != nil:
		clock = clockToNanos(entity.Value.NodeStatus.UpdatedAt)
	default:
		return false, false, fmt.Errorf("%v %d: the payload holds no status", key.t, key.id)
	}
	latest, held := u.clocks[key]
	if held && clock < latest {
		return false, false, nil
	}
	u.clocks[key] = clock
	return true, !held, nil
}

// dropUnheldStatuses removes from the log each report of a status that gave
// its parent no status, and states the first status of each parent as a
// create. It returns the number of reports it removed.
func dropUnheldStatuses(ctx context.Context, q *Queries) (int64, error) {
	last, err := q.LastBlockSeq(ctx)
	if err != nil {
		return 0, err
	}
	u := unheldStatuses{parents: map[entityRef]struct{}{}, clocks: map[entityRef]int64{}}
	table := StreamReported.mutations()
	var dropped int64
	for after := int64(0); after < last; {
		upTo := min(after+logPageBlocks, last)
		blocks, err := q.storedBlocks(ctx, after, upTo)
		if err != nil {
			return 0, err
		}
		for _, b := range blocks {
			for _, e := range b.events[StreamCore] {
				for i := range e.mutations {
					u.core(&e.mutations[i])
				}
			}
			for _, e := range b.events[StreamReported] {
				kept := 0
				for i := range e.mutations {
					m := &e.mutations[i]
					keep, first, err := u.reported(m)
					if err != nil {
						return 0, fmt.Errorf("block %d: %w", b.seq, err)
					}
					if !keep {
						if err := q.exec(ctx, `DELETE FROM `+table+` WHERE write_seq = ? AND idx = ?`, e.writeSeq, i); err != nil {
							return 0, err
						}
						dropped++
						continue
					}
					kind := m.header.Kind
					if _, status := statusParents[m.header.EntityType]; status && kind != Delete {
						kind = Update
						if first {
							kind = Create
						}
					}
					if kept != i || kind != m.header.Kind {
						if err := q.exec(ctx, `UPDATE `+table+` SET idx = ?, kind = ? WHERE write_seq = ? AND idx = ?`, kept, int64(kind), e.writeSeq, i); err != nil {
							return 0, err
						}
					}
					kept++
				}
			}
		}
		after = upTo
	}
	return dropped, nil
}

// sealLog writes the hash of each stream after each block as this format
// makes it from the events the log holds.
func sealLog(ctx context.Context, q *Queries) error {
	return q.walkLog(ctx, eventHash, func(b *storedBlock, s Stream, head *apigen.StreamHead) error {
		return q.exec(ctx, `UPDATE blocks SET `+s.String()+`_hash = ? WHERE block_seq = ?`, head.Hash, b.seq)
	})
}

// restateReported gives the reported stream of a log of an earlier format
// the form of this format, builds every entity table from the log, and seals
// the log again. It returns the number of reports it removed.
func restateReported(ctx context.Context, q *Queries) (int64, error) {
	dropped, err := dropUnheldStatuses(ctx, q)
	if err != nil {
		return 0, err
	}
	if err := q.rebuildFromLog(ctx, true); err != nil {
		return 0, err
	}
	return dropped, sealLog(ctx, q)
}

// versionKeptReported states, in the metadata of each row an earlier format
// kept of an entity of the reported stream, the version the row of this
// format has. An earlier format counted none.
func versionKeptReported(ctx context.Context, tx *sql.Tx, prefix string) error {
	for _, t := range reportedTypes {
		table := entityTables[t]
		rows, err := tx.QueryContext(ctx, `SELECT k.`+table.id+`, k.metadata, r.metadata FROM `+prefix+table.name+` k JOIN `+table.name+` r ON r.`+table.id+` = k.`+table.id)
		if err != nil {
			return err
		}
		type restated struct {
			id       uint64
			metadata []byte
		}
		var changed []restated
		for rows.Next() {
			var id uint64
			var kept, rebuilt apigen.WriteMetadata
			if err := rows.Scan(&id, metadataInto(&kept), metadataInto(&rebuilt)); err != nil {
				rows.Close()
				return err
			}
			kept.Authorship.Version = rebuilt.Authorship.Version
			changed = append(changed, restated{id, metadataBlob(&kept)})
		}
		if err := rows.Close(); err != nil {
			return err
		}
		for _, row := range changed {
			if _, err := tx.ExecContext(ctx, `UPDATE `+prefix+table.name+` SET metadata = ? WHERE `+table.id+` = ?`, row.metadata, row.id); err != nil {
				return err
			}
		}
	}
	return nil
}

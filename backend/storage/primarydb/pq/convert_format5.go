package pq

import (
	"bytes"
	"context"
	"database/sql"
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

// The conversion from storage format 4, which v0.0.638 writes. Format 4
// holds the log as one event for each sequence, in write_events and
// write_event_mutations, with the sequence in global_seq, and the write of a
// row as four columns. The conversion writes the log again as blocks, each
// event of the old log as one block, which is the log of format 5, and
// builds every entity table from the new log as this format holds them. It
// then compares the tables with the ones it replaced, and leaves the
// database at format 4 when they differ. Format 4 pruned rows this format
// keeps, so the comparison is with the view state of the new tables.
//
// Three kinds of body are not carried as they were. A user session that is a
// link or a root session is left out, with every write to it: a session is
// no longer either. A user is written with the status active and without the
// time of its activation, a session without the fields of a link, and the
// settings without the hash of the master password.

const preFormat5Suffix = ".pre-format-5"

const format5MaxNamed = 10

const format5PageSeqs = 2_000

const format4Prefix = "format4_"

// A rule names single deployments and no other entity. A ref whose target is
// not a deployment decodes with no target: the field it used is no longer
// part of the message.
func removedRefTargets(refs []apigen.AuthzEntityRef) int {
	n := 0
	for _, ref := range refs {
		if ref.Target.Value.Value.Deployment == nil {
			n++
		}
	}
	return n
}

func removedSelectorTargets(sel apigen.AuthzEntityRefSelector) int {
	return removedRefTargets(sel.ExactEntityRefs.Value.Values) + removedRefTargets(sel.AllEntityRefsExcluding.Value.Values)
}

func removedGrantTargets(g *apigen.AuthzGrant) int {
	n := 0
	if rule := g.Grant.Value.Rule; rule != nil {
		n += removedSelectorTargets(rule.Selector.EntityRefs)
	}
	if tg := g.Grant.Value.Template; tg != nil {
		for _, binding := range tg.Args {
			if refs := binding.Values.Value.EntityRefs; refs != nil {
				n += removedRefTargets(refs.Values)
			}
		}
	}
	return n
}

func removedTemplateTargets(spec *apigen.AuthzGrantTemplateSpec) int {
	n := 0
	for i := range spec.Rules {
		if sel := spec.Rules[i].Selector.EntityRefs.Value.Selector; sel != nil {
			n += removedSelectorTargets(*sel)
		}
	}
	return n
}

// requireDeploymentRefsOnly refuses a database whose grants or grant
// templates name a single entity that is not a deployment. Dropping the
// reference would change what the rule covers, so the operator removes it on
// the release that still reads it.
func requireDeploymentRefsOnly(ctx context.Context, db *sql.DB) error {
	var named []string
	collect := func(query, kind string, count func(id uint64, blob []byte) (int, error)) error {
		rows, err := db.QueryContext(ctx, query)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var id uint64
			var name string
			var blob []byte
			if err := rows.Scan(&id, &name, &blob); err != nil {
				return err
			}
			n, err := count(id, blob)
			if err != nil {
				return fmt.Errorf("%s %d: %w", kind, id, err)
			}
			if n > 0 {
				named = append(named, fmt.Sprintf("%s %d (%q)", kind, id, name))
			}
		}
		return rows.Err()
	}
	if err := collect(`SELECT id, name, data_blob FROM authz_grants ORDER BY id`, "grant", func(id uint64, blob []byte) (int, error) {
		g, err := apigen.DecodeAuthzGrant(blob)
		if err != nil {
			return 0, err
		}
		return removedGrantTargets(g), nil
	}); err != nil {
		return err
	}
	if err := collect(`SELECT id, name, data_blob FROM authz_grant_templates ORDER BY id`, "grant template", func(id uint64, blob []byte) (int, error) {
		spec, err := apigen.DecodeAuthzGrantTemplateSpec(blob)
		if err != nil {
			return 0, err
		}
		return removedTemplateTargets(spec), nil
	}); err != nil {
		return err
	}
	if len(named) == 0 {
		return nil
	}
	total := len(named)
	if total > format5MaxNamed {
		named = append(named[:format5MaxNamed], fmt.Sprintf("and %d more", total-format5MaxNamed))
	}
	return fmt.Errorf("%d access rules name a single entity that is not a deployment, and from this release a rule names single deployments alone: %s. Start the previous release, remove the entity from each rule, and upgrade again",
		total, strings.Join(named, ", "))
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

// protoVarint is the last varint of a field of a message, or 0 when the
// message states none. protoBytes is the same for a length-delimited field.
func protoField(b []byte, field uint64) (varint uint64, bytes []byte) {
	read := func() uint64 {
		var v uint64
		for shift := 0; len(b) > 0; shift += 7 {
			c := b[0]
			b = b[1:]
			v |= uint64(c&0x7f) << shift
			if c < 0x80 {
				break
			}
		}
		return v
	}
	for len(b) > 0 {
		tag := read()
		switch tag & 7 {
		case 0:
			if v := read(); tag>>3 == field {
				varint = v
			}
		case 1:
			b = b[min(8, len(b)):]
		case 2:
			n := min(read(), uint64(len(b)))
			if tag>>3 == field {
				bytes = b[:n]
			}
			b = b[n:]
		case 5:
			b = b[min(4, len(b)):]
		default:
			return varint, bytes
		}
	}
	return varint, bytes
}

const (
	format4SessionField     = uint64(apigen.CoreEntityType_CORE_ENTITY_USER_SESSION)
	format4SessionKindField = 4
)

// carryFormat4 makes the body of a mutation of the old log what this format
// holds for it. It reports false for a write to a user session that is a
// link or a root session, which is left out.
func carryFormat4(m *storedMutation) (bool, error) {
	if m.payload == nil {
		return true, nil
	}
	switch m.header.EntityType {
	case apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
		_, session := protoField(m.payload, format4SessionField)
		if kind, _ := protoField(session, format4SessionKindField); kind != 0 {
			return false, nil
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER, apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
	default:
		return true, nil
	}
	entity, err := apigen.DecodeCoreEntity(m.payload)
	if err != nil {
		return false, err
	}
	carried := apigen.CoreEntity{}
	switch v := &entity.Value; {
	case v.UserSession != nil:
		was := v.UserSession
		carried.Value.UserSession = &apigen.UserSession{ID: was.ID, SessionID: was.SessionID, UserID: was.UserID, ExpiresAt: was.ExpiresAt,
			RevokedAt: was.RevokedAt, RequestingAddress: was.RequestingAddress, UserAgent: was.UserAgent, TokenHash: was.TokenHash}
	case v.User != nil:
		was := v.User
		carried.Value.User = &apigen.User{ID: was.ID, Name: was.Name, Authentication: was.Authentication, Email: was.Email,
			PasswordHash: was.PasswordHash, Status: apigen.UserStatus_USER_STATUS_ACTIVE}
	case v.SystemConfig != nil:
		settings := carriedSettings(v.SystemConfig)
		carried.Value.SystemConfig = &settings
	default:
		return false, fmt.Errorf("the body is not the entity its header names")
	}
	m.payload = carried.EncodeUnchecked()
	return true, nil
}

// carriedSettings is the settings of format 4 without the hash of the
// master password. A decoded message holds the fields it does not know and
// writes them again, so the settings are built from the fields this format
// has.
func carriedSettings(was *apigen.SystemConfig) apigen.SystemConfig {
	return apigen.SystemConfig{ID: was.ID, Settings: was.Settings, NetworkUlaPrefix: was.NetworkUlaPrefix}
}

// format4Event is one event of the old log: every mutation one sequence
// wrote, to either stream, by one actor, less the mutations that are left
// out. The actor is a user id, the negative of a user id for an agent, and 0
// for the primary, for a node's report and for a root session alike.
type format4Event struct {
	seq, time, actor int64
	mutations        []storedMutation
}

// format4Events reads the events of a range of sequences, with the number of
// mutations it left out. An event whose every mutation is left out is not
// returned.
func format4Events(ctx context.Context, tx *sql.Tx, after, upTo int64) ([]format4Event, int64, error) {
	rows, err := tx.QueryContext(ctx, `SELECT e.seq, e.time, e.actor, m.entity_type, m.entity_id, m.op, m.payload, m.version, m.source_id
FROM write_events e JOIN write_event_mutations m ON m.seq = e.seq
WHERE e.seq > ? AND e.seq <= ?
ORDER BY e.seq, m.idx`, after, upTo)
	if err != nil {
		return nil, 0, err
	}
	defer rows.Close()
	var out []format4Event
	var left int64
	for rows.Next() {
		var seq, eventTime, actor, entityType, op int64
		var version sql.NullInt64
		var source sql.Null[uint64]
		var m storedMutation
		if err := rows.Scan(&seq, &eventTime, &actor, &entityType, &m.header.EntityID, &op, &m.payload, &version, &source); err != nil {
			return nil, 0, err
		}
		m.header.EntityType, m.header.Kind = apigen.CoreEntityType(entityType), apigen.MutationKind(op)
		switch m.header.Kind {
		case Create, Update, Delete:
		default:
			return nil, 0, fmt.Errorf("write event %d: %v %d has op %d", seq, m.header.EntityType, m.header.EntityID, op)
		}
		if source.Valid {
			if m.header.Kind != Create {
				return nil, 0, fmt.Errorf("write event %d: %v %d has op %d and names source %d", seq, m.header.EntityType, m.header.EntityID, op, source.V)
			}
			m.header.Kind, m.header.SourceID = Clone, source.V
		}
		if version.Valid && version.Int64 > 0 {
			m.header.Version = uint32(version.Int64)
		}
		carried, err := carryFormat4(&m)
		if err != nil {
			return nil, 0, fmt.Errorf("write event %d: %v %d: %w", seq, m.header.EntityType, m.header.EntityID, err)
		}
		if !carried {
			left++
			continue
		}
		if n := len(out); n == 0 || out[n-1].seq != seq {
			out = append(out, format4Event{seq: seq, time: eventTime, actor: actor})
		}
		out[len(out)-1].mutations = append(out[len(out)-1].mutations, m)
	}
	return out, left, rows.Err()
}

// format4Actor is the actor the old log would hold for an author.
func format4Actor(a apigen.Author) int64 {
	switch {
	case a.Kind != apigen.AuthorKind_AUTHOR_KIND_USER:
		return 0
	case a.Session.Present && a.Session.Value.Value.AgentSession != nil:
		return -int64(a.ID)
	}
	return int64(a.ID)
}

// historyAuthors derives the author of a mutation of the old log. A user's
// write names the user, and an agent's write names its user in an agent
// session the log did not record, with id 0. A write of actor 0 to the core
// stream is the primary's. To the reported stream it is the write of the
// node the report is about: the node of the instance, or the node of the
// chunk. A node status is written by the primary. No history tells a write
// made with the master password from a write of the primary.
type historyAuthors struct {
	q       *Queries
	primary uint64
}

func (h *historyAuthors) primaryNode(ctx context.Context) (apigen.Author, error) {
	if h.primary == 0 {
		id, err := h.q.PrimaryNodeID(ctx)
		if err != nil {
			return apigen.Author{}, err
		}
		h.primary = id
	}
	return apigen.NodeAuthor(h.primary), nil
}

func (h *historyAuthors) nodeOf(ctx context.Context, query string, id uint64) (apigen.Author, error) {
	var node uint64
	err := h.q.db.QueryRowContext(ctx, query, id).Scan(&node)
	if errors.Is(err, sql.ErrNoRows) {
		return h.primaryNode(ctx)
	}
	return apigen.NodeAuthor(node), err
}

func (h *historyAuthors) of(ctx context.Context, actor int64, m *apigen.Mutation) (apigen.Author, error) {
	switch {
	case actor > 0:
		return apigen.UserAuthor(uint64(actor)), nil
	case actor < 0:
		return apigen.UserAuthor(uint64(-actor)).InAgentSession(0), nil
	}
	t, id := m.Type(), m.EntityID()
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
		var node uint64
		err := h.q.db.QueryRowContext(ctx, `SELECT node_id FROM scheduled_instances WHERE id = ?`, id).Scan(&node)
		if err == nil {
			return apigen.NodeAuthor(node), nil
		}
		if !errors.Is(err, sql.ErrNoRows) {
			return apigen.Author{}, err
		}
		return h.primaryNode(ctx)
	case apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK:
		if e := m.Entity(); e != nil {
			if r, ok := chunkRowOfEntity(&e.Value); ok {
				return apigen.NodeAuthor(r.NodeID), nil
			}
		}
		table, err := chunkTableOf(t)
		if err != nil {
			return apigen.Author{}, err
		}
		return h.nodeOf(ctx, `SELECT node_id FROM `+table.name+` WHERE id = ?`, id)
	}
	return h.primaryNode(ctx)
}

type format5Result struct {
	blocks, mutations, leftOut, emptyEvents, droppedReports int64
	core, reported                                          uint64
}

// format5Materialised is the entity tables format 5 has: those of this
// format but for the two tables of status history, which are new with it.
func format5Materialised() []string {
	return slices.DeleteFunc(slices.Clone(materialisedTables), func(table string) bool {
		return table == "scheduled_instance_status_history" || table == "node_status_history"
	})
}

// format4Materialised is the entity tables format 4 has: those of format 5
// but for the invites and the recoveries, which were new with it.
func format4Materialised() []string {
	return slices.DeleteFunc(format5Materialised(), func(table string) bool {
		return table == "user_invites" || table == "user_recoveries"
	})
}

// viewStateOnly is the rows of a table that an earlier format kept, as a
// condition on the table of this format: an earlier format pruned what has
// left the view state.
var viewStateOnly = map[string]string{
	"scheduled_instances":       `in_view = 1`,
	"deployment_versions":       `in_view = 1`,
	"scheduled_instance_status": `scheduled_instance_id IN (SELECT id FROM scheduled_instances WHERE in_view = 1)`,
}

// moveTablesAside renames the entity tables of an earlier format with a
// prefix and creates the tables of this format in their place. An index
// keeps its name when its table is renamed, so the indexes go first: the
// schema creates them again on the new tables.
func moveTablesAside(ctx context.Context, tx *sql.Tx, tables []string, prefix string) error {
	for _, table := range tables {
		rows, err := tx.QueryContext(ctx, `SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = ? AND sql IS NOT NULL`, table)
		if err != nil {
			return err
		}
		var indexes []string
		for rows.Next() {
			var name string
			if err := rows.Scan(&name); err != nil {
				rows.Close()
				return err
			}
			indexes = append(indexes, name)
		}
		if err := errors.Join(rows.Err(), rows.Close()); err != nil {
			return err
		}
		for _, name := range indexes {
			if _, err := tx.ExecContext(ctx, `DROP INDEX "`+name+`"`); err != nil {
				return err
			}
		}
		if _, err := tx.ExecContext(ctx, `ALTER TABLE `+table+` RENAME TO `+prefix+table); err != nil {
			return err
		}
	}
	sqlitedb.ApplySchema(tx, schemaFiles, "sql/schema*.sql")
	return nil
}

// replayFormat4 writes each event of the old log that holds a mutation this
// format carries as one block, numbered from 1 with no gap, and returns the
// sequence each block was made from. Within a
// block the mutations of a stream are an event for each run of one author.
func replayFormat4(ctx context.Context, tx *sql.Tx, q *Queries, out *format5Result) ([]int64, error) {
	var lastSeq sql.NullInt64
	if err := tx.QueryRowContext(ctx, `SELECT MAX(seq) FROM write_events`).Scan(&lastSeq); err != nil {
		return nil, err
	}
	if err := tx.QueryRowContext(ctx, `SELECT COUNT(*) FROM write_events e WHERE NOT EXISTS (SELECT 1 FROM write_event_mutations m WHERE m.seq = e.seq)`).Scan(&out.emptyEvents); err != nil {
		return nil, err
	}
	authors := historyAuthors{q: q}
	last, seal := int64(0), EmptySeal()
	var seqs []int64
	for after := int64(-1); lastSeq.Valid && after < lastSeq.Int64; after += format5PageSeqs {
		events, left, err := format4Events(ctx, tx, after, after+format5PageSeqs)
		if err != nil {
			return nil, err
		}
		out.leftOut += left
		for _, e := range events {
			w := q.OpenBlock(last, seal)
			var written apigen.Author
			write := func(s Stream) error {
				open := false
				for i := range e.mutations {
					stored := &e.mutations[i]
					if StreamOf(stored.header.EntityType) != s {
						continue
					}
					wire, err := decodeStoredMutation(stored)
					if err != nil {
						return err
					}
					author, err := authors.of(ctx, e.actor, &wire)
					if err != nil {
						return err
					}
					if !open || format4Actor(author) != format4Actor(written) || author.Kind != written.Kind || author.ID != written.ID {
						if open {
							if err := w.end(ctx); err != nil {
								return err
							}
						}
						w.Begin(author.Header(e.time))
						open, written = true, author
					}
					if _, err := w.write(ctx, wire, stored.payload); err != nil {
						return err
					}
				}
				if open {
					return w.end(ctx)
				}
				return nil
			}
			for _, s := range Streams {
				if err := write(s); err != nil {
					return nil, fmt.Errorf("write event %d: %w", e.seq, err)
				}
			}
			block, err := w.Seal(ctx)
			if err != nil {
				return nil, fmt.Errorf("write event %d: %w", e.seq, err)
			}
			last, seal = block.BlockSeq, block.Seal
			seqs = append(seqs, e.seq)
			out.mutations += int64(len(e.mutations))
		}
	}
	out.blocks, out.core, out.reported = last, seal.Core.WriteSeq, seal.Reported.WriteSeq
	return seqs, nil
}

// checkFormat5Log reads the new log back against the old one: block n holds
// the mutations of the nth event of the old log that is carried, each stream
// in the order the event had them, with the type, id, kind and source it had
// and the body that is carried for it, at the event's time and under an
// author the event's actor gives.
func checkFormat5Log(ctx context.Context, tx *sql.Tx, q *Queries, seqs []int64) error {
	for start := 0; start < len(seqs); start += logPageBlocks {
		end := min(start+logPageBlocks, len(seqs))
		blocks, err := q.storedBlocks(ctx, int64(start), int64(end))
		if err != nil {
			return err
		}
		after := int64(-1)
		if start > 0 {
			after = seqs[start-1]
		}
		events, _, err := format4Events(ctx, tx, after, seqs[end-1])
		if err != nil {
			return err
		}
		if len(blocks) != end-start || len(events) != end-start {
			return fmt.Errorf("blocks %d to %d: the log holds %d blocks for %d events", start+1, end, len(blocks), len(events))
		}
		for i, b := range blocks {
			e := &events[i]
			if b.seq != int64(start+i+1) || e.seq != seqs[start+i] {
				return fmt.Errorf("block %d stands where block %d of write event %d is expected", b.seq, start+i+1, seqs[start+i])
			}
			for _, s := range Streams {
				var written []*storedMutation
				for _, event := range b.events[s] {
					author := event.header.AuthorOf()
					if event.header.Time != e.time || event.header.AuthorTime != e.time || format4Actor(author) != e.actor {
						return fmt.Errorf("block %d: an event of %s is at %d by %+v, and write event %d is at %d by actor %d", b.seq, s, event.header.Time, author, e.seq, e.time, e.actor)
					}
					for j := range event.mutations {
						written = append(written, &event.mutations[j])
					}
				}
				n := 0
				for j := range e.mutations {
					old := &e.mutations[j]
					if StreamOf(old.header.EntityType) != s {
						continue
					}
					if n >= len(written) {
						return fmt.Errorf("block %d: %s holds %d mutations and write event %d holds more", b.seq, s, len(written), e.seq)
					}
					got := written[n]
					n++
					want, has := &old.header, &got.header
					if has.EntityType != want.EntityType || has.EntityID != want.EntityID || has.Kind != want.Kind || has.SourceID != want.SourceID ||
						(want.Version != 0 && has.Version != want.Version) ||
						!bytes.Equal(got.payload, old.payload) || (got.payload == nil) != (old.payload == nil) {
						return fmt.Errorf("block %d: %v %d differs from what write event %d logged", b.seq, want.EntityType, want.EntityID, e.seq)
					}
				}
				if n != len(written) {
					return fmt.Errorf("block %d: %s holds %d mutations and write event %d holds %d", b.seq, s, len(written), e.seq, n)
				}
			}
		}
	}
	return nil
}

var format4MetaColumns = []string{"seq", "event_time", "author", "created_time"}

// format4Carried is the rows of an old table this format holds: the user
// sessions that are neither a link nor a root session.
var format4Carried = map[string]string{"user_sessions": ` WHERE kind = 0`}

// checkFormat5Settings compares the settings with the ones they replaced,
// which hold the hash of the master password.
func checkFormat5Settings(ctx context.Context, tx *sql.Tx) error {
	var was, now []byte
	err := tx.QueryRowContext(ctx, `SELECT o.config_blob, n.config_blob FROM `+format4Prefix+`system_config o JOIN system_config n ON n.id = o.id`).Scan(&was, &now)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	if err != nil {
		return err
	}
	cfg, err := apigen.DecodeSystemConfig(was)
	if err != nil {
		return err
	}
	carried := carriedSettings(cfg)
	if !bytes.Equal(carried.EncodeUnchecked(), now) {
		return fmt.Errorf("table system_config: the settings differ from the settings built from the block log")
	}
	return nil
}

type tableColumns struct {
	names []string
	pk    []string
}

func columnsOf(ctx context.Context, tx *sql.Tx, table string) (tableColumns, error) {
	rows, err := tx.QueryContext(ctx, `SELECT name, pk FROM pragma_table_info(?) ORDER BY cid`, table)
	if err != nil {
		return tableColumns{}, err
	}
	defer rows.Close()
	var out tableColumns
	type keyed struct {
		name string
		pk   int
	}
	var keys []keyed
	for rows.Next() {
		var name string
		var pk int
		if err := rows.Scan(&name, &pk); err != nil {
			return out, err
		}
		out.names = append(out.names, name)
		if pk > 0 {
			keys = append(keys, keyed{name, pk})
		}
	}
	slices.SortFunc(keys, func(a, b keyed) int { return a.pk - b.pk })
	for _, k := range keys {
		out.pk = append(out.pk, k.name)
	}
	return out, rows.Err()
}

// checkFormat5Tables compares each table built from the new log with the
// table it replaced. The rows are equal on every column both hold, and the
// write of a row is the one the old columns state: its block is the one made
// from the old sequence, at the same time, by an author the old actor gives.
// Three things the new tables hold and the old did not are left out: the
// version that deletes a deployment, the reason of a crash, and the rows
// that have left the view state. The rows of the old tables that are not
// carried are left out, and the settings are compared apart, without the
// hash of the master password.
func checkFormat5Tables(ctx context.Context, tx *sql.Tx, seqs []int64) error {
	blockOf := func(seq int64) int64 {
		i, found := slices.BinarySearch(seqs, seq)
		if !found {
			return -1
		}
		return int64(i + 1)
	}
	if err := encodeKeptDeployments(ctx, tx, format4Prefix); err != nil {
		return err
	}
	for _, table := range format4Materialised() {
		old := format4Prefix + table
		was, err := columnsOf(ctx, tx, old)
		if err != nil {
			return err
		}
		now, err := columnsOf(ctx, tx, table)
		if err != nil {
			return err
		}
		var shared, meta []string
		for _, name := range was.names {
			switch {
			case slices.Contains(format4MetaColumns, name):
				meta = append(meta, name)
			case table == "system_config" && name == "config_blob":
			case slices.Contains(now.names, name):
				shared = append(shared, name)
			}
		}
		cols := strings.Join(shared, ", ")
		rebuilt := `SELECT ` + cols + ` FROM ` + table
		if view, ok := viewStateOnly[table]; ok {
			rebuilt += ` WHERE ` + view
			if table == "deployment_versions" {
				rebuilt += ` AND deleted = 0`
			}
		}
		var differing int64
		carried := `SELECT ` + cols + ` FROM ` + old + format4Carried[table]
		if err := tx.QueryRowContext(ctx, `SELECT (SELECT COUNT(*) FROM (`+carried+` EXCEPT `+rebuilt+`)) + (SELECT COUNT(*) FROM (`+rebuilt+` EXCEPT `+carried+`))`).Scan(&differing); err != nil {
			return fmt.Errorf("table %s: %w", table, err)
		}
		if differing != 0 {
			return fmt.Errorf("table %s: %d rows differ between the table and the table built from the block log", table, differing)
		}
		if !slices.Contains(now.names, "metadata") {
			continue
		}
		if len(was.pk) == 0 {
			return fmt.Errorf("table %s: no primary key to compare rows by", table)
		}
		on := make([]string, 0, len(was.pk))
		for _, k := range was.pk {
			on = append(on, `n.`+k+` = o.`+k)
		}
		selected := make([]string, 0, len(format4MetaColumns))
		for _, name := range format4MetaColumns {
			if slices.Contains(meta, name) {
				selected = append(selected, `o.`+name)
			} else {
				selected = append(selected, `NULL`)
			}
		}
		rows, err := tx.QueryContext(ctx, `SELECT `+strings.Join(selected, ", ")+`, n.metadata FROM `+old+` o JOIN `+table+` n ON `+strings.Join(on, " AND "))
		if err != nil {
			return fmt.Errorf("table %s: %w", table, err)
		}
		for rows.Next() {
			var seq, eventTime, author, created sql.NullInt64
			var md apigen.WriteMetadata
			if err := rows.Scan(&seq, &eventTime, &author, &created, metadataInto(&md)); err != nil {
				rows.Close()
				return fmt.Errorf("table %s: %w", table, err)
			}
			switch {
			case seq.Valid && blockOf(seq.Int64) != md.Acceptance.BlockSeq,
				eventTime.Valid && eventTime.Int64 != md.Acceptance.Time,
				author.Valid && author.Int64 != format4Actor(md.Authorship.AuthorOf()),
				created.Valid && created.Int64 != md.CreatedTime:
				rows.Close()
				return fmt.Errorf("table %s: a row written at sequence %d, time %d, by actor %d, created at %d holds the metadata %+v", table, seq.Int64, eventTime.Int64, author.Int64, created.Int64, md)
			}
		}
		if err := errors.Join(rows.Err(), rows.Close()); err != nil {
			return fmt.Errorf("table %s: %w", table, err)
		}
	}
	return nil
}

func convertFormat4(ctx context.Context, tx *sql.Tx) (format5Result, error) {
	var out format5Result
	if err := moveTablesAside(ctx, tx, format4Materialised(), format4Prefix); err != nil {
		return out, err
	}
	q := &Queries{db: &conn{raw: tx, inTx: true}}
	seqs, err := replayFormat4(ctx, tx, q, &out)
	if err != nil {
		return out, err
	}
	var logged int64
	if err := tx.QueryRowContext(ctx, `SELECT COUNT(*) FROM write_event_mutations`).Scan(&logged); err != nil {
		return out, err
	}
	if logged != out.mutations+out.leftOut {
		return out, fmt.Errorf("the old log holds %d mutations, and %d were written and %d left out", logged, out.mutations, out.leftOut)
	}
	if err := checkFormat5Log(ctx, tx, q, seqs); err != nil {
		return out, err
	}
	if out.droppedReports, err = restateReported(ctx, q); err != nil {
		return out, err
	}
	if err := q.VerifyLog(ctx); err != nil {
		return out, err
	}
	if err := checkFormat5Tables(ctx, tx, seqs); err != nil {
		return out, err
	}
	if err := checkFormat5Settings(ctx, tx); err != nil {
		return out, err
	}
	for _, table := range format4Materialised() {
		if _, err := tx.ExecContext(ctx, `DROP TABLE `+format4Prefix+table); err != nil {
			return out, err
		}
	}
	for _, table := range []string{"write_event_mutations", "write_events", "global_seq"} {
		if _, err := tx.ExecContext(ctx, `DROP TABLE `+table); err != nil {
			return out, err
		}
	}
	return out, nil
}

func runFormat5Conversion(ctx context.Context, db *sql.DB) (out format5Result, err error) {
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		return out, err
	}
	defer tx.Rollback()
	if out, err = convertFormat4(ctx, tx); err != nil {
		return out, err
	}
	if _, err := tx.ExecContext(ctx, `UPDATE format_version SET version = ? WHERE id = 1`, DataModelFormatVersion); err != nil {
		return out, err
	}
	return out, tx.Commit()
}

func convertFromFormat4(ctx context.Context, db *sql.DB, dbPath string) {
	start := time.Now()
	left := "conversion from format 4: the database is left at format 4"
	err := requireDeploymentRefsOnly(ctx, db)
	if err == nil {
		if err = backupBeforeConversion(db, dbPath+preFormat5Suffix); err != nil {
			err = fmt.Errorf("backup to %s: %w", dbPath+preFormat5Suffix, err)
		}
	}
	var result format5Result
	if err == nil {
		left += ", with a copy at " + dbPath + preFormat5Suffix
		result, err = runFormat5Conversion(ctx, db)
	}
	if err != nil {
		db.Close()
		panic(fmt.Errorf("%s: %w", left, err))
	}
	slog.InfoContext(ctx, fmt.Sprintf("database converted from format 4 to format %d in %s: blocks=%d, mutations=%d, core events=%d, reported events=%d, events with no mutation dropped=%d, mutations of link and root sessions left out=%d, status reports removed from the log=%d",
		DataModelFormatVersion, time.Since(start).Round(time.Millisecond), result.blocks, result.mutations, result.core, result.reported, result.emptyEvents, result.leftOut, result.droppedReports))
}

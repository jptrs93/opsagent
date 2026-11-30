package pq

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"sort"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const preFormat3Suffix = ".pre-format-3"

const format3 = 3

const builtinUserVisibilityGrantName = "default_user_visibility"

const (
	legacyGrantTemplateType int64 = 12
	legacyGrantType         int64 = 13
	legacyGlobalRuleType    int64 = 14
	legacyGlobalRuleRef           = 11
	grantRef                      = 10
)

type wireField struct {
	num  uint64
	typ  uint64
	val  uint64
	data []byte
}

func readVarint(b []byte) (uint64, int) {
	var v uint64
	for i := 0; i < len(b) && i < 10; i++ {
		v |= uint64(b[i]&0x7f) << (7 * uint(i))
		if b[i] < 0x80 {
			return v, i + 1
		}
	}
	return 0, 0
}

func appendVarint(dst []byte, v uint64) []byte {
	for v >= 0x80 {
		dst = append(dst, byte(v)|0x80)
		v >>= 7
	}
	return append(dst, byte(v))
}

func parseWire(b []byte) ([]wireField, error) {
	var out []wireField
	for len(b) > 0 {
		tag, n := readVarint(b)
		if n == 0 {
			return nil, errors.New("truncated tag")
		}
		b = b[n:]
		f := wireField{num: tag >> 3, typ: tag & 7}
		switch f.typ {
		case 0:
			v, n := readVarint(b)
			if n == 0 {
				return nil, errors.New("truncated varint")
			}
			f.val, b = v, b[n:]
		case 1, 5:
			size := 8
			if f.typ == 5 {
				size = 4
			}
			if len(b) < size {
				return nil, errors.New("truncated fixed value")
			}
			f.data, b = b[:size], b[size:]
		case 2:
			l, n := readVarint(b)
			if n == 0 || uint64(len(b)-n) < l {
				return nil, errors.New("truncated bytes")
			}
			f.data, b = b[n:n+int(l)], b[n+int(l):]
		default:
			return nil, fmt.Errorf("wire type %d", f.typ)
		}
		out = append(out, f)
	}
	return out, nil
}

func appendWire(dst []byte, f wireField) []byte {
	dst = appendVarint(dst, f.num<<3|f.typ)
	switch f.typ {
	case 0:
		return appendVarint(dst, f.val)
	case 2:
		dst = appendVarint(dst, uint64(len(f.data)))
	}
	return append(dst, f.data...)
}

var entityRefPaths = map[string]map[uint64]string{
	"AuthzGrantTemplate":             {4: "AuthzGrantTemplateSpec"},
	"AuthzGrantTemplateSpec":         {2: "AuthzTemplateRule"},
	"AuthzTemplateRule":              {2: "AuthzTemplateSelector"},
	"AuthzTemplateSelector":          {4: "AuthzTemplateEntityRefSelector"},
	"AuthzTemplateEntityRefSelector": {2: "AuthzEntityRefSelector"},
	"AuthzGrantSource":               {1: "AuthzRule", 2: "AuthzTemplateGrant"},
	"AuthzRule":                      {2: "AuthzSelector"},
	"AuthzSelector":                  {4: "AuthzEntityRefSelector"},
	"AuthzTemplateGrant":             {2: "AuthzArgumentBinding"},
	"AuthzArgumentBinding":           {2: "AuthzArgumentValues"},
	"AuthzArgumentValues":            {4: "AuthzEntityRefList"},
	"AuthzEntityRefSelector":         {1: "AuthzEntityRefList", 2: "AuthzEntityRefList"},
	"AuthzEntityRefList":             {1: "AuthzEntityRef"},
	"AuthzEntityRef":                 {1: "AuthzEntityRefTarget"},
}

func rewriteGlobalRuleRefs(message string, b []byte, grantID func(uint64) uint64) ([]byte, error) {
	fields, err := parseWire(b)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", message, err)
	}
	children := entityRefPaths[message]
	out := make([]byte, 0, len(b))
	for _, f := range fields {
		switch {
		case message == "AuthzEntityRefTarget" && f.num == legacyGlobalRuleRef && f.typ == 0:
			f.num, f.val = grantRef, grantID(f.val)
		case f.typ == 2 && children[f.num] != "":
			if f.data, err = rewriteGlobalRuleRefs(children[f.num], f.data, grantID); err != nil {
				return nil, err
			}
		}
		out = appendWire(out, f)
	}
	return out, nil
}

func wireMessage(b []byte, num uint64) ([]byte, bool, error) {
	fields, err := parseWire(b)
	if err != nil {
		return nil, false, err
	}
	for _, f := range fields {
		if f.num == num && f.typ == 2 {
			return f.data, true, nil
		}
	}
	return nil, false, nil
}

func encodeGrantEntity(g *apigen.AuthzGrant) []byte {
	e := entityOf(apigen.CoreEntityValueOneof{AuthzGrant: g})
	return e.Encode()
}

type format3Row struct {
	seq, idx   int64
	eventTime  int64
	actor      int64
	entityType int64
	entityID   uint64
	op         int64
	payload    []byte
}

type format3Conversion struct {
	nextGrantID  uint64
	ruleGrantIDs map[uint64]uint64
	builtinID    uint64
	seedFound    bool
	seedRuleID   uint64
	hasSplit     bool
	splitSeq     int64
	splitIdx     int64
	customID     uint64
	extra        []format3Row
	lastPayload  map[uint64]*apigen.AuthzGrant
	liveNames    map[string]uint64
	grants       int
	rules        int
}

func (c *format3Conversion) grantIDOfRule(ruleID uint64) uint64 {
	if id, ok := c.ruleGrantIDs[ruleID]; ok {
		return id
	}
	id := c.nextGrantID
	c.nextGrantID++
	c.ruleGrantIDs[ruleID] = id
	return id
}

func (c *format3Conversion) nameFor(name string, id uint64) string {
	if owner, taken := c.liveNames[name]; taken && owner != id {
		suffix := fmt.Sprintf("_%d", id)
		if len(name)+len(suffix) > 64 {
			name = name[:64-len(suffix)]
		}
		name += suffix
	}
	c.liveNames[name] = id
	return name
}

func (c *format3Conversion) convertGrant(row *format3Row) error {
	inner, ok, err := wireMessage(row.payload, uint64(legacyGrantType))
	if err != nil || !ok {
		return fmt.Errorf("payload has no grant: %v", err)
	}
	fields, err := parseWire(inner)
	if err != nil {
		return err
	}
	var userID uint64
	var sourceBytes []byte
	for _, f := range fields {
		switch {
		case f.num == 2 && f.typ == 0:
			userID = f.val
		case f.num == 3 && f.typ == 2:
			sourceBytes = f.data
		}
	}
	if userID == 0 {
		return errors.New("grant names no user")
	}
	sourceBytes, err = rewriteGlobalRuleRefs("AuthzGrantSource", sourceBytes, c.grantIDOfRule)
	if err != nil {
		return err
	}
	source, err := apigen.DecodeAuthzGrantSource(sourceBytes)
	if err != nil {
		return err
	}
	grant := apigen.AuthzGrant{
		ID:    row.entityID,
		Users: apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: []uint64{userID}})},
		Grant: *source,
	}
	row.payload = encodeGrantEntity(&grant)
	c.grants++
	return nil
}

func legacyGlobalRule(payload []byte) (string, []byte, error) {
	inner, ok, err := wireMessage(payload, uint64(legacyGlobalRuleType))
	if err != nil {
		return "", nil, err
	}
	if !ok {
		return "", nil, errors.New("payload has no global rule")
	}
	fields, err := parseWire(inner)
	if err != nil {
		return "", nil, err
	}
	var name string
	var rule []byte
	for _, f := range fields {
		switch {
		case f.num == 2 && f.typ == 2:
			name = string(f.data)
		case f.num == 3 && f.typ == 2:
			rule = f.data
		}
	}
	return name, rule, nil
}

// findSeededRule locates the rule the primary seeded and the first write
// that changed it. From that write on the rule is the operator's own, so it
// continues as an ordinary grant and the builtin grant is disabled.
func (c *format3Conversion) findSeededRule(rows []format3Row) error {
	var seedRule []byte
	for i := range rows {
		row := &rows[i]
		if row.entityType != legacyGlobalRuleType || row.payload == nil {
			continue
		}
		name, rule, err := legacyGlobalRule(row.payload)
		if err != nil {
			return fmt.Errorf("seq %d idx %d: %w", row.seq, row.idx, err)
		}
		switch {
		case !c.seedFound:
			if name == builtinUserVisibilityGrantName && row.actor == 0 {
				c.seedFound, c.seedRuleID, seedRule = true, row.entityID, rule
				c.builtinID = c.grantIDOfRule(row.entityID)
			}
		case row.entityID == c.seedRuleID && !c.hasSplit && (name != builtinUserVisibilityGrantName || !bytes.Equal(rule, seedRule)):
			c.hasSplit, c.splitSeq, c.splitIdx = true, row.seq, row.idx
		}
	}
	return nil
}

func (c *format3Conversion) convertGlobalRule(row *format3Row) error {
	seeded := c.seedFound && row.entityID == c.seedRuleID
	id := c.grantIDOfRule(row.entityID)
	if seeded && c.hasSplit && row.seq == c.splitSeq && row.idx == c.splitIdx {
		c.customID = c.nextGrantID
		c.nextGrantID++
		disabled := *c.lastPayload[c.builtinID]
		disabled.Disabled = true
		c.lastPayload[c.builtinID] = &disabled
		c.extra = append(c.extra, format3Row{
			seq: row.seq, eventTime: row.eventTime, actor: row.actor,
			entityType: legacyGrantType, entityID: c.builtinID,
			op: int64(apigen.AuthzVerb_AUTHZ_VERB_UPDATE), payload: encodeGrantEntity(&disabled),
		})
		row.op = int64(apigen.AuthzVerb_AUTHZ_VERB_CREATE)
	}
	if seeded && c.customID != 0 {
		id = c.customID
	}
	row.entityType, row.entityID = legacyGrantType, id
	if row.op == int64(apigen.AuthzVerb_AUTHZ_VERB_DELETE) {
		last := c.lastPayload[id]
		if id != c.builtinID || last == nil {
			for name, owner := range c.liveNames {
				if owner == id {
					delete(c.liveNames, name)
				}
			}
			return nil
		}
		disabled := *last
		disabled.Disabled = true
		c.lastPayload[id] = &disabled
		row.op = int64(apigen.AuthzVerb_AUTHZ_VERB_UPDATE)
		row.payload = encodeGrantEntity(&disabled)
		return nil
	}
	name, ruleBytes, err := legacyGlobalRule(row.payload)
	if err != nil {
		return err
	}
	ruleBytes, err = rewriteGlobalRuleRefs("AuthzRule", ruleBytes, c.grantIDOfRule)
	if err != nil {
		return err
	}
	rule, err := apigen.DecodeAuthzRule(ruleBytes)
	if err != nil {
		return err
	}
	if name == "" {
		name = fmt.Sprintf("rule_%d", id)
	}
	grant := apigen.AuthzGrant{
		ID:    id,
		Users: apigen.AuthzUserSelector{AllUsersExcluding: apigen.Some(apigen.UserIdList{})},
		Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: rule}},
	}
	if id == c.builtinID {
		grant.Builtin = apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY
		if last := c.lastPayload[id]; last != nil {
			grant.Disabled = last.Disabled
		}
	}
	for held, owner := range c.liveNames {
		if owner == id && held != name {
			delete(c.liveNames, held)
		}
	}
	grant.Name = apigen.Some(c.nameFor(name, id))
	c.lastPayload[id] = &grant
	row.payload = encodeGrantEntity(&grant)
	c.rules++
	return nil
}

func (c *format3Conversion) convertTemplate(row *format3Row) error {
	fields, err := parseWire(row.payload)
	if err != nil {
		return err
	}
	out := make([]byte, 0, len(row.payload))
	for _, f := range fields {
		if f.num == uint64(legacyGrantTemplateType) && f.typ == 2 {
			if f.data, err = rewriteGlobalRuleRefs("AuthzGrantTemplate", f.data, c.grantIDOfRule); err != nil {
				return err
			}
		}
		out = appendWire(out, f)
	}
	row.payload = out
	return nil
}

func storedDataModelFormat(db *sql.DB) int64 {
	var version int64
	err := db.QueryRow(`SELECT version FROM format_version WHERE id = 1`).Scan(&version)
	if err != nil {
		return 0
	}
	return version
}

func backupBeforeFormat3(db *sql.DB, dbPath string) {
	target := dbPath + preFormat3Suffix
	if _, err := os.Stat(target); err == nil {
		return
	}
	partial := target + ".partial"
	if err := os.Remove(partial); err != nil && !errors.Is(err, os.ErrNotExist) {
		panic(fmt.Errorf("format 3 conversion: backup to %s: %w", target, err))
	}
	if _, err := db.Exec(`VACUUM INTO ?`, partial); err != nil {
		panic(fmt.Errorf("format 3 conversion: backup to %s: %w", target, err))
	}
	if err := os.Rename(partial, target); err != nil {
		panic(fmt.Errorf("format 3 conversion: backup to %s: %w", target, err))
	}
}

func convertToFormat3(ctx context.Context, db *sql.DB, dbPath string) {
	start := time.Now()
	backupBeforeFormat3(db, dbPath)
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		panic(fmt.Errorf("format 3 conversion: %w", err))
	}
	defer tx.Rollback()
	c, err := convertGrantLog(ctx, tx)
	if err != nil {
		panic(fmt.Errorf("format 3 conversion: %w", err))
	}
	if err := tx.Commit(); err != nil {
		panic(fmt.Errorf("format 3 conversion: %w", err))
	}
	slog.InfoContext(ctx, fmt.Sprintf("write log converted to format 3 in %s", time.Since(start).Round(time.Millisecond)),
		"grants", c.grants, "global_rules", c.rules)
}

func convertGrantLog(ctx context.Context, tx *sql.Tx) (*format3Conversion, error) {
	rows, err := readFormat3Rows(ctx, tx)
	if err != nil {
		return nil, err
	}
	c := &format3Conversion{nextGrantID: 1, ruleGrantIDs: map[uint64]uint64{}, lastPayload: map[uint64]*apigen.AuthzGrant{}, liveNames: map[string]uint64{}}
	var next sql.NullInt64
	if err := tx.QueryRowContext(ctx, `SELECT MAX(next) FROM entity_ids WHERE entity_type = ?`, legacyGrantType).Scan(&next); err != nil {
		return nil, err
	}
	if next.Valid && uint64(next.Int64) > c.nextGrantID {
		c.nextGrantID = uint64(next.Int64)
	}
	for _, row := range rows {
		if row.entityType == legacyGrantType && row.entityID >= c.nextGrantID {
			c.nextGrantID = row.entityID + 1
		}
	}
	if err := c.findSeededRule(rows); err != nil {
		return nil, err
	}
	for i := range rows {
		row := &rows[i]
		var err error
		switch {
		case row.entityType == legacyGlobalRuleType:
			err = c.convertGlobalRule(row)
		case row.payload == nil:
		case row.entityType == legacyGrantType:
			err = c.convertGrant(row)
		case row.entityType == legacyGrantTemplateType:
			err = c.convertTemplate(row)
		}
		if err != nil {
			return nil, fmt.Errorf("seq %d idx %d: %w", row.seq, row.idx, err)
		}
		if row.payload != nil {
			if _, err := apigen.DecodeCoreEntity(row.payload); err != nil {
				return nil, fmt.Errorf("seq %d idx %d: converted payload does not decode: %w", row.seq, row.idx, err)
			}
		}
		if _, err := tx.ExecContext(ctx, `UPDATE write_event_mutations SET entity_type = ?, entity_id = ?, op = ?, payload = ? WHERE seq = ? AND idx = ?`,
			row.entityType, row.entityID, row.op, row.payload, row.seq, row.idx); err != nil {
			return nil, fmt.Errorf("seq %d idx %d: %w", row.seq, row.idx, err)
		}
	}
	for _, row := range c.extra {
		if _, err := tx.ExecContext(ctx, `INSERT INTO write_event_mutations (seq, idx, entity_type, entity_id, op, payload)
SELECT ?, COALESCE(MAX(idx), -1) + 1, ?, ?, ?, ? FROM write_event_mutations WHERE seq = ?`,
			row.seq, row.entityType, row.entityID, row.op, row.payload, row.seq); err != nil {
			return nil, fmt.Errorf("seq %d: %w", row.seq, err)
		}
	}
	rows = append(rows, c.extra...)
	sort.SliceStable(rows, func(i, j int) bool { return rows[i].seq < rows[j].seq })
	for _, stmt := range []string{`DROP TABLE IF EXISTS authz_global_rules`, `DROP TABLE IF EXISTS authz_grants`} {
		if _, err := tx.ExecContext(ctx, stmt); err != nil {
			return nil, err
		}
	}
	schema, err := schemaFiles.ReadFile("sql/schema_authz.sql")
	if err != nil {
		return nil, err
	}
	if _, err := tx.ExecContext(ctx, string(schema)); err != nil {
		return nil, err
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM entity_ids WHERE entity_type IN (?, ?)`, legacyGrantType, legacyGlobalRuleType); err != nil {
		return nil, err
	}
	q := &Queries{db: &conn{DBTX: tx}}
	for i := range rows {
		row := &rows[i]
		if row.entityType != legacyGrantType {
			continue
		}
		m, err := decodeWriteEventMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, row.entityID, apigen.AuthzVerb(row.op), sql.Null[uint64]{}, row.payload)
		if err != nil {
			return nil, fmt.Errorf("seq %d idx %d: %w", row.seq, row.idx, err)
		}
		if err := q.reduce(ctx, rowEnvelope{Seq: row.seq, EventTime: row.eventTime, Author: row.actor}, &m); err != nil {
			return nil, err
		}
	}
	if c.nextGrantID > 1 {
		if err := q.bumpEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, c.nextGrantID-1); err != nil {
			return nil, err
		}
	}
	if _, err := tx.ExecContext(ctx, `UPDATE format_version SET version = ? WHERE id = 1`, format3); err != nil {
		return nil, err
	}
	return c, nil
}

func readFormat3Rows(ctx context.Context, tx *sql.Tx) ([]format3Row, error) {
	rs, err := tx.QueryContext(ctx, `SELECT m.seq, m.idx, e.time, e.actor, m.entity_type, m.entity_id, m.op, m.payload
FROM write_event_mutations m JOIN write_events e ON e.seq = m.seq
WHERE m.entity_type IN (?, ?, ?)
ORDER BY m.seq, m.idx`, legacyGrantTemplateType, legacyGrantType, legacyGlobalRuleType)
	if err != nil {
		return nil, err
	}
	defer rs.Close()
	var rows []format3Row
	for rs.Next() {
		var r format3Row
		if err := rs.Scan(&r.seq, &r.idx, &r.eventTime, &r.actor, &r.entityType, &r.entityID, &r.op, &r.payload); err != nil {
			return nil, err
		}
		rows = append(rows, r)
	}
	return rows, rs.Err()
}

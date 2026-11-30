package pq

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"slices"
	"sort"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

const preFormat4Suffix = ".pre-format-4"

const format4 = 4

const (
	spaceField         = 3
	instanceSpaceField = 5
	addressSpaceField  = 2
	format4PageRows    = 2_000
	format4MaxNamed    = 10
)

var deploymentAddressPath = []uint64{4, 1, 1, 2, 2, 2, 5}

var format4Kinds = map[apigen.CoreEntityType]string{
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:      "deployment",
	apigen.CoreEntityType_CORE_ENTITY_SECRET:          "secret",
	apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:     "plain value",
	apigen.CoreEntityType_CORE_ENTITY_ASSET:           "asset",
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY: "vault directory",
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY: "asset directory",
}

type format4Object struct {
	entityType apigen.CoreEntityType
	id         uint64
}

func (o format4Object) String() string {
	return fmt.Sprintf("%s %d", format4Kinds[o.entityType], o.id)
}

type format4Conversion struct {
	spaces     map[format4Object]uint64
	moved      map[format4Object]bool
	rewritten  int
	addresses  int
	stripped   int
	movedKinds map[apigen.CoreEntityType]int
}

func wireUint(fields []wireField, num uint64) uint64 {
	var v uint64
	for _, f := range fields {
		if f.num == num && f.typ == 0 {
			v = f.val
		}
	}
	return v
}

func setWireUint(fields []wireField, num, v uint64) []wireField {
	out := make([]wireField, 0, len(fields)+1)
	placed := v == 0
	for _, f := range fields {
		if f.num == num && f.typ == 0 {
			if !placed {
				out = append(out, wireField{num: num, val: v})
				placed = true
			}
			continue
		}
		out = append(out, f)
	}
	if placed {
		return out
	}
	at := len(out)
	for i, f := range out {
		if f.num > num {
			at = i
			break
		}
	}
	return slices.Insert(out, at, wireField{num: num, val: v})
}

func encodeWire(fields []wireField, size int) []byte {
	out := make([]byte, 0, size+10)
	for _, f := range fields {
		out = appendWire(out, f)
	}
	return out
}

// rewriteWireAt returns b itself when no leaf changed a message, so a payload
// the conversion has no reason to touch keeps its bytes.
func rewriteWireAt(b []byte, path []uint64, leaf func([]wireField) ([]wireField, bool)) ([]byte, bool, error) {
	fields, err := parseWire(b)
	if err != nil {
		return nil, false, err
	}
	changed := false
	if len(path) == 0 {
		if fields, changed = leaf(fields); !changed {
			return b, false, nil
		}
		return encodeWire(fields, len(b)), true, nil
	}
	for i := range fields {
		f := &fields[i]
		if f.num != path[0] || f.typ != 2 {
			continue
		}
		data, inner, err := rewriteWireAt(f.data, path[1:], leaf)
		if err != nil {
			return nil, false, err
		}
		if inner {
			f.data, changed = data, true
		}
	}
	if !changed {
		return b, false, nil
	}
	return encodeWire(fields, len(b)), true, nil
}

func setSpace(space uint64) func([]wireField) ([]wireField, bool) {
	return func(fields []wireField) ([]wireField, bool) {
		if wireUint(fields, spaceField) == space {
			return fields, false
		}
		return setWireUint(fields, spaceField, space), true
	}
}

func dropInstanceSpace(fields []wireField) ([]wireField, bool) {
	kept := slices.DeleteFunc(slices.Clone(fields), func(f wireField) bool { return f.num == instanceSpaceField })
	return kept, len(kept) != len(fields)
}

func (c *format4Conversion) setAddressSpace(fields []wireField) ([]wireField, bool) {
	space := wireUint(fields, addressSpaceField)
	final, known := c.spaces[format4Object{apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, wireUint(fields, 1)}]
	if !known || space == 0 || final == 0 || space == final {
		return fields, false
	}
	c.addresses++
	return setWireUint(fields, addressSpaceField, final), true
}

func (c *format4Conversion) rewriteDeployment(id uint64, b []byte) ([]byte, bool, error) {
	final, known := c.spaces[format4Object{apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, id}]
	changed := false
	if known {
		var err error
		if b, changed, err = rewriteWireAt(b, nil, setSpace(final)); err != nil {
			return nil, false, err
		}
	}
	b, addresses, err := rewriteWireAt(b, deploymentAddressPath, c.setAddressSpace)
	return b, changed || addresses, err
}

func (c *format4Conversion) rewritePayload(t apigen.CoreEntityType, id uint64, payload []byte) ([]byte, bool, error) {
	entity, err := parseWire(payload)
	if err != nil {
		return nil, false, err
	}
	changed := false
	for i := range entity {
		f := &entity[i]
		if f.num != uint64(t) || f.typ != 2 {
			continue
		}
		var data []byte
		var inner bool
		switch t {
		case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
			data, inner, err = c.rewriteDeployment(id, f.data)
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			data, inner, err = rewriteWireAt(f.data, nil, dropInstanceSpace)
		default:
			if final, known := c.spaces[format4Object{t, id}]; known {
				data, inner, err = rewriteWireAt(f.data, nil, setSpace(final))
			}
		}
		if err != nil {
			return nil, false, err
		}
		if inner {
			f.data, changed = data, true
		}
	}
	if !changed {
		return payload, false, nil
	}
	return encodeWire(entity, len(payload)), true, nil
}

func spaceOfConverted(t apigen.CoreEntityType, e *apigen.CoreEntity) (uint64, bool) {
	switch v := e.Value; {
	case t == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT && v.Deployment != nil:
		return v.Deployment.SpaceID, true
	case t == apigen.CoreEntityType_CORE_ENTITY_SECRET && v.Secret != nil:
		return v.Secret.SpaceID, true
	case t == apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE && v.PlainValue != nil:
		return v.PlainValue.SpaceID, true
	case t == apigen.CoreEntityType_CORE_ENTITY_ASSET && v.Asset != nil:
		return v.Asset.SpaceID, true
	}
	return 0, false
}

func (c *format4Conversion) readFinalSpaces(ctx context.Context, tx *sql.Tx) error {
	rs, err := tx.QueryContext(ctx, `SELECT seq, idx, entity_type, entity_id, payload FROM write_event_mutations
WHERE entity_type IN (?, ?, ?, ?) AND op != ? AND payload IS NOT NULL ORDER BY seq, idx`,
		int64(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT), int64(apigen.CoreEntityType_CORE_ENTITY_SECRET),
		int64(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE), int64(apigen.CoreEntityType_CORE_ENTITY_ASSET),
		int64(apigen.AuthzVerb_AUTHZ_VERB_DELETE))
	if err != nil {
		return err
	}
	defer rs.Close()
	for rs.Next() {
		var seq, idx, entityType int64
		var id uint64
		var payload []byte
		if err := rs.Scan(&seq, &idx, &entityType, &id, &payload); err != nil {
			return err
		}
		inner, ok, err := wireMessage(payload, uint64(entityType))
		if err != nil || !ok {
			return fmt.Errorf("seq %d idx %d: payload holds no entity of type %d: %v", seq, idx, entityType, err)
		}
		fields, err := parseWire(inner)
		if err != nil {
			return fmt.Errorf("seq %d idx %d: %w", seq, idx, err)
		}
		o := format4Object{apigen.CoreEntityType(entityType), id}
		space := wireUint(fields, spaceField)
		if previous, seen := c.spaces[o]; seen && previous != space && !c.moved[o] {
			c.moved[o] = true
			c.movedKinds[o.entityType]++
		}
		c.spaces[o] = space
	}
	return rs.Err()
}

type format4Row struct {
	seq, idx   int64
	entityType apigen.CoreEntityType
	entityID   uint64
	payload    []byte
}

func (c *format4Conversion) rewriteLog(ctx context.Context, tx *sql.Tx) error {
	seq, idx := int64(-1), int64(-1)
	for {
		rs, err := tx.QueryContext(ctx, `SELECT seq, idx, entity_type, entity_id, payload FROM write_event_mutations
WHERE entity_type IN (?, ?, ?, ?, ?) AND payload IS NOT NULL AND (seq > ? OR (seq = ? AND idx > ?)) ORDER BY seq, idx LIMIT ?`,
			int64(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT), int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE),
			int64(apigen.CoreEntityType_CORE_ENTITY_SECRET), int64(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE),
			int64(apigen.CoreEntityType_CORE_ENTITY_ASSET), seq, seq, idx, format4PageRows)
		if err != nil {
			return err
		}
		var page []format4Row
		for rs.Next() {
			var r format4Row
			if err := rs.Scan(&r.seq, &r.idx, &r.entityType, &r.entityID, &r.payload); err != nil {
				rs.Close()
				return err
			}
			page = append(page, r)
		}
		rs.Close()
		if err := rs.Err(); err != nil {
			return err
		}
		if len(page) == 0 {
			return nil
		}
		for _, r := range page {
			if err := c.rewriteRow(ctx, tx, r); err != nil {
				return fmt.Errorf("seq %d idx %d: %w", r.seq, r.idx, err)
			}
		}
		seq, idx = page[len(page)-1].seq, page[len(page)-1].idx
	}
}

func (c *format4Conversion) rewriteRow(ctx context.Context, tx *sql.Tx, r format4Row) error {
	payload, changed, err := c.rewritePayload(r.entityType, r.entityID, r.payload)
	if err != nil || !changed {
		return err
	}
	entity, err := apigen.DecodeCoreEntity(payload)
	if err != nil {
		return fmt.Errorf("converted payload does not decode: %w", err)
	}
	if r.entityType == apigen.CoreEntityType_CORE_ENTITY_INSTANCE {
		if entity.Value.Instance == nil {
			return errors.New("converted payload holds no instance")
		}
		c.stripped++
	} else {
		final := c.spaces[format4Object{r.entityType, r.entityID}]
		if space, ok := spaceOfConverted(r.entityType, entity); !ok || space != final {
			return fmt.Errorf("converted payload is in space %d, want %d", space, final)
		}
		c.rewritten++
	}
	_, err = tx.ExecContext(ctx, `UPDATE write_event_mutations SET payload = ? WHERE seq = ? AND idx = ?`, payload, r.seq, r.idx)
	return err
}

var format4IdentityTables = []string{"deployments", "secrets", "configs", "assets", "scheduled_instances", "value_keys", "asset_keys"}

var format4DroppedColumns = map[string]string{"scheduled_instances": "space_id", "deployments": "spec_version"}

var format4RecreatedTables = []string{"scheduled_instances", "scheduled_instance_status", "deployments", "deployment_versions"}

var format4RecreatedSchemas = []string{"sql/schema_scheduled_instances.sql", "sql/schema_deployments.sql"}

const format4Snapshot = "snapshot"

type format4State map[string]map[string][sha256.Size]byte

func (c *format4Conversion) expectConverted(e *apigen.MaterialisedEntity) {
	d := e.Entity.Value.Deployment
	if d == nil {
		return
	}
	if final, known := c.spaces[format4Object{apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, e.EntityID}]; known {
		d.SpaceID = final
	}
	container := d.Spec.Container()
	if container == nil {
		return
	}
	for _, v := range container.Runtime.EnvVars {
		a := v.Value.Address
		if a == nil {
			continue
		}
		if final, known := c.spaces[format4Object{apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, a.DeploymentID}]; known && final != 0 && a.SpaceID != 0 {
			a.SpaceID = final
		}
	}
}

// The tables that hold an encoded document are compared through the snapshot
// and not byte for byte: a rebuild encodes the document again, and a row an
// older build wrote can differ in bytes where it does not differ in meaning
// (system_config gains the defaults of settings added since).
func (c *format4Conversion) dumpState(ctx context.Context, tx *sql.Tx, expect bool) (format4State, error) {
	out := format4State{}
	for _, table := range format4IdentityTables {
		rows, err := dumpFormat4Table(ctx, tx, table)
		if err != nil {
			return nil, fmt.Errorf("reading %s: %w", table, err)
		}
		out[table] = rows
	}
	q := &Queries{db: &conn{DBTX: tx}}
	entities, err := q.SnapshotAll(ctx)
	if err != nil {
		return nil, fmt.Errorf("reading the snapshot: %w", err)
	}
	snapshot := map[string][sha256.Size]byte{}
	seen := map[string]int{}
	for _, e := range entities {
		if expect {
			c.expectConverted(e)
		}
		name := fmt.Sprintf("%v %d", e.EntityType, e.EntityID)
		seen[name]++
		snapshot[fmt.Sprintf("%s entry %d", name, seen[name])] = sha256.Sum256(e.Encode())
	}
	out[format4Snapshot] = snapshot
	return out, nil
}

func dumpFormat4Table(ctx context.Context, tx *sql.Tx, table string) (map[string][sha256.Size]byte, error) {
	info, err := tx.QueryContext(ctx, `SELECT name, pk FROM pragma_table_info(?) ORDER BY cid`, table)
	if err != nil {
		return nil, err
	}
	keyed := map[string]bool{}
	for info.Next() {
		var name string
		var pk int
		if err := info.Scan(&name, &pk); err != nil {
			info.Close()
			return nil, err
		}
		keyed[name] = pk > 0
	}
	info.Close()
	if err := info.Err(); err != nil {
		return nil, err
	}
	rs, err := tx.QueryContext(ctx, `SELECT * FROM `+table)
	if err != nil {
		return nil, err
	}
	defer rs.Close()
	cols, err := rs.Columns()
	if err != nil {
		return nil, err
	}
	out := map[string][sha256.Size]byte{}
	seen := map[string]int{}
	values := make([]any, len(cols))
	dest := make([]any, len(cols))
	for i := range values {
		dest[i] = &values[i]
	}
	for rs.Next() {
		if err := rs.Scan(dest...); err != nil {
			return nil, err
		}
		var key, row strings.Builder
		for i, col := range cols {
			if format4DroppedColumns[table] == col {
				continue
			}
			v := values[i]
			text := fmt.Sprintf("%T:%v", v, v)
			if b, ok := v.([]byte); ok {
				text = fmt.Sprintf("%x", b)
			}
			fmt.Fprintf(&row, "%s=%d:%s", col, len(text), text)
			if keyed[col] {
				fmt.Fprintf(&key, " %s=%v", col, v)
			}
		}
		digest := sha256.Sum256([]byte(row.String()))
		name := strings.TrimSpace(key.String())
		if name == "" {
			name = fmt.Sprintf("row %x", digest[:8])
		}
		if seen[name]++; seen[name] > 1 {
			name = fmt.Sprintf("%s #%d", name, seen[name])
		}
		out[name] = digest
	}
	return out, rs.Err()
}

func compareFormat4State(before, after format4State) error {
	var named []string
	differing := 0
	note := func(text string) {
		differing++
		if len(named) < format4MaxNamed {
			named = append(named, text)
		}
	}
	tables := make([]string, 0, len(before))
	for table := range before {
		tables = append(tables, table)
	}
	sort.Strings(tables)
	for _, table := range tables {
		keys := make([]string, 0, len(before[table]))
		for key := range before[table] {
			keys = append(keys, key)
		}
		for key := range after[table] {
			if _, held := before[table][key]; !held {
				keys = append(keys, key)
			}
		}
		sort.Strings(keys)
		for _, key := range keys {
			was, held := before[table][key]
			now, kept := after[table][key]
			switch {
			case !held:
				note(fmt.Sprintf("%s (%s) is new", table, key))
			case !kept:
				note(fmt.Sprintf("%s (%s) is gone", table, key))
			case was != now:
				note(fmt.Sprintf("%s (%s) differs", table, key))
			}
		}
	}
	if differing == 0 {
		return nil
	}
	return fmt.Errorf("%d rows or snapshot entries differ from the state before the conversion: %s", differing, strings.Join(named, "; "))
}

func loggedKey(e *apigen.CoreEntity) (table string, space, parent uint64, key string, ok bool) {
	switch v := e.Value; {
	case v.Secret != nil:
		return "value_keys", v.Secret.SpaceID, v.Secret.Fs.DirectoryID.Value, v.Secret.Fs.Key, true
	case v.PlainValue != nil:
		return "value_keys", v.PlainValue.SpaceID, v.PlainValue.Fs.DirectoryID.Value, v.PlainValue.Fs.Key, true
	case v.VaultDirectory != nil:
		return "value_keys", v.VaultDirectory.SpaceID, v.VaultDirectory.ParentID.Value, v.VaultDirectory.Key, true
	case v.Asset != nil:
		return "asset_keys", v.Asset.SpaceID, v.Asset.Fs.DirectoryID.Value, v.Asset.Fs.Key, true
	case v.AssetDirectory != nil:
		return "asset_keys", v.AssetDirectory.SpaceID, v.AssetDirectory.ParentID.Value, v.AssetDirectory.Key, true
	}
	return "", 0, 0, "", false
}

func (c *format4Conversion) describe(o format4Object) string {
	if c.moved[o] {
		return fmt.Sprintf("%s (its history changed space and is rewritten to space %d)", o, c.spaces[o])
	}
	return o.String()
}

// keyCollision reads the holder of a key from the tables of the failed
// rebuild, so it must run before the transaction is rolled back.
func (c *format4Conversion) keyCollision(ctx context.Context, tx *sql.Tx, rebuildErr error) error {
	var failed *reduceError
	if !errors.As(rebuildErr, &failed) {
		return rebuildErr
	}
	rs, err := tx.QueryContext(ctx, `SELECT payload FROM write_event_mutations WHERE seq = ? AND entity_type = ? AND entity_id = ? AND payload IS NOT NULL ORDER BY idx`,
		failed.seq, int64(failed.entityType), failed.id)
	if err != nil {
		return rebuildErr
	}
	var payloads [][]byte
	for rs.Next() {
		var payload []byte
		if rs.Scan(&payload) == nil {
			payloads = append(payloads, payload)
		}
	}
	rs.Close()
	taker := format4Object{failed.entityType, failed.id}
	for _, payload := range payloads {
		entity, err := apigen.DecodeCoreEntity(payload)
		if err != nil {
			continue
		}
		table, space, parent, key, ok := loggedKey(entity)
		if !ok {
			continue
		}
		var holder format4Object
		if err := tx.QueryRowContext(ctx, `SELECT kind, id FROM `+table+` WHERE space_id = ? AND parent_id = ? AND key = ?`, space, parent, key).
			Scan(&holder.entityType, &holder.id); err != nil || holder == taker {
			continue
		}
		place := "at the root"
		if parent != 0 {
			place = fmt.Sprintf("in directory %d", parent)
		}
		return fmt.Errorf("key collision at seq %d: %s takes the key %q %s of space %d, which %s holds at that point of the log: %w",
			failed.seq, c.describe(taker), key, place, space, c.describe(holder), rebuildErr)
	}
	return rebuildErr
}

func backupBeforeFormat4(db *sql.DB, dbPath string) error {
	target := dbPath + preFormat4Suffix
	partial := target + ".partial"
	if err := os.Remove(partial); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	if _, err := db.Exec(`VACUUM INTO ?`, partial); err != nil {
		return err
	}
	return os.Rename(partial, target)
}

func convertToFormat4(ctx context.Context, db *sql.DB, dbPath string) {
	start := time.Now()
	c, err := runFormat4Conversion(ctx, db, dbPath)
	if err != nil {
		db.Close()
		panic(fmt.Errorf("format 4 conversion: the database is left at format 3: %w", err))
	}
	slog.InfoContext(ctx, fmt.Sprintf("write log converted to format 4 in %s: moved deployments=%d secrets=%d plain_values=%d assets=%d, payloads rewritten=%d, address references rewritten=%d, instance payloads stripped=%d",
		time.Since(start).Round(time.Millisecond),
		c.movedKinds[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT], c.movedKinds[apigen.CoreEntityType_CORE_ENTITY_SECRET],
		c.movedKinds[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE], c.movedKinds[apigen.CoreEntityType_CORE_ENTITY_ASSET],
		c.rewritten, c.addresses, c.stripped))
}

func runFormat4Conversion(ctx context.Context, db *sql.DB, dbPath string) (*format4Conversion, error) {
	if err := backupBeforeFormat4(db, dbPath); err != nil {
		return nil, fmt.Errorf("backup to %s: %w", dbPath+preFormat4Suffix, err)
	}
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer tx.Rollback()
	c, err := convertSpacesInLog(ctx, tx)
	if err != nil {
		return nil, err
	}
	return c, tx.Commit()
}

func applySchemaInTx(tx *sql.Tx) (err error) {
	defer func() {
		if r := recover(); r != nil {
			err = fmt.Errorf("applying the schema: %v", r)
		}
	}()
	sqlitedb.ApplySchema(tx, schemaFiles, "sql/schema*.sql")
	sqlitedb.ApplyMigrations(tx, migrations)
	return nil
}

func readEntityIDCounters(ctx context.Context, tx *sql.Tx) (map[int64]int64, error) {
	rs, err := tx.QueryContext(ctx, `SELECT entity_type, next FROM entity_ids`)
	if err != nil {
		return nil, err
	}
	defer rs.Close()
	out := map[int64]int64{}
	for rs.Next() {
		var entityType, next int64
		if err := rs.Scan(&entityType, &next); err != nil {
			return nil, err
		}
		out[entityType] = next
	}
	return out, rs.Err()
}

func convertSpacesInLog(ctx context.Context, tx *sql.Tx) (*format4Conversion, error) {
	c := &format4Conversion{spaces: map[format4Object]uint64{}, moved: map[format4Object]bool{}, movedKinds: map[apigen.CoreEntityType]int{}}
	if err := applySchemaInTx(tx); err != nil {
		return nil, err
	}
	var sourceColumn, specVersionColumn int
	if err := tx.QueryRowContext(ctx, `SELECT COUNT(*) FILTER (WHERE name = 'source_id'), COUNT(*) FILTER (WHERE name = 'spec_version') FROM pragma_table_info('write_event_mutations')`).
		Scan(&sourceColumn, &specVersionColumn); err != nil {
		return nil, err
	}
	if sourceColumn == 0 {
		if _, err := tx.ExecContext(ctx, `ALTER TABLE write_event_mutations ADD COLUMN source_id INTEGER`); err != nil {
			return nil, err
		}
	}
	if specVersionColumn != 0 {
		if _, err := tx.ExecContext(ctx, `ALTER TABLE write_event_mutations DROP COLUMN spec_version`); err != nil {
			return nil, err
		}
	}
	if err := c.readFinalSpaces(ctx, tx); err != nil {
		return nil, err
	}
	before, err := c.dumpState(ctx, tx, true)
	if err != nil {
		return nil, err
	}
	counters, err := readEntityIDCounters(ctx, tx)
	if err != nil {
		return nil, err
	}
	if err := c.rewriteLog(ctx, tx); err != nil {
		return nil, err
	}
	for _, table := range format4RecreatedTables {
		if _, err := tx.ExecContext(ctx, `DROP TABLE `+table); err != nil {
			return nil, err
		}
	}
	for _, file := range format4RecreatedSchemas {
		schema, err := schemaFiles.ReadFile(file)
		if err != nil {
			return nil, err
		}
		if _, err := tx.ExecContext(ctx, string(schema)); err != nil {
			return nil, err
		}
	}
	q := &Queries{db: &conn{DBTX: tx}}
	if err := q.RebuildFromLog(ctx); err != nil {
		return nil, fmt.Errorf("rebuild: %w", c.keyCollision(ctx, tx, err))
	}
	for entityType, next := range counters {
		if _, err := tx.ExecContext(ctx, `INSERT INTO entity_ids (entity_type, next) VALUES (?, ?)
ON CONFLICT (entity_type) DO UPDATE SET next = MAX(next, excluded.next)`, entityType, next); err != nil {
			return nil, err
		}
	}
	after, err := c.dumpState(ctx, tx, false)
	if err != nil {
		return nil, err
	}
	if err := compareFormat4State(before, after); err != nil {
		return nil, fmt.Errorf("check: %w", err)
	}
	if _, err := tx.ExecContext(ctx, `UPDATE format_version SET version = ? WHERE id = 1`, format4); err != nil {
		return nil, err
	}
	return c, nil
}

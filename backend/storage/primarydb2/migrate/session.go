package migrate

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	log "github.com/jptrs93/opsagent/backend/storage/primarydb2"
)

// Session converts the blocks of a running Go primary as they commit.
// docs/engineering/go-storage-migration.md states the order of the commits
// and what a start repairs.
type Session struct {
	c        converter
	q        *pq.Queries
	db       *sql.DB
	founding Founding
	keys     *Keys
	cut      int64
	through  int64
	pending  bool
}

func fresh(founding Founding, keys *Keys) converter {
	return converter{
		keys:     keys,
		founding: founding, credentials: map[string]dm.UserKey{}, active: map[uint64][]string{},
		pins:         map[identity]*values{},
		contents:     map[string]*dm.AssetContent{},
		publications: map[uint64]map[string]publication{},
		hosts:        map[string]uint64{},
		wanted:       map[uint64]map[string]*dm.Ingress{},
		history:      newHistory(),
	}
}

// Open converts what the new log lacks. The first open fixes the cut at the
// last block of the source and writes the whole history in one transaction.
func Open(ctx context.Context, q *pq.Queries, db *sql.DB, founding Founding, keys *Keys) (*Session, error) {
	s := &Session{q: q, db: db, founding: founding, keys: keys}
	var tables int
	if err := db.QueryRowContext(ctx, "SELECT count(*) FROM sqlite_master WHERE name='conversion'").Scan(&tables); err != nil {
		return nil, err
	}
	if tables == 0 {
		if err := s.first(ctx); err != nil {
			return nil, err
		}
	} else if err := s.reload(ctx); err != nil {
		return nil, err
	}
	last, err := q.LastBlockSeq(ctx)
	if err != nil {
		return nil, err
	}
	if last < s.through {
		return nil, fmt.Errorf("the new log is converted through source block %d and the source ends at block %d", s.through, last)
	}
	err = s.c.scan(ctx, q, s.through, last, func(b *old.Block) error {
		p, err := s.Prepare(ctx, b)
		if err != nil {
			return err
		}
		_, err = p.Commit()
		return err
	})
	return s, err
}

func (s *Session) first(ctx context.Context) error {
	cut, err := s.q.LastBlockSeq(ctx)
	if err != nil {
		return err
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	s.c = fresh(s.founding, s.keys)
	c := &s.c
	c.tx = tx
	if err := c.found(ctx, s.q, cut); err != nil {
		return err
	}
	if err := c.scan(ctx, s.q, 0, cut, c.note); err != nil {
		return err
	}
	c.history.settle()
	if err := c.scan(ctx, s.q, 0, cut, func(b *old.Block) error { return c.block(ctx, b) }); err != nil {
		return err
	}
	stated, err := json.Marshal(s.founding)
	if err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, "CREATE TABLE conversion (id INTEGER PRIMARY KEY CHECK (id = 1), cut INTEGER NOT NULL, through INTEGER NOT NULL, founding BLOB NOT NULL)"); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, "INSERT INTO conversion VALUES (1,?,?,?)", cut, cut, stated); err != nil {
		return err
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	c.tx, c.sealed, c.live = nil, nil, true
	s.cut, s.through = cut, cut
	return nil
}

// reload rebuilds the state of the converter from the source: it converts
// the blocks the new log holds again and writes nothing. The founding the
// new log stores fixes every value it holds. A node it does not name takes
// the key the caller states, and the next block stores it.
func (s *Session) reload(ctx context.Context) error {
	var stated []byte
	if err := s.db.QueryRowContext(ctx, "SELECT cut, through, founding FROM conversion").Scan(&s.cut, &s.through, &stated); err != nil {
		return err
	}
	var stored Founding
	if err := json.Unmarshal(stated, &stored); err != nil {
		return err
	}
	for node, key := range s.founding.NodeSigningPublicKeys {
		if _, held := stored.NodeSigningPublicKeys[node]; !held {
			stored.NodeSigningPublicKeys[node] = key
		}
	}
	s.founding = stored
	s.c = fresh(s.founding, s.keys)
	c := &s.c
	c.dry = true
	if err := c.found(ctx, s.q, s.cut); err != nil {
		return err
	}
	if err := c.hold(ctx, s.db); err != nil {
		return err
	}
	if err := c.scan(ctx, s.q, 0, s.cut, c.note); err != nil {
		return err
	}
	c.history.settle()
	if err := c.scan(ctx, s.q, 0, s.cut, func(b *old.Block) error { return c.block(ctx, b) }); err != nil {
		return err
	}
	c.live = true
	err := c.scan(ctx, s.q, s.cut, s.through, func(b *old.Block) error {
		if err := c.note(b); err != nil {
			return err
		}
		return c.block(ctx, b)
	})
	if err != nil {
		return err
	}
	c.dry = false
	var head uint64
	var tenant []byte
	if err := s.db.QueryRowContext(ctx, "SELECT (SELECT COALESCE(MAX(seq),0) FROM blocks), tenant_id FROM import_info").Scan(&head, &tenant); err != nil {
		return err
	}
	if head != c.Blocks || [32]byte(tenant) != c.tenant {
		return fmt.Errorf("the new log holds %d blocks of tenant %x and the source converts to %d blocks of tenant %x", head, tenant, c.Blocks, c.tenant)
	}
	return nil
}

func (s *Session) Tenant() [32]byte { return s.c.tenant }

func (s *Session) Report() Report { return s.c.Report }

// Shared is the hostnames more than one deployment claims at the last
// block converted.
func (s *Session) Shared() []Shared { return s.c.shared() }

// Cut is the last source block of the history the first open rewrote.
func (s *Session) Cut() int64 { return s.cut }

// Through is the last source block the new log holds.
func (s *Session) Through() int64 { return s.through }

// Pending is a converted block in an open transaction of the new log.
type Pending struct {
	s  *Session
	tx *sql.Tx
	to int64
}

// Prepare converts the block that follows the last one. The caller commits
// the source first and then the result, or rolls the result back.
func (s *Session) Prepare(ctx context.Context, b *old.Block) (*Pending, error) {
	if s.pending {
		return nil, errors.New("a converted block awaits its commit")
	}
	if b.BlockSeq != s.through+1 {
		return nil, fmt.Errorf("source block %d does not follow block %d", b.BlockSeq, s.through)
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return nil, err
	}
	c := &s.c
	c.tx, c.sealed = tx, nil
	err = c.note(b)
	if err == nil {
		err = c.block(ctx, b)
	}
	if err == nil {
		var stated []byte
		if stated, err = json.Marshal(s.founding); err == nil {
			_, err = tx.ExecContext(ctx, "UPDATE conversion SET through=?, founding=?", b.BlockSeq, stated)
		}
	}
	if err != nil {
		tx.Rollback()
		c.tx = nil
		if reload := s.reload(ctx); reload != nil {
			return nil, errors.Join(err, reload)
		}
		return nil, err
	}
	s.pending = true
	return &Pending{s: s, tx: tx, to: b.BlockSeq}, nil
}

// Commit returns the block the new log gained, and nil when the source
// block converts to nothing.
func (p *Pending) Commit() (*dm.Block, error) {
	s := p.s
	if err := p.tx.Commit(); err != nil {
		return nil, err
	}
	s.pending, s.through = false, p.to
	sealed := s.c.sealed
	s.c.tx, s.c.sealed = nil, nil
	return sealed, nil
}

// Rollback drops the converted block and rebuilds the state it changed.
func (p *Pending) Rollback(ctx context.Context) error {
	s := p.s
	p.tx.Rollback()
	s.pending = false
	s.c.tx = nil
	return s.reload(ctx)
}

// Check replays the new log and compares its sums.
func (s *Session) Check(ctx context.Context) error { return log.Check(ctx, s.db) }

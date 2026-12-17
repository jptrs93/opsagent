// Package primarydb2 is the parallel unsigned SQLite log. Entity versions are
// immutable, and their unique index serves both current and historical reads.
package primarydb2

import (
	"context"
	"database/sql"
	_ "embed"
	"errors"
	"fmt"

	dm "github.com/jptrs93/opsagent/backend/apigen2"
	_ "modernc.org/sqlite"
)

//go:embed schema.sql
var schema string

func Create(ctx context.Context, tx *sql.Tx) error {
	_, err := tx.ExecContext(ctx, schema)
	return err
}

type Head struct {
	Seq uint64
	dm.BlockSeal
}

func Last(ctx context.Context, tx *sql.Tx) (Head, error) {
	var h Head
	var core, reported, cr, rr []byte
	err := tx.QueryRowContext(ctx, "SELECT seq,core_seq,core_hash,reported_seq,reported_hash,core_root,reported_root FROM blocks ORDER BY seq DESC LIMIT 1").Scan(&h.Seq, &h.Core.WriteSeq, &core, &h.Reported.WriteSeq, &reported, &cr, &rr)
	if errors.Is(err, sql.ErrNoRows) {
		return h, nil
	}
	if err != nil {
		return h, err
	}
	if len(core) != 32 || len(reported) != 32 || len(cr) != 32 || len(rr) != 32 {
		return h, errors.New("invalid stream heads")
	}
	h.Core.StateRoot, h.Reported.StateRoot = [32]byte(cr), [32]byte(rr)
	h.Core.Hash, h.Reported.Hash = [32]byte(core), [32]byte(reported)
	return h, nil
}

// Append runs inside the caller's transaction. Roll back the transaction on error.
func Append(ctx context.Context, tx *sql.Tx, block dm.Block, source *int64) error {
	head, err := Last(ctx, tx)
	if err != nil {
		return err
	}
	if len(block.Seal.Signature) > 0 {
		return errors.New("unsigned log cannot store signatures")
	}
	if block.Seq != head.Seq+1 || len(block.Core)+len(block.Reported) == 0 {
		return fmt.Errorf("invalid block %d after %d", block.Seq, head.Seq)
	}
	state, err := loadFacts(ctx, tx)
	if err != nil {
		return err
	}
	changed := map[dm.EntityType]bool{}
	for _, s := range []struct {
		tag    uint32
		head   *dm.StreamHead
		events []dm.Event
	}{{3, &head.Core, block.Core}, {4, &head.Reported, block.Reported}} {
		var events [][32]byte
		for _, event := range s.events {
			if len(event.Mutations) == 0 {
				return errors.New("empty event")
			}
			header, err := event.Header.Encode()
			if err != nil {
				return err
			}
			s.head.WriteSeq++
			if _, err := tx.ExecContext(ctx, "INSERT INTO events VALUES (?,?,?,?,?)", s.tag, s.head.WriteSeq, block.Seq, header, event.Signature); err != nil {
				return err
			}
			var hashes [][32]byte
			for i, m := range event.Mutations {
				h := m.Header
				t := dm.EntityType(h.EntityType)
				if t.Reported() != (s.tag == 4) {
					return fmt.Errorf("wrong stream for type %d", t)
				}
				if err := checkVersion(ctx, tx, h); err != nil {
					return err
				}
				var payload []byte
				if h.Kind != dm.MutationKindDelete {
					if m.Value == nil || m.Value.EntityType() != t || m.Value.EntityID() != h.EntityID {
						return fmt.Errorf("payload identity differs from header %+v", h)
					}
					payload, err = dm.Encode(m.Value)
					if err != nil {
						return fmt.Errorf("%+v: %w", h, err)
					}
				} else if m.Value != nil {
					return errors.New("delete has a value")
				}
				hash, err := dm.MutationHash(h, payload)
				if err != nil {
					return err
				}
				if err := state.add(dm.Acceptance{BlockSeq: block.Seq, WriteSeq: s.head.WriteSeq, Time: block.Time}, event.Header, h, payload); err != nil {
					return err
				}
				changed[t] = true
				hashes = append(hashes, hash)
				if _, err := tx.ExecContext(ctx, "INSERT INTO mutations VALUES (?,?,?,?,?,?,?,?,?)", s.tag, s.head.WriteSeq, i, t, h.EntityID, h.Version, h.Kind, h.SourceID, payload); err != nil {
					return err
				}
			}
			events = append(events, dm.EventHash(header, hashes, event.Signature))
		}
		if len(events) > 0 {
			s.head.StateRoot = state.root(s.tag == 4)
		}
		s.head.Hash = dm.StreamHash(s.head.Hash, s.tag, block.Seq, block.Time, events)
	}
	for t := range changed {
		f := state[t]
		if _, err := tx.ExecContext(ctx, "INSERT OR REPLACE INTO series VALUES (?,?,?)", t, f.Next, f.Sum[:]); err != nil {
			return err
		}
	}
	_, err = tx.ExecContext(ctx, "INSERT INTO blocks VALUES (?,?,?,?,?,?,?,?,?,?)", block.Seq, source, block.Epoch, block.Time, head.Core.WriteSeq, head.Core.Hash[:], head.Reported.WriteSeq, head.Reported.Hash[:], head.Core.StateRoot[:], head.Reported.StateRoot[:])
	return err
}

func checkVersion(ctx context.Context, tx *sql.Tx, h dm.MutationHeader) error {
	var version uint32
	var kind dm.MutationKind
	err := tx.QueryRowContext(ctx, "SELECT version,kind FROM mutations WHERE entity_type=? AND entity_id=? ORDER BY version DESC LIMIT 1", h.EntityType, h.EntityID).Scan(&version, &kind)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	creates := h.Kind == dm.MutationKindCreate || h.Kind == dm.MutationKindClone
	if h.Kind < 1 || h.Kind > 4 || creates != (version == 0) || kind == dm.MutationKindDelete || h.Version != version+1 || (h.SourceID != 0) != (h.Kind == dm.MutationKindClone) {
		return fmt.Errorf("invalid change %+v after version %d kind %d", h, version, kind)
	}
	return nil
}

func Lookup(ctx context.Context, db *sql.DB, t dm.EntityType, id uint64, version uint32) (dm.Entity, error) {
	var payload []byte
	err := db.QueryRowContext(ctx, "SELECT payload FROM mutations WHERE entity_type=? AND entity_id=? AND (?=0 OR version=?) ORDER BY version DESC LIMIT 1", t, id, version, version).Scan(&payload)
	if err != nil {
		return nil, err
	}
	if payload == nil {
		return nil, sql.ErrNoRows
	}
	return dm.Decode(t, payload)
}

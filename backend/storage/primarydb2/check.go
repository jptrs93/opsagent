package primarydb2

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"maps"

	dm "github.com/jptrs93/opsagent/backend/apigen2"
)

// Replay checks the stream commitments and yields one decoded block at a time.
func Replay(ctx context.Context, db *sql.DB, apply func(dm.Block) error) error {
	return replay(ctx, db, apply, facts{})
}

func replay(ctx context.Context, db *sql.DB, apply func(dm.Block) error, state facts) error {
	rows, err := db.QueryContext(ctx, `SELECT b.seq,b.epoch,b.time,b.core_seq,b.core_hash,b.reported_seq,b.reported_hash,b.core_root,b.reported_root,
 e.stream,e.write_seq,e.header,e.signature,m.idx,m.entity_type,m.entity_id,m.version,m.kind,m.source_id,m.payload
 FROM blocks b LEFT JOIN events e ON b.seq=e.block_seq LEFT JOIN mutations m USING(stream,write_seq)
 ORDER BY b.seq,e.stream,e.write_seq,m.idx`)
	if err != nil {
		return err
	}
	defer rows.Close()
	var head dm.BlockSeal
	var block dm.Block
	var event *dm.Event
	var core, reported, coreRoot, reportedRoot []byte
	var coreSeq, reportedSeq uint64
	finish := func() error {
		if block.Seq == 0 {
			return nil
		}
		if head.Core.WriteSeq != coreSeq || head.Reported.WriteSeq != reportedSeq || !bytes.Equal(core, head.Core.Hash[:]) || !bytes.Equal(reported, head.Reported.Hash[:]) {
			return fmt.Errorf("stream head mismatch at block %d", block.Seq)
		}
		if !bytes.Equal(coreRoot, head.Core.StateRoot[:]) || !bytes.Equal(reportedRoot, head.Reported.StateRoot[:]) {
			return fmt.Errorf("state root mismatch at block %d", block.Seq)
		}
		block.Seal = head
		return apply(block)
	}
	var header []byte
	var hashes [][32]byte
	var events [][32]byte
	var stream uint32
	var current *dm.StreamHead
	endEvent := func() {
		if event != nil {
			events = append(events, dm.EventHash(header, hashes, event.Signature))
			hashes = hashes[:0]
			event = nil
		}
	}
	endStream := func() {
		endEvent()
		if current != nil {
			current.StateRoot = state.root(stream == 4)
			current.Hash = dm.StreamHash(current.Hash, stream, block.Seq, block.Time, events)
			events = events[:0]
			current = nil
		}
	}
	for rows.Next() {
		var seq, epoch, write, cs, rs uint64
		var at int64
		var tag uint32
		var idx int
		var h dm.MutationHeader
		var ch, rh, cr, rr, raw, signature, payload []byte
		if err := rows.Scan(&seq, &epoch, &at, &cs, &ch, &rs, &rh, &cr, &rr, &tag, &write, &raw, &signature, &idx, &h.EntityType, &h.EntityID, &h.Version, &h.Kind, &h.SourceID, &payload); err != nil {
			return err
		}
		if seq != block.Seq {
			endStream()
			if err := finish(); err != nil {
				return err
			}
			if seq != block.Seq+1 {
				return fmt.Errorf("out of sequence block %d", seq)
			}
			block = dm.Block{Seq: seq, Epoch: epoch, Time: at}
			coreRoot, reportedRoot = cr, rr
			coreSeq, reportedSeq, core, reported = cs, rs, ch, rh
		}
		if current == nil || tag != stream {
			endStream()
			stream = tag
			switch tag {
			case 3:
				current = &head.Core
			case 4:
				current = &head.Reported
			default:
				return errors.New("unknown stream")
			}
		}
		if event == nil || write != current.WriteSeq {
			endEvent()
			if write != current.WriteSeq+1 {
				return fmt.Errorf("out of sequence write %d in stream %d", write, stream)
			}
			current.WriteSeq = write
			header = raw
			eh, err := dm.DecodeHeader(raw)
			if err != nil {
				return err
			}
			list := &block.Core
			if tag == 4 {
				list = &block.Reported
			}
			*list = append(*list, dm.Event{Header: eh, Signature: signature})
			event = &(*list)[len(*list)-1]
		}
		t := dm.EntityType(h.EntityType)
		if idx != len(event.Mutations) || t.Reported() != (tag == 4) {
			return fmt.Errorf("misplaced mutation at block %d", seq)
		}
		m := dm.Mutation{Header: h}
		if h.Kind != dm.MutationKindDelete {
			m.Value, err = dm.Decode(t, payload)
			if err != nil {
				return fmt.Errorf("block %d type %d id %d: %w", seq, t, h.EntityID, err)
			}
			if m.Value.EntityID() != h.EntityID {
				return errors.New("entity ID mismatch")
			}
		}
		hash, err := dm.MutationHash(h, payload)
		if err != nil {
			return err
		}
		if err := state.add(dm.Acceptance{BlockSeq: seq, WriteSeq: write, Time: at}, event.Header, h, payload); err != nil {
			return err
		}
		hashes = append(hashes, hash)
		event.Mutations = append(event.Mutations, m)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	endStream()
	return finish()
}

func Check(ctx context.Context, db *sql.DB) error {
	var result string
	if err := db.QueryRowContext(ctx, "PRAGMA integrity_check").Scan(&result); err != nil {
		return err
	}
	if result != "ok" {
		return errors.New("SQLite integrity check failed")
	}
	var n int
	if err := db.QueryRowContext(ctx, "SELECT count(*) FROM pragma_foreign_key_check").Scan(&n); err != nil {
		return err
	}
	if n != 0 {
		return errors.New("orphaned log rows")
	}
	state := facts{}
	if err := replay(ctx, db, func(dm.Block) error { return nil }, state); err != nil {
		return err
	}
	tx, err := db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if err != nil {
		return err
	}
	defer tx.Rollback()
	stored, err := loadFacts(ctx, tx)
	if err != nil {
		return err
	}
	if !maps.Equal(stored, state) {
		return errors.New("series facts differ from replay")
	}
	return nil
}

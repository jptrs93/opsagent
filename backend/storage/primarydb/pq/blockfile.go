package pq

import (
	"bytes"
	"context"
	"encoding/binary"
	"fmt"
	"io"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/blockfile"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// A file of blocks holds each block as one record of lib/blockfile. The
// payload of a record is the Block of events.proto in its wire encoding,
// with the payload of each mutation as the bytes the log stores: the hash of
// a stream is over those bytes, and an encoding of a decoded entity need not
// give them back. The write_seq of an event is not in the file. It follows
// from the seal of the block before.

const (
	wireVarint = 0
	wireBytes  = 2

	blockFieldSeq      = 1
	blockFieldEpoch    = 2
	blockFieldCore     = 3
	blockFieldReported = 4
	blockFieldSeal     = 6
)

func blockFieldOf(s Stream) int {
	if s == StreamReported {
		return blockFieldReported
	}
	return blockFieldCore
}

func appendVarintField(b []byte, field int, v uint64) []byte {
	return binary.AppendUvarint(binary.AppendUvarint(b, uint64(field)<<3|wireVarint), v)
}

func appendBytesField(b []byte, field int, payload []byte) []byte {
	b = binary.AppendUvarint(binary.AppendUvarint(b, uint64(field)<<3|wireBytes), uint64(len(payload)))
	return append(b, payload...)
}

// eachField reads the fields of a message. A field of bytes is given as
// payload, and a varint as v.
func eachField(b []byte, visit func(field int, v uint64, payload []byte) error) error {
	for len(b) > 0 {
		tag, n := binary.Uvarint(b)
		if n <= 0 {
			return fmt.Errorf("a field has no tag")
		}
		b = b[n:]
		v, n := binary.Uvarint(b)
		if n <= 0 {
			return fmt.Errorf("field %d has no value", tag>>3)
		}
		b = b[n:]
		switch tag & 7 {
		case wireVarint:
			if err := visit(int(tag>>3), v, nil); err != nil {
				return err
			}
		case wireBytes:
			if v > uint64(len(b)) {
				return fmt.Errorf("field %d is longer than its message", tag>>3)
			}
			if err := visit(int(tag>>3), 0, b[:v:v]); err != nil {
				return err
			}
			b = b[v:]
		default:
			return fmt.Errorf("field %d has wire type %d", tag>>3, tag&7)
		}
	}
	return nil
}

func encodeBlockRecord(b *storedBlock) []byte {
	out := appendVarintField(nil, blockFieldSeq, uint64(b.seq))
	out = appendVarintField(out, blockFieldEpoch, b.epoch)
	for _, s := range Streams {
		events := b.events[s]
		if len(events) == 0 {
			continue
		}
		var stream []byte
		for _, e := range events {
			event := appendBytesField(nil, 1, e.header.Encode())
			for i := range e.mutations {
				m := &e.mutations[i]
				mutation := appendBytesField(nil, 1, m.header.Encode())
				if m.payload != nil {
					mutation = appendBytesField(mutation, 2, appendBytesField(nil, 1, m.payload))
				}
				event = appendBytesField(event, 2, mutation)
			}
			stream = appendBytesField(stream, 1, event)
		}
		out = appendBytesField(out, blockFieldOf(s), stream)
	}
	return appendBytesField(out, blockFieldSeal, b.seal.Encode())
}

func decodeBlockRecord(record []byte) (*storedBlock, error) {
	b := &storedBlock{events: map[Stream][]*storedEvent{}}
	sealed := false
	err := eachField(record, func(field int, v uint64, payload []byte) error {
		switch field {
		case blockFieldSeq:
			b.seq = int64(v)
		case blockFieldEpoch:
			b.epoch = v
		case blockFieldCore, blockFieldReported:
			s := StreamCore
			if field == blockFieldReported {
				s = StreamReported
			}
			return eachField(payload, func(field int, _ uint64, event []byte) error {
				if field != 1 {
					return nil
				}
				e, err := decodeEventRecord(event)
				b.events[s] = append(b.events[s], e)
				return err
			})
		case blockFieldSeal:
			seal, err := apigen.DecodeBlockSeal(payload)
			if err != nil {
				return err
			}
			b.seal, sealed = *seal, true
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	if b.seq < 1 || !sealed {
		return nil, fmt.Errorf("a record holds no block number or no seal")
	}
	return b, nil
}

func decodeEventRecord(event []byte) (*storedEvent, error) {
	e := &storedEvent{}
	return e, eachField(event, func(field int, _ uint64, payload []byte) error {
		switch field {
		case 1:
			header, err := apigen.DecodeEventHeader(payload)
			if err != nil {
				return err
			}
			e.header = *header
		case 2:
			var m storedMutation
			err := eachField(payload, func(field int, _ uint64, part []byte) error {
				switch field {
				case 1:
					header, err := apigen.DecodeMutationHeader(part)
					if err != nil {
						return err
					}
					m.header = *header
				case 2:
					return eachField(part, func(field int, _ uint64, stored []byte) error {
						if field == 1 {
							m.payload = bytes.Clone(stored)
						}
						return nil
					})
				}
				return nil
			})
			if err != nil {
				return err
			}
			e.mutations = append(e.mutations, m)
		}
		return nil
	})
}

const blockFilePage = 500

// WriteBlocks writes the blocks from..to, both included, as the records of a
// file of blocks. It stops after the first block that brings what it wrote
// to stopAtSize bytes or more, with 0 as no limit, and returns the last block
// it wrote.
func (q *Queries) WriteBlocks(ctx context.Context, w io.Writer, from, to, stopAtSize int64) (int64, error) {
	var written int64
	last := from - 1
	for last < to {
		blocks, err := q.storedBlocks(ctx, last, min(last+blockFilePage, to))
		if err != nil {
			return last, err
		}
		if len(blocks) == 0 {
			return last, fmt.Errorf("the log holds no block %d", last+1)
		}
		for _, b := range blocks {
			if b.seq != last+1 {
				return last, fmt.Errorf("the log holds no block %d", last+1)
			}
			n, err := blockfile.WriteRecord(w, encodeBlockRecord(b))
			if err != nil {
				return last, err
			}
			written, last = written+int64(n), b.seq
			if stopAtSize > 0 && written >= stopAtSize {
				return last, nil
			}
		}
	}
	return last, nil
}

// AppendBlocks reads the records of a file of blocks and writes the rows of
// each block after the last one the log holds. A block the log holds already
// is passed over, so two files may overlap. It refuses a block that leaves a
// gap, and a block whose seal is not what its events give after the seal of
// the block before.
func (q *Queries) AppendBlocks(ctx context.Context, r io.Reader) error {
	last, seal, err := q.LastSeal(ctx)
	if err != nil {
		return err
	}
	records := blockfile.NewReader(r)
	for {
		record, err := records.Next()
		if err == io.EOF {
			return nil
		}
		if err != nil {
			return err
		}
		b, err := decodeBlockRecord(record)
		if err != nil {
			return fmt.Errorf("the record after block %d: %w", last, err)
		}
		if b.seq <= last {
			continue
		}
		if b.seq != last+1 {
			return fmt.Errorf("block %d follows block %d", b.seq, last)
		}
		for _, s := range Streams {
			head, events := headOf(&seal, s), b.events[s]
			for _, e := range events {
				head.WriteSeq++
				e.blockSeq, e.writeSeq = b.seq, head.WriteSeq
			}
			if len(events) > 0 {
				head.Hash = streamHash(head.Hash, s, b.seq, events, eventHash)
			}
			if sealed := headOf(&b.seal, s); sealed.WriteSeq != head.WriteSeq || !bytes.Equal(sealed.Hash, head.Hash) {
				return fmt.Errorf("block %d: the seal of %s is event %d with hash %x, and its events give event %d with hash %x", b.seq, s, sealed.WriteSeq, sealed.Hash, head.WriteSeq, head.Hash)
			}
			for _, e := range events {
				if err := q.insertEvent(ctx, s, e); err != nil {
					return err
				}
				for i := range e.mutations {
					if err := q.insertMutation(ctx, s, e.writeSeq, i, &e.mutations[i]); err != nil {
						return err
					}
				}
			}
		}
		if _, err := q.db.ExecContext(ctx, `INSERT INTO blocks (block_seq, epoch, core_write_seq, core_hash, reported_write_seq, reported_hash) VALUES (?, ?, ?, ?, ?, ?)`,
			b.seq, b.epoch, seal.Core.WriteSeq, seal.Core.Hash, seal.Reported.WriteSeq, seal.Reported.Hash); err != nil {
			return err
		}
		last = b.seq
	}
}

// CreateFromBlocks makes the database of a cluster from files of its log.
// read hands each file to appendFile in order. The tables are built from the
// blocks, and every seal is checked as its block is appended. It returns the
// number of the last block.
func CreateFromBlocks(ctx context.Context, dbPath string, read func(appendFile func(io.Reader) error) error) (int64, error) {
	db := sqlitedb.MustOpenWriter(dbPath)
	defer db.Close()
	if holdsTables(db) {
		return 0, fmt.Errorf("create database: %s already holds a database", dbPath)
	}
	sqlitedb.ApplySchema(db, schemaFiles, "sql/schema*.sql")
	sqlitedb.ApplyMigrations(db, migrations)
	markFormatVersion(db)
	q := &Queries{db: &conn{raw: db, root: db, failure: &failure{}}}
	var last int64
	err := q.Tx(ctx, func(tx *Queries) error {
		if err := read(func(r io.Reader) error { return tx.AppendBlocks(ctx, r) }); err != nil {
			return err
		}
		var err error
		if last, err = tx.LastBlockSeq(ctx); err != nil {
			return err
		}
		if last == 0 {
			return fmt.Errorf("the files hold no block")
		}
		return tx.RebuildFromLog(ctx)
	})
	if err != nil {
		return 0, err
	}
	if _, err := db.ExecContext(ctx, `PRAGMA wal_checkpoint(TRUNCATE)`); err != nil {
		return 0, err
	}
	return last, nil
}

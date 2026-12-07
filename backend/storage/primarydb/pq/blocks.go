package pq

import (
	"bytes"
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/binary"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/blockfile"
)

// The value of a Stream is the number of its field in apigen.Block. It is an
// input of the hash of the stream, so it does not change.
type Stream int

const (
	StreamCore     Stream = 3
	StreamReported Stream = 4
)

var Streams = []Stream{StreamCore, StreamReported}

// Epoch is the epoch of every block until an elector names a leader.
const Epoch uint64 = 1

func StreamOf(t apigen.CoreEntityType) Stream {
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS,
		apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK:
		return StreamReported
	}
	return StreamCore
}

func (s Stream) String() string {
	if s == StreamReported {
		return "reported"
	}
	return "core"
}

func (s Stream) events() string    { return s.String() + "_write_events" }
func (s Stream) mutations() string { return s.String() + "_write_event_mutations" }

func mutationsOf(t apigen.CoreEntityType) string { return StreamOf(t).mutations() }

func streamOf(b *apigen.Block, s Stream) *apigen.Maybe[apigen.StreamBlock] {
	if s == StreamReported {
		return &b.Reported
	}
	return &b.Core
}

const (
	sessionKindNone     = 0
	sessionKindUser     = 1
	sessionKindAgent    = 2
	sessionKindInstance = 3
)

func sessionColumns(s apigen.Maybe[apigen.EventSession]) (kind int64, id uint64) {
	switch v := s.Value.Value; {
	case !s.Present:
	case v.UserSession != nil:
		return sessionKindUser, *v.UserSession
	case v.AgentSession != nil:
		return sessionKindAgent, *v.AgentSession
	case v.InstanceSession != nil:
		return sessionKindInstance, *v.InstanceSession
	}
	return sessionKindNone, 0
}

func sessionOf(kind int64, id uint64) apigen.Maybe[apigen.EventSession] {
	switch kind {
	case sessionKindUser:
		return apigen.Some(apigen.EventSession{Value: apigen.EventSessionValueOneof{UserSession: &id}})
	case sessionKindAgent:
		return apigen.Some(apigen.EventSession{Value: apigen.EventSessionValueOneof{AgentSession: &id}})
	case sessionKindInstance:
		return apigen.Some(apigen.EventSession{Value: apigen.EventSessionValueOneof{InstanceSession: &id}})
	}
	return apigen.Maybe[apigen.EventSession]{}
}

type storedMutation struct {
	header  apigen.MutationHeader
	payload []byte
}

// blockTime is the time of the block of the event.
type storedEvent struct {
	blockSeq  int64
	blockTime int64
	writeSeq  uint64
	header    apigen.EventHeader
	mutations []storedMutation
}

// metadata is the write metadata of an entity this event wrote: version is
// the version the write made, created the time of the entity's first write.
func (e *storedEvent) metadata(version uint32, created int64) apigen.WriteMetadata {
	h := &e.header
	return apigen.WriteMetadata{
		Acceptance:  apigen.WriteAcceptance{BlockSeq: e.blockSeq, WriteSeq: e.writeSeq, Time: e.blockTime},
		Authorship:  apigen.WriteAuthorship{AuthorKind: h.AuthorKind, Author: h.Author, Session: h.Session, Version: version, Time: h.AuthorTime},
		CreatedTime: created,
	}
}

type storedBlock struct {
	seq    int64
	epoch  uint64
	time   int64
	events map[Stream][]*storedEvent
	seal   apigen.BlockSeal
}

type Hash = [sha256.Size]byte

// The hash of a stream is over three levels. It is the format of every
// stored seal. A signature is of an event and is not built: the hash of the
// empty byte string stands in its place.
//
//	mutation hash  H(H(header), H(body))
//	event hash     H(header, the hash of each mutation, H(signature))
//	stream hash    H(the stream hash before the block, the stream's field
//	                 number, block_seq, the time of the block, the hash of
//	                 each event)
//
// A header is the encoding of its message. A body is the payload as stored.
// The time of a block is under the hash of each stream it writes.
func mutationHash(m *storedMutation) Hash {
	header, body := sha256.Sum256(m.header.Encode()), sha256.Sum256(m.payload)
	h := sha256.New()
	h.Write(header[:])
	h.Write(body[:])
	return Hash(h.Sum(nil))
}

func eventHash(e *storedEvent) Hash {
	return hashEvent(e.header.Encode(), e)
}

func hashEvent(header []byte, e *storedEvent) Hash {
	h := sha256.New()
	h.Write(header)
	for i := range e.mutations {
		m := mutationHash(&e.mutations[i])
		h.Write(m[:])
	}
	signature := sha256.Sum256(nil)
	h.Write(signature[:])
	return Hash(h.Sum(nil))
}

func streamHash(before []byte, s Stream, b *storedBlock) []byte {
	h := sha256.New()
	h.Write(before)
	h.Write([]byte{byte(s)})
	h.Write(binary.BigEndian.AppendUint64(nil, uint64(b.seq)))
	h.Write(binary.BigEndian.AppendUint64(nil, uint64(b.time)))
	for _, e := range b.events[s] {
		hash := eventHash(e)
		h.Write(hash[:])
	}
	return h.Sum(nil)
}

func EmptySeal() apigen.BlockSeal {
	return apigen.BlockSeal{Core: apigen.StreamHead{Hash: make([]byte, sha256.Size)}, Reported: apigen.StreamHead{Hash: make([]byte, sha256.Size)}}
}

func headOf(seal *apigen.BlockSeal, s Stream) *apigen.StreamHead {
	if s == StreamReported {
		return &seal.Reported
	}
	return &seal.Core
}

func cloneSeal(seal apigen.BlockSeal) apigen.BlockSeal {
	seal.Core.Hash, seal.Reported.Hash = bytes.Clone(seal.Core.Hash), bytes.Clone(seal.Reported.Hash)
	return seal
}

const blockColumns = `block_seq, epoch, time, core_write_seq, core_hash, reported_write_seq, reported_hash`

func scanBlock(scan func(...any) error, b *apigen.BlockMeta) error {
	return scan(&b.BlockSeq, &b.Epoch, &b.Time, &b.Seal.Core.WriteSeq, &b.Seal.Core.Hash, &b.Seal.Reported.WriteSeq, &b.Seal.Reported.Hash)
}

// LastBlock is the last block of the log without its events. A log with no
// block is at block 0 with the empty seal.
func (q *Queries) LastBlock(ctx context.Context) (apigen.BlockMeta, error) {
	var b apigen.BlockMeta
	err := scanBlock(q.db.QueryRowContext(ctx, `SELECT `+blockColumns+` FROM blocks ORDER BY block_seq DESC LIMIT 1`).Scan, &b)
	if errors.Is(err, sql.ErrNoRows) {
		return apigen.BlockMeta{Seal: EmptySeal()}, nil
	}
	return b, err
}

// LastBlockSeq is the number of the last block, and 0 for a log with none.
func (q *Queries) LastBlockSeq(ctx context.Context) (int64, error) {
	var seq int64
	err := q.db.QueryRowContext(ctx, `SELECT COALESCE(MAX(block_seq), 0) FROM blocks`).Scan(&seq)
	return seq, err
}

// BlockWriter writes one block inside a transaction: the events of the
// operations that run until its cut, then the seal. Begin names an author,
// the first mutation it writes to a stream opens its event of that stream,
// and End closes its events.
type BlockWriter struct {
	q      *Queries
	block  apigen.Block
	stored map[Stream][]*storedEvent
	header apigen.EventHeader
	open   map[Stream]bool
	fold   reduction
	bytes  int64
}

// OpenBlock starts the block after last, at time on the leader's clock. q
// runs in the transaction of the block.
func (q *Queries) OpenBlock(last apigen.BlockMeta, time int64) *BlockWriter {
	return &BlockWriter{
		q:      q,
		block:  apigen.Block{BlockSeq: last.BlockSeq + 1, Epoch: Epoch, Time: time, Seal: cloneSeal(last.Seal)},
		stored: map[Stream][]*storedEvent{},
		open:   map[Stream]bool{},
		fold:   reduction{q: q},
	}
}

func (w *BlockWriter) Seq() int64 { return w.block.BlockSeq }

// Begin has the mutations applied until End written as the events of the
// author of header: one event for each stream it writes.
func (w *BlockWriter) Begin(header apigen.EventHeader) {
	w.header = header
	clear(w.open)
}

// Group states the operation group of the events of the current author. An
// operation states it before its first mutation.
func (w *BlockWriter) Group(group apigen.OperationGroup) {
	w.header.OperationGroupID = group
}

// End closes the events of the current author: the reducer marks the view
// state of what the events touched, and a status left with nothing to attach
// to goes.
// A replay of the log runs the same steps at the end of each event.
func (w *BlockWriter) End(ctx context.Context) {
	if err := w.end(ctx); err != nil {
		w.q.db.stop(ctx, err)
	}
}

func (w *BlockWriter) end(ctx context.Context) error {
	clear(w.open)
	return w.fold.close(ctx)
}

// Empty reports whether the block holds no mutation.
func (w *BlockWriter) Empty() bool {
	return len(w.stored) == 0
}

func (w *BlockWriter) event(ctx context.Context, s Stream) (*storedEvent, *apigen.WriteEvent, error) {
	stream := streamOf(&w.block, s)
	if !w.open[s] {
		head := headOf(&w.block.Seal, s)
		head.WriteSeq++
		event := &storedEvent{blockSeq: w.block.BlockSeq, blockTime: w.block.Time, writeSeq: head.WriteSeq, header: w.header}
		if err := w.q.insertEvent(ctx, s, event); err != nil {
			return nil, nil, err
		}
		w.stored[s] = append(w.stored[s], event)
		stream.Present = true
		stream.Value.Events = append(stream.Value.Events, apigen.WriteEvent{Header: w.header})
		w.open[s] = true
	}
	return w.stored[s][len(w.stored[s])-1], &stream.Value.Events[len(stream.Value.Events)-1], nil
}

// Apply appends mutations to the events of the current author and
// materialises them at once, so every reader after it sees the rows those
// mutations describe. The marks of the view state wait for End. It returns each
// mutation as the log holds it, with the version the write made, and the
// metadata its entity now holds. It returns no error: a storage error stops
// the process where it happens, and a mutation the reducer refuses stops it
// here.
func (w *BlockWriter) Apply(ctx context.Context, ms ...Mutation) []apigen.Applied {
	out, err := w.apply(ctx, ms)
	if err != nil {
		w.q.db.stop(ctx, err)
		return nil
	}
	return out
}

func (w *BlockWriter) apply(ctx context.Context, ms []Mutation) ([]apigen.Applied, error) {
	out := make([]apigen.Applied, 0, len(ms))
	for _, m := range ms {
		wire := m.Wire()
		var payload []byte
		if e := wire.Entity(); e != nil {
			payload = e.Encode()
		}
		applied, err := w.write(ctx, wire, payload)
		if err != nil {
			return nil, err
		}
		out = append(out, applied)
	}
	return out, nil
}

// write reduces one mutation and appends it to the event of its stream, with
// payload as the body the log holds.
func (w *BlockWriter) write(ctx context.Context, wire apigen.Mutation, payload []byte) (apigen.Applied, error) {
	s := StreamOf(wire.Type())
	stored, event, err := w.event(ctx, s)
	if err != nil {
		return apigen.Applied{}, err
	}
	md, err := w.fold.reduce(ctx, stored, &wire)
	if err != nil {
		return apigen.Applied{}, err
	}
	row := storedMutation{header: wire.Header, payload: payload}
	if err := w.q.insertMutation(ctx, s, stored.writeSeq, len(stored.mutations), &row); err != nil {
		return apigen.Applied{}, err
	}
	stored.mutations = append(stored.mutations, row)
	event.Mutations = append(event.Mutations, wire)
	return apigen.Applied{Mutation: wire, Metadata: md}, nil
}

// Seal writes the row of the block with the head of each stream after it,
// and returns the block.
func (w *BlockWriter) Seal(ctx context.Context) (*apigen.Block, error) {
	if w.Empty() {
		return nil, fmt.Errorf("block %d: no mutation", w.block.BlockSeq)
	}
	stored := &storedBlock{seq: w.block.BlockSeq, epoch: w.block.Epoch, time: w.block.Time, events: w.stored}
	for _, s := range Streams {
		if len(w.stored[s]) > 0 {
			head := headOf(&w.block.Seal, s)
			head.Hash = streamHash(head.Hash, s, stored)
		}
	}
	stored.seal = w.block.Seal
	var err error
	if w.bytes, err = w.q.insertBlock(ctx, stored); err != nil {
		return nil, err
	}
	return &w.block, nil
}

// Bytes is the size of the block Seal wrote, as LogBytes counts it.
func (w *BlockWriter) Bytes() int64 { return w.bytes }

// insertBlock writes the row of a block whose events are written, adds the
// size of the block to the size of the log, and returns that size: the bytes
// of the block as a record of a file of blocks.
func (q *Queries) insertBlock(ctx context.Context, b *storedBlock) (int64, error) {
	if _, err := q.db.ExecContext(ctx, `INSERT INTO blocks (`+blockColumns+`) VALUES (?, ?, ?, ?, ?, ?, ?)`,
		b.seq, b.epoch, b.time, b.seal.Core.WriteSeq, b.seal.Core.Hash, b.seal.Reported.WriteSeq, b.seal.Reported.Hash); err != nil {
		return 0, err
	}
	size := blockBytes(b)
	_, err := q.db.ExecContext(ctx, `INSERT INTO log_size (id, bytes) VALUES (1, ?) ON CONFLICT (id) DO UPDATE SET bytes = bytes + excluded.bytes`, size)
	return size, err
}

func blockBytes(b *storedBlock) int64 {
	return int64(blockfile.RecordSize(len(encodeBlockRecord(b))))
}

// LogBytes is the size of the write log: the bytes of every block, each as a
// record of a file of blocks.
func (q *Queries) LogBytes(ctx context.Context) (int64, error) {
	var size int64
	err := q.db.QueryRowContext(ctx, `SELECT bytes FROM log_size WHERE id = 1`).Scan(&size)
	return size, err
}

// measureLog writes the size of the log of a database that holds none: one
// that a release up to v0.0.642 wrote last.
func (q *Queries) measureLog(ctx context.Context) error {
	return q.Tx(ctx, func(tx *Queries) error {
		var held int
		if err := tx.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM log_size`).Scan(&held); err != nil || held > 0 {
			return err
		}
		last, err := tx.LastBlockSeq(ctx)
		if err != nil {
			return err
		}
		var size int64
		for after := int64(0); after < last; {
			upTo := min(after+logPageBlocks, last)
			blocks, err := tx.storedBlocks(ctx, after, upTo)
			if err != nil {
				return err
			}
			for _, b := range blocks {
				size += blockBytes(b)
			}
			after = upTo
		}
		_, err = tx.db.ExecContext(ctx, `INSERT INTO log_size (id, bytes) VALUES (1, ?)`, size)
		return err
	})
}

func (q *Queries) insertEvent(ctx context.Context, s Stream, e *storedEvent) error {
	sessionKind, sessionID := sessionColumns(e.header.Session)
	_, err := q.db.ExecContext(ctx, `INSERT INTO `+s.events()+` (write_seq, block_seq, author_kind, author, session_kind, session_id, author_time, operation_group) VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
		e.writeSeq, e.blockSeq, int64(e.header.AuthorKind), e.header.Author, sessionKind, sessionID, e.header.AuthorTime, int64(e.header.OperationGroupID))
	return err
}

func (q *Queries) insertMutation(ctx context.Context, s Stream, writeSeq uint64, idx int, m *storedMutation) error {
	_, err := q.db.ExecContext(ctx, `INSERT INTO `+s.mutations()+` (write_seq, idx, entity_type, entity_id, kind, version, source_id, payload) VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
		writeSeq, idx, int64(m.header.EntityType), m.header.EntityID, int64(m.header.Kind), m.header.Version, m.header.SourceID, m.payload)
	return err
}

func (q *Queries) storedBlocks(ctx context.Context, after, upTo int64) ([]*storedBlock, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+blockColumns+` FROM blocks WHERE block_seq > ? AND block_seq <= ? ORDER BY block_seq`, after, upTo)
	if err != nil {
		return nil, err
	}
	var out []*storedBlock
	bySeq := map[int64]*storedBlock{}
	for rows.Next() {
		var meta apigen.BlockMeta
		if err := scanBlock(rows.Scan, &meta); err != nil {
			rows.Close()
			return nil, err
		}
		b := &storedBlock{seq: meta.BlockSeq, epoch: meta.Epoch, time: meta.Time, seal: meta.Seal, events: map[Stream][]*storedEvent{}}
		out = append(out, b)
		bySeq[b.seq] = b
	}
	if err := rows.Close(); err != nil {
		return nil, err
	}
	for _, s := range Streams {
		events, err := q.storedEvents(ctx, s, `e.block_seq > ? AND e.block_seq <= ?`, after, upTo)
		if err != nil {
			return nil, err
		}
		for _, e := range events {
			b := bySeq[e.blockSeq]
			b.events[s] = append(b.events[s], e)
		}
	}
	return out, nil
}

// storedEvents reads the events of one stream that match where, in order of
// write_seq, each with the time of its block and with its mutations in the
// order they were written. An event of a converted log may hold no mutation.
func (q *Queries) storedEvents(ctx context.Context, s Stream, where string, args ...any) ([]*storedEvent, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT e.write_seq, e.block_seq, b.time, e.author_kind, e.author, e.session_kind, e.session_id, e.author_time, e.operation_group,
m.entity_type, m.entity_id, m.kind, m.version, m.source_id, m.payload
FROM `+s.events()+` e LEFT JOIN blocks b ON b.block_seq = e.block_seq LEFT JOIN `+s.mutations()+` m ON m.write_seq = e.write_seq
WHERE `+where+`
ORDER BY e.write_seq, m.idx`, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*storedEvent
	for rows.Next() {
		var writeSeq, sessionID uint64
		var blockSeq, authorKind, sessionKind, group int64
		var blockTime, entityType, entityID, kind, version, source sql.NullInt64
		var header apigen.EventHeader
		var m storedMutation
		if err := rows.Scan(&writeSeq, &blockSeq, &blockTime, &authorKind, &header.Author, &sessionKind, &sessionID, &header.AuthorTime, &group,
			&entityType, &entityID, &kind, &version, &source, &m.payload); err != nil {
			return nil, err
		}
		if !blockTime.Valid {
			return nil, fmt.Errorf("%s event %d: block %d is missing", s, writeSeq, blockSeq)
		}
		if n := len(out); n == 0 || out[n-1].writeSeq != writeSeq {
			header.AuthorKind, header.Session, header.OperationGroupID = apigen.AuthorKind(authorKind), sessionOf(sessionKind, sessionID), apigen.OperationGroup(group)
			out = append(out, &storedEvent{blockSeq: blockSeq, blockTime: blockTime.Int64, writeSeq: writeSeq, header: header})
		}
		if !entityType.Valid {
			continue
		}
		m.header = apigen.MutationHeader{
			EntityType: apigen.CoreEntityType(entityType.Int64), Kind: apigen.MutationKind(kind.Int64),
			EntityID: uint64(entityID.Int64), Version: uint32(version.Int64), SourceID: uint64(source.Int64),
		}
		current := out[len(out)-1]
		current.mutations = append(current.mutations, m)
	}
	return out, rows.Err()
}

func decodeStoredMutation(m *storedMutation) (apigen.Mutation, error) {
	out := apigen.Mutation{Header: m.header}
	t, id := m.header.EntityType, m.header.EntityID
	switch m.header.Kind {
	case apigen.MutationKind_MUTATION_KIND_DELETE:
		return out, nil
	case apigen.MutationKind_MUTATION_KIND_CREATE, apigen.MutationKind_MUTATION_KIND_UPDATE, apigen.MutationKind_MUTATION_KIND_CLONE:
	default:
		return out, fmt.Errorf("%v %d: unknown kind %d", t, id, int64(m.header.Kind))
	}
	if m.header.SourceID != 0 && m.header.Kind != apigen.MutationKind_MUTATION_KIND_CLONE {
		return out, fmt.Errorf("%v %d: kind %d names source %d", t, id, int64(m.header.Kind), m.header.SourceID)
	}
	entity, err := apigen.DecodeCoreEntity(m.payload)
	if err != nil {
		return out, err
	}
	StampEntityID(entity, id)
	out.Body.Payload = apigen.Some(*entity)
	return out, nil
}

func decodeStoredEvent(e *storedEvent) (apigen.WriteEvent, error) {
	out := apigen.WriteEvent{Header: e.header, Mutations: make([]apigen.Mutation, 0, len(e.mutations))}
	for i := range e.mutations {
		m, err := decodeStoredMutation(&e.mutations[i])
		if err != nil {
			return out, fmt.Errorf("event %d: %w", e.writeSeq, err)
		}
		out.Mutations = append(out.Mutations, m)
	}
	return out, nil
}

func decodeStoredBlock(b *storedBlock) (*apigen.Block, error) {
	block := &apigen.Block{BlockSeq: b.seq, Epoch: b.epoch, Time: b.time, Seal: b.seal}
	for _, s := range Streams {
		for _, e := range b.events[s] {
			event, err := decodeStoredEvent(e)
			if err != nil {
				return nil, fmt.Errorf("block %d: %w", b.seq, err)
			}
			stream := streamOf(block, s)
			stream.Present = true
			stream.Value.Events = append(stream.Value.Events, event)
		}
	}
	return block, nil
}

// Blocks is the stream of blocks with after < block_seq <= upTo.
func (q *Queries) Blocks(ctx context.Context, after, upTo int64) ([]*apigen.Block, error) {
	stored, err := q.storedBlocks(ctx, after, upTo)
	if err != nil {
		return nil, err
	}
	out := make([]*apigen.Block, 0, len(stored))
	for _, b := range stored {
		block, err := decodeStoredBlock(b)
		if err != nil {
			return nil, err
		}
		out = append(out, block)
	}
	return out, nil
}

// StreamBlock is what one block wrote to one stream, read without the other
// stream: the time of the block, the events, and the head of the stream
// after the block.
type StreamBlock struct {
	BlockSeq int64
	Time     int64
	Events   []apigen.WriteEvent
	Head     apigen.StreamHead
}

// StreamBlocks reads one stream alone: the blocks that hold the events with
// afterWriteSeq < write_seq <= afterWriteSeq + limit. A block is returned
// whole, so the last one may hold events past the limit.
func (q *Queries) StreamBlocks(ctx context.Context, s Stream, afterWriteSeq uint64, limit int) ([]StreamBlock, error) {
	var first, last sql.NullInt64
	if err := q.db.QueryRowContext(ctx, `SELECT MIN(block_seq), MAX(block_seq) FROM `+s.events()+` WHERE write_seq > ? AND write_seq <= ?`,
		afterWriteSeq, afterWriteSeq+uint64(limit)).Scan(&first, &last); err != nil {
		return nil, err
	}
	out := []StreamBlock{}
	if !first.Valid {
		return out, nil
	}
	events, err := q.storedEvents(ctx, s, `e.write_seq > ? AND e.block_seq <= ?`, afterWriteSeq, last.Int64)
	if err != nil {
		return nil, err
	}
	rows, err := q.db.QueryContext(ctx, `SELECT block_seq, `+s.String()+`_write_seq, `+s.String()+`_hash FROM blocks WHERE block_seq >= ? AND block_seq <= ?`, first.Int64, last.Int64)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	heads := map[int64]apigen.StreamHead{}
	for rows.Next() {
		var seq int64
		var head apigen.StreamHead
		if err := rows.Scan(&seq, &head.WriteSeq, &head.Hash); err != nil {
			return nil, err
		}
		heads[seq] = head
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	for _, e := range events {
		event, err := decodeStoredEvent(e)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", s, err)
		}
		if n := len(out); n == 0 || out[n-1].BlockSeq != e.blockSeq {
			out = append(out, StreamBlock{BlockSeq: e.blockSeq, Time: e.blockTime, Head: heads[e.blockSeq]})
		}
		current := &out[len(out)-1]
		current.Events = append(current.Events, event)
	}
	return out, nil
}

const logPageBlocks = 2_000

// VerifyLog reads every block against its seal: the numbers of the blocks
// and of the events of each stream have no gap, and the hash of each stream
// is the one the log gives.
func (q *Queries) VerifyLog(ctx context.Context) error {
	return q.verifyLog(ctx, streamHash)
}

func (q *Queries) verifyLog(ctx context.Context, hash streamHasher) error {
	return q.walkLog(ctx, hash, func(b *storedBlock, s Stream, head *apigen.StreamHead) error {
		sealed := headOf(&b.seal, s)
		if sealed.WriteSeq != head.WriteSeq || !bytes.Equal(sealed.Hash, head.Hash) {
			return fmt.Errorf("block %d: the seal of %s is event %d with hash %x, and the log gives event %d with hash %x", b.seq, s, sealed.WriteSeq, sealed.Hash, head.WriteSeq, head.Hash)
		}
		return nil
	})
}

type streamHasher func(before []byte, s Stream, b *storedBlock) []byte

// walkLog reads every block in order and gives each stream of each block to
// visit, with the head of the stream after the block as the log gives it
// under hash. It refuses a gap in the numbers of the blocks or of the events
// of a stream.
func (q *Queries) walkLog(ctx context.Context, hash streamHasher, visit func(b *storedBlock, s Stream, head *apigen.StreamHead) error) error {
	last, err := q.LastBlockSeq(ctx)
	if err != nil {
		return err
	}
	seal := EmptySeal()
	next := int64(1)
	for after := int64(0); after < last; {
		upTo := min(after+logPageBlocks, last)
		blocks, err := q.storedBlocks(ctx, after, upTo)
		if err != nil {
			return err
		}
		for _, b := range blocks {
			if b.seq != next {
				return fmt.Errorf("block %d follows block %d", b.seq, next-1)
			}
			next++
			if len(b.events) == 0 {
				return fmt.Errorf("block %d: no event", b.seq)
			}
			for _, s := range Streams {
				head, events := headOf(&seal, s), b.events[s]
				for _, e := range events {
					if e.writeSeq != head.WriteSeq+1 {
						return fmt.Errorf("block %d: %s event %d follows event %d", b.seq, s, e.writeSeq, head.WriteSeq)
					}
					head.WriteSeq = e.writeSeq
				}
				if len(events) > 0 {
					head.Hash = hash(head.Hash, s, b)
				}
				if err := visit(b, s, head); err != nil {
					return err
				}
			}
		}
		after = upTo
	}
	if next != last+1 {
		return fmt.Errorf("the last block is %d and the log holds %d blocks", last, next-1)
	}
	return nil
}

// LatestMutation returns an entity's newest logged mutation, a delete
// included, or sql.ErrNoRows when the log never saw the entity.
func (q *Queries) LatestMutation(ctx context.Context, t apigen.CoreEntityType, id uint64) (*apigen.Mutation, error) {
	stored := storedMutation{header: apigen.MutationHeader{EntityType: t, EntityID: id}}
	var kind int64
	if err := q.db.QueryRowContext(ctx, `SELECT kind, version, source_id, payload FROM `+mutationsOf(t)+` WHERE entity_type = ? AND entity_id = ? ORDER BY write_seq DESC, idx DESC LIMIT 1`,
		int64(t), id).Scan(&kind, &stored.header.Version, &stored.header.SourceID, &stored.payload); err != nil {
		return nil, err
	}
	stored.header.Kind = apigen.MutationKind(kind)
	m, err := decodeStoredMutation(&stored)
	if err != nil {
		return nil, err
	}
	return &m, nil
}

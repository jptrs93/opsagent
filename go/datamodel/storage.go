package datamodel

import "bytes"

type StreamHead struct {
	WriteSeq  uint64
	Hash      [32]byte
	StateRoot [32]byte
}

func (h *StreamHead) AppendTo(out []byte) []byte {
	if h.WriteSeq != 0 {
		out = PutVarintField(out, 1, h.WriteSeq)
	}
	if h.Hash != [32]byte{} {
		out = PutLenField(out, 2, h.Hash[:])
	}
	if h.StateRoot != [32]byte{} {
		out = PutLenField(out, 3, h.StateRoot[:])
	}
	return out
}

func DecodeStreamHead(encoded []byte) (head StreamHead, err error) {
	fields := Reader{Bytes: encoded}
	if head.WriteSeq, err = fields.nonzero(1); err != nil {
		return head, err
	}
	if head.Hash, err = fields.nonzeroArray32(2); err != nil {
		return head, err
	}
	if head.StateRoot, err = fields.nonzeroArray32(3); err != nil {
		return head, err
	}
	return head, fields.Finish()
}

type BlockSeal struct {
	Core      StreamHead
	Reported  StreamHead
	Signature []byte
}

func (s *BlockSeal) AppendTo(out []byte) []byte {
	if body := s.Core.AppendTo(nil); len(body) != 0 {
		out = PutLenField(out, 1, body)
	}
	if body := s.Reported.AppendTo(nil); len(body) != 0 {
		out = PutLenField(out, 2, body)
	}
	if len(s.Signature) != 0 {
		out = PutLenField(out, 4, s.Signature)
	}
	return out
}

func DecodeBlockSeal(encoded []byte) (seal BlockSeal, err error) {
	fields := Reader{Bytes: encoded}
	body, err := fields.nonempty(1)
	if err != nil {
		return seal, err
	}
	if seal.Core, err = DecodeStreamHead(body); err != nil {
		return seal, err
	}
	if body, err = fields.nonempty(2); err != nil {
		return seal, err
	}
	if seal.Reported, err = DecodeStreamHead(body); err != nil {
		return seal, err
	}
	if body, err = fields.nonempty(4); err != nil {
		return seal, err
	}
	seal.Signature = bytes.Clone(body)
	return seal, fields.Finish()
}

type BlockMeta struct {
	BlockSeq uint64
	Epoch    uint64
	Time     int64
	Seal     BlockSeal
}

func (m *BlockMeta) AppendTo(out []byte) []byte {
	if m.BlockSeq != 0 {
		out = PutVarintField(out, 1, m.BlockSeq)
	}
	if m.Epoch != 0 {
		out = PutVarintField(out, 2, m.Epoch)
	}
	if m.Time != 0 {
		out = PutVarintField(out, 3, Zigzag(m.Time))
	}
	if body := m.Seal.AppendTo(nil); len(body) != 0 {
		out = PutLenField(out, 4, body)
	}
	return out
}

func DecodeBlockMeta(encoded []byte) (meta BlockMeta, err error) {
	fields := Reader{Bytes: encoded}
	if meta.BlockSeq, err = fields.nonzero(1); err != nil {
		return meta, err
	}
	if meta.Epoch, err = fields.nonzero(2); err != nil {
		return meta, err
	}
	time, err := fields.nonzero(3)
	if err != nil {
		return meta, err
	}
	meta.Time = Unzigzag(time)
	body, err := fields.nonempty(4)
	if err != nil {
		return meta, err
	}
	if meta.Seal, err = DecodeBlockSeal(body); err != nil {
		return meta, err
	}
	return meta, fields.Finish()
}

type VersionRange struct {
	FirstBlock       uint64
	DataModelVersion uint32
}

func (v *VersionRange) AppendTo(out []byte) []byte {
	if v.FirstBlock != 0 {
		out = PutVarintField(out, 1, v.FirstBlock)
	}
	if v.DataModelVersion != 0 {
		out = PutVarintField(out, 2, uint64(v.DataModelVersion))
	}
	return out
}

func DecodeVersionRange(encoded []byte) (versions VersionRange, err error) {
	fields := Reader{Bytes: encoded}
	if versions.FirstBlock, err = fields.nonzero(1); err != nil {
		return versions, err
	}
	if versions.DataModelVersion, err = fields.nonzeroU32(2); err != nil {
		return versions, err
	}
	return versions, fields.Finish()
}

type WrittenPages struct {
	Pages    []uint32
	Checksum uint64
}

func (w *WrittenPages) AppendTo(out []byte) []byte {
	out = putU32List(out, 1, w.Pages)
	if w.Checksum != 0 {
		out = PutVarintField(out, 2, w.Checksum)
	}
	return out
}

func DecodeWrittenPages(encoded []byte) (written WrittenPages, err error) {
	fields := Reader{Bytes: encoded}
	packed, err := fields.nonempty(1)
	if err != nil {
		return written, err
	}
	if written.Pages, err = u32List(packed); err != nil {
		return written, err
	}
	if written.Checksum, err = fields.nonzero(2); err != nil {
		return written, err
	}
	return written, fields.Finish()
}

type Series struct {
	EntityType uint32
	Table      uint32
}

func (s *Series) AppendTo(out []byte) []byte {
	if s.EntityType != 0 {
		out = PutVarintField(out, 1, uint64(s.EntityType))
	}
	if s.Table != 0 {
		out = PutVarintField(out, 2, uint64(s.Table))
	}
	return out
}

func DecodeSeries(encoded []byte) (series Series, err error) {
	fields := Reader{Bytes: encoded}
	if series.EntityType, err = fields.nonzeroU32(1); err != nil {
		return series, err
	}
	if series.Table, err = fields.nonzeroU32(2); err != nil {
		return series, err
	}
	return series, fields.Finish()
}

type Root struct {
	RootSeq  uint64
	Format   uint32
	PageSize uint32
	Block    BlockMeta
	Versions []VersionRange
	Series   []Series
	Written  *WrittenPages
}

func (r *Root) AppendTo(out []byte) []byte {
	if r.RootSeq != 0 {
		out = PutVarintField(out, 1, r.RootSeq)
	}
	if r.Format != 0 {
		out = PutVarintField(out, 2, uint64(r.Format))
	}
	if r.PageSize != 0 {
		out = PutVarintField(out, 3, uint64(r.PageSize))
	}
	if body := r.Block.AppendTo(nil); len(body) != 0 {
		out = PutLenField(out, 4, body)
	}
	if len(r.Versions) != 0 {
		var list []byte
		for at := range r.Versions {
			list = PutLenPrefixed(list, r.Versions[at].AppendTo(nil))
		}
		out = PutLenField(out, 5, list)
	}
	if len(r.Series) != 0 {
		var list, body []byte
		for at := range r.Series {
			body = r.Series[at].AppendTo(body[:0])
			list = PutLenPrefixed(list, body)
		}
		out = PutLenField(out, 6, list)
	}
	if r.Written != nil {
		out = PutLenField(out, 7, r.Written.AppendTo(nil))
	}
	return out
}

func DecodeRoot(encoded []byte) (root Root, err error) {
	fields := Reader{Bytes: encoded}
	if root.RootSeq, err = fields.nonzero(1); err != nil {
		return root, err
	}
	if root.Format, err = fields.nonzeroU32(2); err != nil {
		return root, err
	}
	if root.PageSize, err = fields.nonzeroU32(3); err != nil {
		return root, err
	}
	body, err := fields.nonempty(4)
	if err != nil {
		return root, err
	}
	if root.Block, err = DecodeBlockMeta(body); err != nil {
		return root, err
	}
	if body, err = fields.nonempty(5); err != nil {
		return root, err
	}
	items := Reader{Bytes: body}
	for !items.IsEmpty() {
		item, err := items.LenPrefixed()
		if err != nil {
			return root, err
		}
		versions, err := DecodeVersionRange(item)
		if err != nil {
			return root, err
		}
		root.Versions = append(root.Versions, versions)
	}
	if body, err = fields.nonempty(6); err != nil {
		return root, err
	}
	items = Reader{Bytes: body}
	for !items.IsEmpty() {
		item, err := items.LenPrefixed()
		if err != nil {
			return root, err
		}
		series, err := DecodeSeries(item)
		if err != nil {
			return root, err
		}
		root.Series = append(root.Series, series)
	}
	body, present, err := fields.LenField(7)
	if err != nil {
		return root, err
	}
	if present {
		written, err := DecodeWrittenPages(body)
		if err != nil {
			return root, err
		}
		root.Written = &written
	}
	return root, fields.Finish()
}

type PrunedCount struct {
	Entities uint64
	Versions uint64
}

func (p *PrunedCount) AppendTo(out []byte) []byte {
	if p.Entities != 0 {
		out = PutVarintField(out, 1, p.Entities)
	}
	if p.Versions != 0 {
		out = PutVarintField(out, 2, p.Versions)
	}
	return out
}

func DecodePrunedCount(encoded []byte) (pruned PrunedCount, err error) {
	fields := Reader{Bytes: encoded}
	if pruned.Entities, err = fields.nonzero(1); err != nil {
		return pruned, err
	}
	if pruned.Versions, err = fields.nonzero(2); err != nil {
		return pruned, err
	}
	return pruned, fields.Finish()
}

// GroupHash is nil while the series holds no element, and NextEntityID is 0
// while no entity of the type took an id.
type SeriesHead struct {
	GroupHash    []byte
	Elements     uint64
	NextEntityID uint64
	Pruned       PrunedCount
}

func (h *SeriesHead) AppendTo(out []byte) []byte {
	if h.GroupHash != nil {
		out = PutLenField(out, 1, h.GroupHash)
	}
	if h.Elements != 0 {
		out = PutVarintField(out, 2, h.Elements)
	}
	if h.NextEntityID != 0 {
		out = PutVarintField(out, 3, h.NextEntityID)
	}
	if body := h.Pruned.AppendTo(nil); len(body) != 0 {
		out = PutLenField(out, 4, body)
	}
	return out
}

func DecodeSeriesHead(encoded []byte) (head SeriesHead, err error) {
	fields := Reader{Bytes: encoded}
	hash, present, err := fields.LenField(1)
	if err != nil {
		return head, err
	}
	if present {
		head.GroupHash = bytes.Clone(hash)
	}
	if head.Elements, err = fields.nonzero(2); err != nil {
		return head, err
	}
	if head.NextEntityID, err = fields.nonzero(3); err != nil {
		return head, err
	}
	body, err := fields.nonempty(4)
	if err != nil {
		return head, err
	}
	if head.Pruned, err = DecodePrunedCount(body); err != nil {
		return head, err
	}
	return head, fields.Finish()
}

type SeriesRoot struct {
	Head  SeriesHead
	Chunk *ChunkRoot
}

func (r *SeriesRoot) AppendTo(out []byte) []byte {
	if body := r.Head.AppendTo(nil); len(body) != 0 {
		out = PutLenField(out, 1, body)
	}
	if r.Chunk != nil {
		out = PutLenField(out, 2, r.Chunk.AppendTo(nil))
	}
	return out
}

func DecodeSeriesRoot(encoded []byte) (root SeriesRoot, err error) {
	fields := Reader{Bytes: encoded}
	body, err := fields.nonempty(1)
	if err != nil {
		return root, err
	}
	if root.Head, err = DecodeSeriesHead(body); err != nil {
		return root, err
	}
	body, present, err := fields.LenField(2)
	if err != nil {
		return root, err
	}
	if present {
		chunk, err := DecodeChunkRoot(body)
		if err != nil {
			return root, err
		}
		root.Chunk = &chunk
	}
	return root, fields.Finish()
}

type ChunkScheme uint32

const WriteOrdered ChunkScheme = 1

// Data, SchemeFacts and Range are nil where the root does not state them.
type ChunkRoot struct {
	Scheme       ChunkScheme
	Elements     uint32
	ByteLength   uint64
	Data         []byte
	DataExtPages []uint32
	SchemeFacts  []byte
	Range        []byte
	Children     []uint32
}

func (r *ChunkRoot) AppendTo(out []byte) []byte {
	out = PutVarintField(out, 1, uint64(r.Scheme))
	if r.Elements != 0 {
		out = PutVarintField(out, 2, uint64(r.Elements))
	}
	if r.ByteLength != 0 {
		out = PutVarintField(out, 3, r.ByteLength)
	}
	if r.Data != nil {
		out = PutLenField(out, 4, r.Data)
	}
	out = putU32List(out, 5, r.DataExtPages)
	if r.SchemeFacts != nil {
		out = PutLenField(out, 6, r.SchemeFacts)
	}
	if r.Range != nil {
		out = PutLenField(out, 7, r.Range)
	}
	return putU32List(out, 8, r.Children)
}

func (r *ChunkRoot) Clone() ChunkRoot {
	clone := *r
	clone.Data = bytes.Clone(r.Data)
	clone.DataExtPages = append([]uint32(nil), r.DataExtPages...)
	clone.SchemeFacts = bytes.Clone(r.SchemeFacts)
	clone.Range = bytes.Clone(r.Range)
	clone.Children = append([]uint32(nil), r.Children...)
	return clone
}

func DecodeChunkRoot(encoded []byte) (root ChunkRoot, err error) {
	fields := Reader{Bytes: encoded}
	scheme, present, err := fields.VarintField(1)
	if err != nil {
		return root, err
	}
	if !present || scheme != uint64(WriteOrdered) {
		return root, ErrMalformed
	}
	root.Scheme = ChunkScheme(scheme)
	if root.Elements, err = fields.nonzeroU32(2); err != nil {
		return root, err
	}
	if root.ByteLength, err = fields.nonzero(3); err != nil {
		return root, err
	}
	optional := func(tag uint32) ([]byte, error) {
		body, present, err := fields.LenField(tag)
		if err != nil || !present {
			return nil, err
		}
		return bytes.Clone(body), nil
	}
	if root.Data, err = optional(4); err != nil {
		return root, err
	}
	packed, err := fields.nonempty(5)
	if err != nil {
		return root, err
	}
	if root.DataExtPages, err = u32List(packed); err != nil {
		return root, err
	}
	if root.SchemeFacts, err = optional(6); err != nil {
		return root, err
	}
	if root.Range, err = optional(7); err != nil {
		return root, err
	}
	if packed, err = fields.nonempty(8); err != nil {
		return root, err
	}
	if root.Children, err = u32List(packed); err != nil {
		return root, err
	}
	return root, fields.Finish()
}

type ElementKey struct {
	EntityID uint64
	Version  uint32
}

// Value is nil in a version that deleted its entity.
type Element struct {
	Key      ElementKey
	WriteSeq uint64
	Metadata []byte
	Value    []byte
}

func (e *Element) AppendTo(out []byte) []byte {
	var key [20]byte
	body := key[:0]
	if e.Key.EntityID != 0 {
		body = PutVarintField(body, 1, e.Key.EntityID)
	}
	if e.Key.Version != 0 {
		body = PutVarintField(body, 2, uint64(e.Key.Version))
	}
	if len(body) != 0 {
		out = PutLenField(out, 1, body)
	}
	if e.WriteSeq != 0 {
		out = PutVarintField(out, 2, e.WriteSeq)
	}
	if len(e.Metadata) != 0 {
		out = PutLenField(out, 3, e.Metadata)
	}
	if e.Value != nil {
		out = PutLenField(out, 4, e.Value)
	}
	return out
}

func (e *Element) Equal(other *Element) bool {
	return e.Key == other.Key && e.WriteSeq == other.WriteSeq &&
		bytes.Equal(e.Metadata, other.Metadata) &&
		(e.Value == nil) == (other.Value == nil) && bytes.Equal(e.Value, other.Value)
}

func DecodeElement(encoded []byte) (element Element, err error) {
	fields := Reader{Bytes: encoded}
	body, err := fields.nonempty(1)
	if err != nil {
		return element, err
	}
	key := Reader{Bytes: body}
	if element.Key.EntityID, err = key.nonzero(1); err != nil {
		return element, err
	}
	if element.Key.Version, err = key.nonzeroU32(2); err != nil {
		return element, err
	}
	if err = key.Finish(); err != nil {
		return element, err
	}
	if element.WriteSeq, err = fields.nonzero(2); err != nil {
		return element, err
	}
	if body, err = fields.nonempty(3); err != nil {
		return element, err
	}
	element.Metadata = bytes.Clone(body)
	body, present, err := fields.LenField(4)
	if err != nil {
		return element, err
	}
	if present {
		element.Value = bytes.Clone(body)
	}
	return element, fields.Finish()
}

type WriteOrderedFacts struct {
	FirstWriteSeqs  []uint64
	DataRecordStart uint32
	DeadBytes       uint64
}

func (f *WriteOrderedFacts) AppendTo(out []byte) []byte {
	if len(f.FirstWriteSeqs) != 0 {
		var list []byte
		for _, item := range f.FirstWriteSeqs {
			list = PutVarint(list, item)
		}
		out = PutLenField(out, 1, list)
	}
	if f.DataRecordStart != 0 {
		out = PutVarintField(out, 2, uint64(f.DataRecordStart))
	}
	if f.DeadBytes != 0 {
		out = PutVarintField(out, 3, f.DeadBytes)
	}
	return out
}

func DecodeWriteOrderedFacts(encoded []byte) (facts WriteOrderedFacts, err error) {
	fields := Reader{Bytes: encoded}
	packed, err := fields.nonempty(1)
	if err != nil {
		return facts, err
	}
	items := Reader{Bytes: packed}
	for !items.IsEmpty() {
		item, err := items.Varint()
		if err != nil {
			return facts, err
		}
		facts.FirstWriteSeqs = append(facts.FirstWriteSeqs, item)
	}
	if facts.DataRecordStart, err = fields.nonzeroU32(2); err != nil {
		return facts, err
	}
	if facts.DeadBytes, err = fields.nonzero(3); err != nil {
		return facts, err
	}
	return facts, fields.Finish()
}

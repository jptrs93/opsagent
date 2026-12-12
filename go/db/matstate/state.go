package matstate

import (
	"math"
	"os"
	"slices"

	"github.com/jptrs93/opsagent/go/datamodel"
)

type MatState struct {
	File           PageFile
	Slot           Slot
	Root           datamodel.Root
	Series         map[uint32]*SeriesTree
	Index          Index
	Free           FreePages
	Queries        []QueryMark
	DurableRootSeq uint64
	Unsynced       datamodel.WrittenPages
}

type QueryMark struct {
	EntityType uint32
	RootSeq    uint64
}

const format = 1

func Create(path string, pageSize uint32) (*MatState, error) {
	file, err := os.OpenFile(path, os.O_RDWR|os.O_CREATE|os.O_EXCL, 0o644)
	if err != nil {
		return nil, ioError(err)
	}
	if err := file.Truncate(2 * int64(pageSize)); err != nil {
		file.Close()
		return nil, ioError(err)
	}
	root := datamodel.Root{RootSeq: 1, Format: format, PageSize: pageSize}
	page, fits := encodeSlot(&root, pageSize)
	if !fits {
		panic("a first root that fits its slot")
	}
	if err := writeAtPage(file, pageSize, SlotA.Page(), page); err != nil {
		file.Close()
		return nil, err
	}
	if err := syncData(file); err != nil {
		file.Close()
		return nil, ioError(err)
	}
	return &MatState{
		File:           PageFile{File: file, PageSize: pageSize, PageCount: 2},
		Slot:           SlotA,
		Root:           root,
		Series:         make(map[uint32]*SeriesTree),
		Free:           newFreePages(2),
		DurableRootSeq: 1,
	}, nil
}

func Open(path string, pageSize uint32) (*MatState, error) {
	file, err := openPageFile(path, pageSize)
	if err != nil {
		return nil, ioError(err)
	}
	state, err := open(file)
	if err != nil {
		file.File.Close()
		return nil, err
	}
	return state, nil
}

func open(file PageFile) (*MatState, error) {
	var slots [2]slotRead
	for _, slot := range []Slot{SlotA, SlotB} {
		page, err := file.ReadPage(slot.Page())
		if err != nil {
			return nil, err
		}
		slots[slot].root, slots[slot].reason = decodeSlot(page)
	}
	slot, root, err := chooseRoot(slots[SlotA], slots[SlotB], func(root *datamodel.Root) (bool, error) {
		return writtenPagesHold(&file, root)
	})
	if err != nil {
		return nil, err
	}
	if root.PageSize != file.PageSize {
		return nil, &PageSizeMismatch{OpenedWith: file.PageSize, RootStates: root.PageSize}
	}
	free := newFreePages(file.PageCount)
	series, err := loadAll(&file, root.Series, &free)
	if err != nil {
		return nil, err
	}
	index, err := loadIndex(&file, series)
	if err != nil {
		return nil, err
	}
	return &MatState{
		File:           file,
		Slot:           slot,
		DurableRootSeq: root.RootSeq,
		Root:           root,
		Series:         series,
		Index:          index,
		Free:           free,
	}, nil
}

func (s *MatState) Close() error {
	return s.File.File.Close()
}

func (s *MatState) Sync() error {
	rootSeq := s.Root.RootSeq
	if rootSeq <= s.DurableRootSeq {
		panic("a sync has a commit")
	}
	pageSize := s.File.PageSize
	root := s.Root
	root.Written = &datamodel.WrittenPages{Pages: s.Unsynced.Pages, Checksum: s.Unsynced.Checksum}
	page, fits := encodeSlot(&root, pageSize)
	if !fits {
		if err := syncData(s.File.File); err != nil {
			return ioError(err)
		}
		root.Written = nil
		if page, fits = encodeSlot(&root, pageSize); !fits {
			panic("a root that fits its slot")
		}
	}
	// After a sync that failed the state is opened again. The file can hold
	// either root, and a page that was not written to the device can read as
	// what it held before.
	slot := s.Slot.Other()
	if err := writeAtPage(s.File.File, pageSize, slot.Page(), page); err != nil {
		return err
	}
	if err := syncData(s.File.File); err != nil {
		return ioError(err)
	}
	s.Slot = slot
	s.Root = root
	s.DurableRootSeq = rootSeq
	s.Unsynced = datamodel.WrittenPages{}
	for entityType, series := range s.Series {
		oldestReader, querying := oldestQuery(s.Queries, entityType)
		if !querying {
			oldestReader = rootSeq
		}
		series.freeOrphans(oldestReader, &s.Free)
	}
	return nil
}

func (s *MatState) InitQuery(
	entityType uint32,
	choose func(roots []*datamodel.ChunkRoot) []*datamodel.ChunkRoot,
) ([]ChunkReader, QueryMark) {
	var roots []*datamodel.ChunkRoot
	if series, held := s.Series[entityType]; held {
		roots = series.ChunkRoots()
	}
	if choose != nil {
		roots = choose(roots)
	}
	readers := make([]ChunkReader, len(roots))
	for at, root := range roots {
		readers[at] = ChunkReader{Root: *root, File: s.File.File, PageSize: s.File.PageSize}
	}
	mark := QueryMark{EntityType: entityType, RootSeq: s.Root.RootSeq}
	s.Queries = append(s.Queries, mark)
	return readers, mark
}

func (s *MatState) FinishQuery(mark QueryMark) {
	at := slices.Index(s.Queries, mark)
	if at < 0 {
		panic("a running query")
	}
	s.Queries[at] = s.Queries[len(s.Queries)-1]
	s.Queries = s.Queries[:len(s.Queries)-1]
	oldestReader := s.DurableRootSeq
	if oldest, querying := oldestQuery(s.Queries, mark.EntityType); querying {
		oldestReader = min(oldest, s.DurableRootSeq)
	}
	if series, held := s.Series[mark.EntityType]; held {
		series.freeOrphans(oldestReader, &s.Free)
	}
}

func (s *MatState) WrittenOf(entityType uint32, entityID uint64, firstVersion uint32, lastVersion uint32) []IndexEntry {
	return s.Index.writtenOf(entityType, entityID, firstVersion, lastVersion)
}

func (s *MatState) WrittenOfEntity(entityType uint32, entityID uint64) []IndexEntry {
	return s.Index.writtenOf(entityType, entityID, 1, math.MaxUint32)
}

func (s *MatState) Get(entityType uint32, key datamodel.ElementKey) (datamodel.Element, bool, error) {
	written := s.WrittenOf(entityType, key.EntityID, key.Version, key.Version)
	if len(written) == 0 {
		return datamodel.Element{}, false, nil
	}
	writeSeq := written[len(written)-1].WriteSeq
	roots := s.Series[entityType].ChunkRoots()
	for at := len(roots) - 1; at >= 0; at-- {
		first, last := WriteSeqRange(roots[at])
		if writeSeq < first || writeSeq > last {
			continue
		}
		elements, err := readWrittenIn(roots[at], s.File.File, s.File.PageSize, writeSeq, writeSeq)
		if err != nil {
			return datamodel.Element{}, false, err
		}
		for found := len(elements) - 1; found >= 0; found-- {
			if elements[found].Key == key {
				return elements[found], true, nil
			}
		}
	}
	panic("the index states an element that no chunk holds")
}

func oldestQuery(queries []QueryMark, entityType uint32) (uint64, bool) {
	oldest, querying := uint64(0), false
	for _, query := range queries {
		if query.EntityType == entityType && (!querying || query.RootSeq < oldest) {
			oldest, querying = query.RootSeq, true
		}
	}
	return oldest, querying
}

func writtenPagesHold(file *PageFile, root *datamodel.Root) (bool, error) {
	if root.Written == nil {
		return true, nil
	}
	var checksum uint64
	for _, page := range root.Written.Pages {
		if page >= file.PageCount {
			return false, nil
		}
		bytes, err := file.ReadPage(page)
		if err != nil {
			return false, err
		}
		checksum = extendChecksum(checksum, bytes)
	}
	return checksum == root.Written.Checksum, nil
}

type slotRead struct {
	root   datamodel.Root
	reason CorruptReason
}

func chooseRoot(
	slotA slotRead,
	slotB slotRead,
	writtenPagesHold func(root *datamodel.Root) (bool, error),
) (Slot, datamodel.Root, error) {
	valid := func(slot *slotRead) bool { return slot.reason == notCorrupt }
	newest := &slotA
	if valid(&slotB) && (!valid(&slotA) || slotB.root.RootSeq > slotA.root.RootSeq) {
		newest = &slotB
	}
	if valid(newest) {
		hold, err := writtenPagesHold(&newest.root)
		if err != nil {
			return 0, datamodel.Root{}, err
		}
		if !hold {
			newest.reason = WrittenPages
		}
	}
	switch {
	case valid(&slotA) && valid(&slotB) && slotB.root.RootSeq > slotA.root.RootSeq:
		return SlotB, slotB.root, nil
	case valid(&slotA):
		return SlotA, slotA.root, nil
	case valid(&slotB):
		return SlotB, slotB.root, nil
	}
	return 0, datamodel.Root{}, &NoValidRoot{SlotA: slotA.reason, SlotB: slotB.reason}
}

package matstate

import (
	"bytes"
	"math"
	"slices"
	"sort"

	"github.com/jptrs93/opsagent/go/datamodel"
)

const pagesOfAFullChunk = 32

// A Write that is not committed is ended with Abort, which gives its pages
// back. Abort after Commit does nothing, so a caller can defer it.
type Write struct {
	State         *MatState
	taken         []uint32
	takenChecksum uint64
	changes       []*stagedSeries
	indexChanges  []indexChange
}

type stagedSeries struct {
	entityType uint32
	series     *SeriesTree
	orphans    []uint32
	added      bool
}

type indexChange struct {
	entry IndexEntry
	held  bool
}

func (s *MatState) BeginWrite() *Write {
	return &Write{State: s, takenChecksum: s.Unsynced.Checksum}
}

func (w *Write) Add(entityType uint32, elements []datamodel.Element) error {
	if len(elements) == 0 {
		panic("an add holds an element")
	}
	if staged := w.staged(entityType); staged != nil && staged.added {
		panic("a write adds to a series once")
	}
	inOrder := slices.IsSortedFunc(elements, func(a, b datamodel.Element) int {
		if a.WriteSeq < b.WriteSeq {
			return -1
		}
		if a.WriteSeq > b.WriteSeq {
			return 1
		}
		return 0
	})
	if !inOrder {
		panic("an add is in the order of the write sequences")
	}
	firstSeq := elements[0].WriteSeq
	lastSeq := elements[len(elements)-1].WriteSeq
	pageSize := w.State.File.PageSize
	var oldTop *Chunk
	head := datamodel.SeriesHead{}
	if old := w.current(entityType); old != nil {
		oldTop = old.Top
		head = old.Head
	}

	nextID := uint64(0)
	for at := range elements {
		nextID = max(nextID, elements[at].Key.EntityID+1)
	}
	head.Elements += uint64(len(elements))
	head.GroupHash = ExtendGroupHash(head.GroupHash, elements)
	head.NextEntityID = max(head.NextEntityID, nextID)

	var added []byte
	for at := range elements {
		added = appendRecord(added, &elements[at])
	}
	fullChunk := uint64(pagesOfAFullChunk) * uint64(pageSize)
	var orphans []uint32
	var children []*Chunk
	if oldTop != nil {
		children = slices.Clone(oldTop.Children)
	}
	var top datamodel.ChunkRoot
	if oldTop != nil && oldTop.Root.ByteLength < fullChunk {
		top = oldTop.Root.Clone()
		chunkFirstSeq, chunkLastSeq := WriteSeqRange(&top)
		if chunkLastSeq > firstSeq {
			panic("an add follows the elements of its series")
		}
		top.Elements += uint32(len(elements))
		top.Range = rangeOfSeqs(chunkFirstSeq, lastSeq)
		if err := w.place(&top, added, &head, &orphans); err != nil {
			return err
		}
	} else {
		if oldTop != nil {
			if _, chunkLastSeq := WriteSeqRange(&oldTop.Root); chunkLastSeq > firstSeq {
				panic("an add follows the elements of its series")
			}
			moved := oldTop.Root.Clone()
			moved.Children = nil
			child, err := w.writeChild(moved)
			if err != nil {
				return err
			}
			children = append(children, child)
		}
		top = datamodel.ChunkRoot{
			Scheme:     datamodel.WriteOrdered,
			Elements:   uint32(len(elements)),
			ByteLength: uint64(len(added)),
			Data:       added,
			Range:      rangeOfSeqs(firstSeq, lastSeq),
			Children:   pagesOf(children),
		}
		if err := w.place(&top, nil, &head, &orphans); err != nil {
			return err
		}
	}

	root := datamodel.SeriesRoot{Head: head, Chunk: &top}
	page, err := w.writeRoot(encodeSeriesRoot(&root, pageSize))
	if err != nil {
		return err
	}
	series := &SeriesTree{
		Page: page,
		Head: head,
		Top:  &Chunk{Page: page, Root: top, Children: children},
	}
	w.stage(entityType, series, orphans, true)
	for at := range elements {
		w.index(indexEntryOf(entityType, &elements[at]), true)
	}
	return nil
}

func (w *Write) PruneVersion(entityType uint32, key datamodel.ElementKey) error {
	return w.prune(entityType, key.EntityID, key.Version, key.Version, 0)
}

func (w *Write) PruneEntity(entityType uint32, entityID uint64) error {
	return w.prune(entityType, entityID, 1, math.MaxUint32, 1)
}

func (w *Write) prune(entityType uint32, entityID uint64, firstVersion uint32, lastVersion uint32, entities uint64) error {
	targets := w.State.WrittenOf(entityType, entityID, firstVersion, lastVersion)
	if len(targets) == 0 {
		panic("a prune of an element that its series holds")
	}
	series := w.current(entityType)
	if series == nil || series.Top == nil {
		panic("the chunks of an element")
	}
	head := series.Head
	top := series.Top
	var orphans []uint32
	var pruned []datamodel.Element

	var children []*Chunk
	for _, child := range top.Children {
		root, blanked, err := w.blank(&child.Root, targets, &pruned, &orphans)
		if err != nil {
			return err
		}
		switch blanked {
		case untouched:
			children = append(children, child)
		case blankedInPart:
			orphans = append(orphans, child.Page)
			written, err := w.writeChild(root)
			if err != nil {
				return err
			}
			children = append(children, written)
		case blankedWhole:
			orphans = append(orphans, child.Page)
			orphans = append(orphans, child.Root.DataExtPages...)
		}
	}
	root, blanked, err := w.blank(&top.Root, targets, &pruned, &orphans)
	if err != nil {
		return err
	}
	if blanked == untouched {
		root = top.Root.Clone()
	}
	chunk := &root
	if blanked == blankedWhole {
		orphans = append(orphans, top.Root.DataExtPages...)
		chunk = nil
		if len(children) > 0 {
			newest := children[len(children)-1]
			children = children[:len(children)-1]
			orphans = append(orphans, newest.Page)
			root = newest.Root.Clone()
			chunk = &root
		}
	}
	found := make(map[IndexEntry]struct{}, len(pruned))
	for at := range pruned {
		found[indexEntryOf(entityType, &pruned[at])] = struct{}{}
	}
	if len(found) != len(targets) {
		panic("the index states where an element is")
	}

	head.Elements -= uint64(len(pruned))
	if head.GroupHash == nil {
		panic("the hash of an element")
	}
	hash := ReduceGroupHash(head.GroupHash, pruned)
	if head.Elements > 0 {
		head.GroupHash = hash
	} else {
		if !bytes.Equal(hash, make([]byte, 32)) {
			panic("the hash of no element")
		}
		head.GroupHash = nil
	}
	versions := 1
	for at := 1; at < len(targets); at++ {
		if targets[at].Version != targets[at-1].Version {
			versions++
		}
	}
	head.Pruned.Entities += entities
	head.Pruned.Versions += uint64(versions)

	if chunk != nil {
		chunk.Children = pagesOf(children)
		if err := w.place(chunk, nil, &head, &orphans); err != nil {
			return err
		}
	}
	seriesRoot := datamodel.SeriesRoot{Head: head, Chunk: chunk}
	page, err := w.writeRoot(encodeSeriesRoot(&seriesRoot, w.State.File.PageSize))
	if err != nil {
		return err
	}
	pruning := &SeriesTree{Page: page, Head: head}
	if chunk != nil {
		pruning.Top = &Chunk{Page: page, Root: *chunk, Children: children}
	}
	w.stage(entityType, pruning, orphans, false)
	for _, target := range targets {
		w.index(target, false)
	}
	return nil
}

type blanked uint8

const (
	untouched blanked = iota
	blankedInPart
	blankedWhole
)

type deadRecordAt struct {
	at     int
	bodyAt int
	body   []byte
}

func (w *Write) blank(
	old *datamodel.ChunkRoot,
	targets []IndexEntry,
	pruned *[]datamodel.Element,
	orphans *[]uint32,
) (datamodel.ChunkRoot, blanked, error) {
	first, last := WriteSeqRange(old)
	var writeSeqs []uint64
	for _, target := range targets {
		if first <= target.WriteSeq && target.WriteSeq <= last {
			writeSeqs = append(writeSeqs, target.WriteSeq)
		}
	}
	if len(writeSeqs) == 0 {
		return datamodel.ChunkRoot{}, untouched, nil
	}
	slices.Sort(writeSeqs)
	writeSeqs = slices.Compact(writeSeqs)
	entityID := targets[0].EntityID
	file := &w.State.File
	parts := newParts(old, file.File, file.PageSize)
	var dead []deadRecordAt
	for _, writeSeq := range writeSeqs {
		records, err := recordsWrittenIn(parts, writeSeq, writeSeq)
		if err != nil {
			return datamodel.ChunkRoot{}, untouched, err
		}
		for at := range records {
			record := &records[at]
			if !record.live || record.element.Key.EntityID != entityID {
				continue
			}
			of := written{record.element.Key.Version, record.element.WriteSeq}
			_, is := slices.BinarySearchFunc(targets, of, func(target IndexEntry, of written) int {
				return compareWritten(written{target.Version, target.WriteSeq}, of)
			})
			if is {
				body := deadRecord(writeSeq, record.bodyBytes)
				dead = append(dead, deadRecordAt{at: record.at, bodyAt: record.bodyAt, body: body})
				*pruned = append(*pruned, record.element)
			}
		}
	}
	if len(dead) == 0 {
		return datamodel.ChunkRoot{}, untouched, nil
	}
	if len(dead) == int(old.Elements) {
		return datamodel.ChunkRoot{}, blankedWhole, nil
	}

	inAPage, inPages := parts.inAPage, parts.inPages
	root := old.Clone()
	var writtenAgain []int
	deadBytes := 0
	for _, record := range dead {
		body := record.body
		deadBytes += record.bodyAt - record.at + len(body)
		for blanked := 0; blanked < len(body); {
			from := record.bodyAt + blanked
			if from >= inPages {
				copy(root.Data[from-inPages:], body[blanked:])
				break
			}
			number := from / inAPage
			endOfPage := min((number+1)*inAPage, inPages)
			count := min(record.bodyAt+len(body), endOfPage) - from
			page := parts.read[number]
			if page == nil {
				panic("the page of a record read")
			}
			inPage := dataHeader + from%inAPage
			copy(page.page[inPage:inPage+count], body[blanked:blanked+count])
			writtenAgain = append(writtenAgain, number)
			blanked += count
		}
	}
	slices.Sort(writtenAgain)
	for _, number := range slices.Compact(writtenAgain) {
		taken, err := w.takePages(1)
		if err != nil {
			return datamodel.ChunkRoot{}, untouched, err
		}
		if err := w.writePage(taken[0], withChecksum(parts.read[number].page)); err != nil {
			return datamodel.ChunkRoot{}, untouched, err
		}
		*orphans = append(*orphans, root.DataExtPages[number])
		root.DataExtPages[number] = taken[0]
	}
	root.Elements -= uint32(len(dead))
	facts := factsOf(&root)
	facts.DeadBytes += uint64(deadBytes)
	setFacts(&root, &facts)
	return root, blankedInPart, nil
}

func (w *Write) staged(entityType uint32) *stagedSeries {
	for _, staged := range w.changes {
		if staged.entityType == entityType {
			return staged
		}
	}
	return nil
}

func (w *Write) current(entityType uint32) *SeriesTree {
	if staged := w.staged(entityType); staged != nil {
		return staged.series
	}
	return w.State.Series[entityType]
}

func (w *Write) stage(entityType uint32, series *SeriesTree, orphans []uint32, added bool) {
	if staged := w.staged(entityType); staged != nil {
		staged.orphans = append(staged.orphans, staged.series.Page)
		staged.orphans = append(staged.orphans, orphans...)
		staged.series = series
		staged.added = staged.added || added
		return
	}
	if replaced, held := w.State.Series[entityType]; held {
		orphans = append(orphans, replaced.Page)
	}
	w.changes = append(w.changes, &stagedSeries{
		entityType: entityType,
		series:     series,
		orphans:    orphans,
		added:      added,
	})
}

func (w *Write) index(entry IndexEntry, held bool) {
	changed := false
	if held {
		changed = w.State.Index.insert(entry)
	} else {
		changed = w.State.Index.remove(entry)
	}
	if changed {
		w.indexChanges = append(w.indexChanges, indexChange{entry: entry, held: held})
	}
}

func (w *Write) Commit(block datamodel.BlockMeta) uint64 {
	state := w.State
	root := &state.Root
	root.RootSeq++
	root.Block = block
	root.Written = nil
	rootSeq := root.RootSeq
	state.Unsynced.Pages = append(state.Unsynced.Pages, w.taken...)
	state.Unsynced.Checksum = w.takenChecksum
	w.taken = nil
	w.indexChanges = nil
	for _, staged := range w.changes {
		stated := datamodel.Series{EntityType: staged.entityType, Table: staged.series.Page}
		at, found := sort.Find(len(root.Series), func(at int) int {
			if staged.entityType < root.Series[at].EntityType {
				return -1
			}
			if staged.entityType > root.Series[at].EntityType {
				return 1
			}
			return 0
		})
		if found {
			root.Series[at] = stated
		} else {
			root.Series = slices.Insert(root.Series, at, stated)
		}
		series := staged.series
		if old, held := state.Series[staged.entityType]; held {
			series.Orphans = old.Orphans
		}
		if len(staged.orphans) > 0 {
			series.Orphans = append(series.Orphans, Orphans{RootSeq: rootSeq, Pages: staged.orphans})
		}
		state.Series[staged.entityType] = series
	}
	w.changes = nil
	return rootSeq
}

func (w *Write) Abort() {
	w.State.Free.Free(w.taken)
	w.taken = nil
	for at := len(w.indexChanges) - 1; at >= 0; at-- {
		change := w.indexChanges[at]
		if change.held {
			w.State.Index.remove(change.entry)
		} else {
			w.State.Index.insert(change.entry)
		}
	}
	w.indexChanges = nil
	w.changes = nil
}

func (w *Write) place(root *datamodel.ChunkRoot, appended []byte, head *datamodel.SeriesHead, orphans *[]uint32) error {
	pageSize := w.State.File.PageSize
	pageBytes := int(pageSize)
	inAPage := pageBytes - dataHeader
	tail := root.Data
	root.Data = nil
	inLastPage := (int(root.ByteLength) - len(tail)) % inAPage
	tail = append(tail, appended...)
	root.ByteLength += uint64(len(appended))
	if len(tail) <= room(root, head, pageSize) {
		if len(tail) > 0 {
			root.Data = tail
		}
		return nil
	}

	facts := factsOf(root)
	firstRecord := int(facts.DataRecordStart)
	if inLastPage > 0 {
		if len(root.DataExtPages) == 0 {
			panic("a data page filled in part")
		}
		if len(facts.FirstWriteSeqs) == 0 {
			panic("the facts of a data page")
		}
		last := root.DataExtPages[len(root.DataExtPages)-1]
		root.DataExtPages = root.DataExtPages[:len(root.DataExtPages)-1]
		facts.FirstWriteSeqs = facts.FirstWriteSeqs[:len(facts.FirstWriteSeqs)-1]
		*orphans = append(*orphans, last)
		page, err := w.State.File.ReadPage(last)
		if err != nil {
			return err
		}
		recordStart, held, reason := dataOfPage(page)
		if reason != notCorrupt {
			return &Corrupt{Page: last, Reason: reason}
		}
		if recordStart == pageBytes {
			firstRecord += inLastPage
		} else {
			firstRecord = recordStart - dataHeader
		}
		joined := make([]byte, 0, inLastPage+len(tail))
		joined = append(joined, held[:inLastPage]...)
		tail = append(joined, tail...)
	}
	starts := recordStarts(tail, firstRecord)
	writeSeqAt := func(start int) uint64 { return writeSeqOfRecord(tail[start:]) }
	factsOfPage := func(from int, to int) (int, uint64) {
		at := sort.SearchInts(starts, from)
		if at < len(starts) && starts[at] < to {
			return dataHeader + starts[at] - from, writeSeqAt(starts[at])
		}
		return pageBytes, writeSeqAt(starts[at-1])
	}

	full := len(tail) / inAPage * inAPage
	pages, err := w.takePages(full / inAPage)
	if err != nil {
		return err
	}
	for number, page := range pages {
		from, to := number*inAPage, (number+1)*inAPage
		recordStart, writeSeq := factsOfPage(from, to)
		if err := w.writePage(page, dataPage(recordStart, tail[from:to], pageSize)); err != nil {
			return err
		}
		root.DataExtPages = append(root.DataExtPages, page)
		facts.FirstWriteSeqs = append(facts.FirstWriteSeqs, writeSeq)
	}
	rest := tail[full:]
	recordStart := len(rest)
	if at := sort.SearchInts(starts, full); at < len(starts) {
		recordStart = starts[at] - full
	}
	facts.DataRecordStart = uint32(recordStart)
	setFacts(root, &facts)
	if len(rest) <= room(root, head, pageSize) {
		if len(rest) > 0 {
			root.Data = bytes.Clone(rest)
		}
		return nil
	}
	recordStart, writeSeq := factsOfPage(full, len(tail))
	page, err := w.takePages(1)
	if err != nil {
		return err
	}
	if err := w.writePage(page[0], dataPage(recordStart, rest, pageSize)); err != nil {
		return err
	}
	root.DataExtPages = append(root.DataExtPages, page[0])
	facts.FirstWriteSeqs = append(facts.FirstWriteSeqs, writeSeq)
	facts.DataRecordStart = 0
	setFacts(root, &facts)
	return nil
}

func (w *Write) writeChild(root datamodel.ChunkRoot) (*Chunk, error) {
	page, err := w.writeRoot(encodeChunkRoot(&root, w.State.File.PageSize))
	if err != nil {
		return nil, err
	}
	return &Chunk{Page: page, Root: root}, nil
}

func (w *Write) writeRoot(bytes []byte) (uint32, error) {
	page, err := w.takePages(1)
	if err != nil {
		return 0, err
	}
	return page[0], w.writePage(page[0], bytes)
}

func (w *Write) writePage(page uint32, bytes []byte) error {
	file := &w.State.File
	w.takenChecksum = extendChecksum(w.takenChecksum, bytes)
	return writeAtPage(file.File, file.PageSize, page, bytes)
}

func (w *Write) takePages(pages int) ([]uint32, error) {
	state := w.State
	if short := uint32(pages) - min(uint32(pages), state.Free.FreeCount); short > 0 {
		pageCount := state.File.PageCount + short
		if err := state.File.File.Truncate(int64(pageCount) * int64(state.File.PageSize)); err != nil {
			return nil, ioError(err)
		}
		state.File.PageCount = pageCount
		state.Free.Grow(short)
	}
	taken := state.Free.Take(pages)
	w.taken = append(w.taken, taken...)
	return taken, nil
}

func room(root *datamodel.ChunkRoot, head *datamodel.SeriesHead, pageSize uint32) int {
	room, fits := dataCapacity(root, head, pageSize)
	if !fits {
		panic("not built: the roots of a series under one another when a root has no room")
	}
	return room
}

func pagesOf(chunks []*Chunk) []uint32 {
	var pages []uint32
	for _, chunk := range chunks {
		pages = append(pages, chunk.Page)
	}
	return pages
}

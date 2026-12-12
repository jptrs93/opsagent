package matstate

import (
	"bytes"
	"path/filepath"
	"reflect"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/go/datamodel"
)

const (
	testPage   = 4096
	inAPage    = testPage - dataHeader
	halfAChunk = pagesOfAFullChunk / 2 * testPage
)

func created(t *testing.T) (string, *MatState) {
	t.Helper()
	path := filepath.Join(t.TempDir(), "state.mat")
	state, err := Create(path, testPage)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { state.Close() })
	return path, state
}

func stateWithNoSeries(t *testing.T) *MatState {
	t.Helper()
	_, state := created(t)
	return state
}

func openedAgain(t *testing.T, path string) *MatState {
	t.Helper()
	state, err := Open(path, testPage)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { state.Close() })
	return state
}

func block(blockSeq uint64) datamodel.BlockMeta {
	return datamodel.BlockMeta{
		BlockSeq: blockSeq,
		Epoch:    1,
		Seal:     datamodel.BlockSeal{Signature: []byte{1}},
	}
}

func key(entityID uint64, version uint32) datamodel.ElementKey {
	return datamodel.ElementKey{EntityID: entityID, Version: version}
}

func versioned(entityID uint64, version uint32, writeSeq uint64, metadataBytes int) datamodel.Element {
	return datamodel.Element{
		Key:      key(entityID, version),
		WriteSeq: writeSeq,
		Metadata: bytes.Repeat([]byte{byte(writeSeq)}, metadataBytes),
	}
}

func sequenced(entityID uint64, writeSeq uint64, metadataBytes int) datamodel.Element {
	return versioned(entityID, 1, writeSeq, metadataBytes)
}

func encoded(elements []datamodel.Element) []byte {
	var blob []byte
	for at := range elements {
		blob = appendRecord(blob, &elements[at])
	}
	return blob
}

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func commit(t *testing.T, state *MatState, change func(write *Write) error) {
	t.Helper()
	meta := block(state.Root.RootSeq)
	write := state.BeginWrite()
	defer write.Abort()
	must(t, change(write))
	write.Commit(meta)
}

func add(t *testing.T, state *MatState, elements []datamodel.Element) {
	t.Helper()
	commit(t, state, func(write *Write) error { return write.Add(1, elements) })
	must(t, state.Sync())
}

func prune(t *testing.T, state *MatState, change func(write *Write) error) {
	t.Helper()
	commit(t, state, change)
	must(t, state.Sync())
}

func readers(state *MatState) []ChunkReader {
	readers, mark := state.InitQuery(1, nil)
	state.FinishQuery(mark)
	return readers
}

func held(t *testing.T, state *MatState) []datamodel.Element {
	t.Helper()
	var elements []datamodel.Element
	for _, reader := range readers(state) {
		read, err := reader.ReadElements()
		must(t, err)
		elements = append(elements, read...)
	}
	return elements
}

func same(a []datamodel.Element, b []datamodel.Element) bool {
	return slices.EqualFunc(a, b, func(a, b datamodel.Element) bool { return a.Equal(&b) })
}

func newestBlob(t *testing.T, state *MatState) []byte {
	t.Helper()
	all := readers(state)
	blob, err := all[len(all)-1].ReadBlob()
	must(t, err)
	return blob
}

func top(state *MatState) *Chunk {
	return state.Series[1].Top
}

func elementsOf(state *MatState) []uint32 {
	var elements []uint32
	for _, root := range state.Series[1].ChunkRoots() {
		elements = append(elements, root.Elements)
	}
	return elements
}

func pagesInUse(state *MatState) uint32 {
	return state.File.PageCount - state.Free.FreeCount
}

func entriesOf(index *Index) []IndexEntry {
	var entries []IndexEntry
	for ref, versions := range index.entities {
		for _, written := range versions {
			entries = append(entries, IndexEntry{ref.entityType, ref.entityID, written.version, written.writeSeq})
		}
	}
	slices.SortFunc(entries, compareEntries)
	if len(entries) != index.Len() {
		panic("the count of an index")
	}
	return entries
}

func compareEntries(a IndexEntry, b IndexEntry) int {
	switch {
	case a.EntityID != b.EntityID:
		return int(min(a.EntityID, b.EntityID+1)) - int(min(b.EntityID, a.EntityID+1))
	default:
		return compareWritten(written{a.Version, a.WriteSeq}, written{b.Version, b.WriteSeq})
	}
}

func indexOf(elements []datamodel.Element) []IndexEntry {
	var index Index
	for at := range elements {
		index.insert(indexEntryOf(1, &elements[at]))
	}
	return entriesOf(&index)
}

func statedFactsHold(t *testing.T, state *MatState) {
	t.Helper()
	for _, reader := range readers(state) {
		root := &reader.Root
		blob, err := reader.ReadBlob()
		must(t, err)
		starts := recordStarts(blob, 0)
		writeSeqAt := func(start int) uint64 { return writeSeqOfRecord(blob[start:]) }
		firstStartFrom := func(from int) (int, int, bool) {
			at, _ := slices.BinarySearch(starts, from)
			if at < len(starts) {
				return at, starts[at], true
			}
			return at, 0, false
		}
		facts := factsOf(root)
		inPages := len(blob) - len(root.Data)
		if len(facts.FirstWriteSeqs) != len(root.DataExtPages) {
			t.Fatalf("%d facts of %d pages", len(facts.FirstWriteSeqs), len(root.DataExtPages))
		}
		for number, page := range root.DataExtPages {
			from := number * inAPage
			to := min(from+inAPage, inPages)
			at, start, found := firstStartFrom(from)
			wantStart, wantSeq := testPage, uint64(0)
			if found && start < to {
				wantStart, wantSeq = dataHeader+start-from, writeSeqAt(start)
			} else {
				wantSeq = writeSeqAt(starts[at-1])
			}
			read, err := state.File.ReadPage(page)
			must(t, err)
			recordStart, _, reason := dataOfPage(read)
			if reason != notCorrupt || recordStart != wantStart || facts.FirstWriteSeqs[number] != wantSeq {
				t.Fatalf("data page %d states %d and %d, not %d and %d",
					number, recordStart, facts.FirstWriteSeqs[number], wantStart, wantSeq)
			}
		}
		inData := len(root.Data)
		if _, start, found := firstStartFrom(inPages); found {
			inData = start - inPages
		}
		if int(facts.DataRecordStart) != inData {
			t.Fatalf("the record start of the root is %d, not %d", facts.DataRecordStart, inData)
		}
		first, last := WriteSeqRange(root)
		if first != writeSeqAt(0) || last != writeSeqAt(starts[len(starts)-1]) {
			t.Fatalf("the range %d to %d", first, last)
		}
		elements, deadBytes := uint32(0), uint64(0)
		for at, start := range starts {
			end := len(blob)
			if at+1 < len(starts) {
				end = starts[at+1]
			}
			record := datamodel.Reader{Bytes: blob[start:]}
			if _, _, live := decodeRecord(lenPrefixed(&record, "a record")); live {
				elements++
			} else {
				deadBytes += uint64(end - start)
			}
		}
		if root.Elements != elements || facts.DeadBytes != deadBytes {
			t.Fatalf("%d elements and %d dead bytes stated, %d and %d held",
				root.Elements, facts.DeadBytes, elements, deadBytes)
		}
	}
}

type random uint64

func (r *random) next(below uint64) uint64 {
	*r = *r*6364136223846793005 + 1442695040888963407
	return uint64(*r>>33) % below
}

func (r *random) metadataBytes() int {
	switch r.next(10) {
	case 0:
		return testPage + int(r.next(3*testPage))
	case 1, 2, 3:
		return 1000 + int(r.next(3000))
	}
	return 1 + int(r.next(300))
}

func TestAnAddMakesASeriesWhoseElementsAreInItsRoot(t *testing.T) {
	state := stateWithNoSeries(t)
	added := []datamodel.Element{sequenced(1, 5, 100)}
	add(t, state, added)
	if state.Root.RootSeq != 2 || state.Slot != SlotB || state.Series[1].Page != 2 {
		t.Fatalf("root %d, slot %d, page %d", state.Root.RootSeq, state.Slot, state.Series[1].Page)
	}
	if !reflect.DeepEqual(state.Root.Series, []datamodel.Series{{EntityType: 1, Table: 2}}) {
		t.Fatalf("%+v", state.Root.Series)
	}
	if len(top(state).Root.DataExtPages) != 0 || state.File.PageCount != 3 || state.Free.FreeCount != 0 {
		t.Fatal("the pages")
	}
	if !bytes.Equal(newestBlob(t, state), encoded(added)) {
		t.Fatal("the blob")
	}
	head := state.Series[1].Head
	if head.Elements != 1 || head.NextEntityID != 2 || len(head.GroupHash) != 32 {
		t.Fatalf("%+v", head)
	}
}

func TestElementsThatAreAddedFillTheRootAndThenADataPage(t *testing.T) {
	state := stateWithNoSeries(t)
	added := []datamodel.Element{sequenced(1, 1, 100), sequenced(2, 2, 3000), sequenced(3, 3, 1000)}
	add(t, state, added[:1])
	add(t, state, added[1:2])
	if len(top(state).Root.DataExtPages) != 0 || len(top(state).Root.Data) != len(encoded(added[:2])) {
		t.Fatal("the root after two adds")
	}
	add(t, state, added[2:])
	if !slices.Equal(top(state).Root.DataExtPages, []uint32{2}) {
		t.Fatalf("%v", top(state).Root.DataExtPages)
	}
	if len(top(state).Root.Data) != len(encoded(added))-inAPage {
		t.Fatal("the bytes of the root")
	}
	if !bytes.Equal(newestBlob(t, state), encoded(added)) || state.Free.FreeCount != 1 {
		t.Fatal("the blob and the free pages")
	}
	statedFactsHold(t, state)
}

func TestAFullChunkMovesToARootOfItsOwn(t *testing.T) {
	state := stateWithNoSeries(t)
	old := []datamodel.Element{sequenced(1, 1, halfAChunk), sequenced(2, 2, halfAChunk)}
	newer := []datamodel.Element{sequenced(3, 3, 100), sequenced(4, 4, 50)}
	add(t, state, old)
	if len(top(state).Root.DataExtPages) != 32 || state.Series[1].Page != 34 {
		t.Fatalf("%d pages, root at %d", len(top(state).Root.DataExtPages), state.Series[1].Page)
	}
	add(t, state, newer[:1])
	if !slices.Equal(elementsOf(state), []uint32{2, 1}) || state.Series[1].Page != 36 {
		t.Fatalf("%v, root at %d", elementsOf(state), state.Series[1].Page)
	}
	if !slices.Equal(top(state).Root.Children, []uint32{35}) || len(top(state).Children[0].Root.Children) != 0 {
		t.Fatal("the children")
	}
	add(t, state, newer[1:])
	if !slices.Equal(elementsOf(state), []uint32{2, 2}) || !same(held(t, state), slices.Concat(old, newer)) {
		t.Fatal("the elements")
	}
	statedFactsHold(t, state)
}

func TestTheFactsOfThePagesHoldThroughAddsOfEverySize(t *testing.T) {
	path, state := created(t)
	rng := random(7)
	var added []datamodel.Element
	writeSeq := uint64(1)
	for number := uint64(0); number < 200; number++ {
		var elements []datamodel.Element
		for count := 1 + rng.next(3); count > 0; count-- {
			writeSeq += rng.next(3)
			elements = append(elements, sequenced(number, writeSeq, rng.metadataBytes()))
		}
		commit(t, state, func(write *Write) error { return write.Add(1, elements) })
		added = append(added, elements...)
		statedFactsHold(t, state)
	}
	must(t, state.Sync())
	if len(elementsOf(state)) <= 3 {
		t.Fatal("a series of few chunks")
	}

	opened := openedAgain(t, path)
	statedFactsHold(t, opened)
	for _, reader := range readers(opened) {
		all, err := reader.ReadElements()
		must(t, err)
		writtenIn := func(first uint64, last uint64) []datamodel.Element {
			var written []datamodel.Element
			for _, element := range all {
				if first <= element.WriteSeq && element.WriteSeq <= last {
					written = append(written, element)
				}
			}
			return written
		}
		for first := uint64(0); first < writeSeq+2; first++ {
			for _, last := range []uint64{first, first + 7} {
				read, err := reader.ReadWrittenIn(first, last)
				must(t, err)
				if !same(read, writtenIn(first, last)) {
					t.Fatalf("written in %d to %d", first, last)
				}
			}
		}
	}
	if !same(held(t, opened), added) {
		t.Fatal("the elements after the open")
	}
	for _, element := range added {
		found, is, err := opened.Get(1, element.Key)
		must(t, err)
		if !is || found.Key != element.Key {
			t.Fatalf("%+v", element.Key)
		}
	}
	if _, is, _ := opened.Get(1, key(999, 1)); is {
		t.Fatal("a key that was not written")
	}
}

func TestAWriteThatIsAbortedGivesItsPagesBack(t *testing.T) {
	state := stateWithNoSeries(t)
	write := state.BeginWrite()
	must(t, write.Add(1, []datamodel.Element{sequenced(1, 1, testPage+1900)}))
	write.Abort()
	if state.File.PageCount != 4 || state.Free.FreeCount != 2 || state.Root.RootSeq != 1 {
		t.Fatal("the pages after the abort")
	}
	if len(state.Series) != 0 || state.Index.Len() != 0 {
		t.Fatal("the state after the abort")
	}
}

func TestACommitIsReadBeforeItsSyncAndIsNotInTheFile(t *testing.T) {
	path, state := created(t)
	added := []datamodel.Element{sequenced(1, 1, 100)}
	commit(t, state, func(write *Write) error { return write.Add(1, added) })
	if !same(held(t, state), added) {
		t.Fatal("the commit is not read")
	}
	before := openedAgain(t, path)
	if before.Root.RootSeq != 1 || len(before.Series) != 0 {
		t.Fatal("the commit is in the file before its sync")
	}
	must(t, state.Sync())
	after := openedAgain(t, path)
	if after.Root.RootSeq != 2 || !same(held(t, after), added) {
		t.Fatal("the commit is not in the file after its sync")
	}
}

func TestARootWhosePageHoldsWhatItHeldBeforeIsLeftForTheRootBefore(t *testing.T) {
	path, state := created(t)
	added := []datamodel.Element{sequenced(1, 1, 100), sequenced(2, 2, 100)}
	add(t, state, added[:1])
	add(t, state, added[1:])
	written := state.Root.Written.Pages
	if len(written) != 1 {
		t.Fatalf("%v", written)
	}
	must(t, writeAtPage(state.File.File, testPage, written[0], make([]byte, testPage)))
	opened := openedAgain(t, path)
	if opened.Root.RootSeq != 2 || !same(held(t, opened), added[:1]) {
		t.Fatalf("root %d", opened.Root.RootSeq)
	}
}

func TestAPrunedElementIsADeadRecordOfItsLengthAtItsPlace(t *testing.T) {
	state := stateWithNoSeries(t)
	added := []datamodel.Element{sequenced(1, 1, 100), sequenced(2, 2, 100), sequenced(3, 3, 100)}
	rest := []datamodel.Element{added[0], added[2]}
	add(t, state, added)
	blob := newestBlob(t, state)
	prune(t, state, func(write *Write) error { return write.PruneVersion(1, key(2, 1)) })

	pruned := newestBlob(t, state)
	at := len(encoded(added[:1]))
	record := len(encoded(added[1:2]))
	if len(pruned) != len(blob) || !bytes.Equal(pruned[:at], blob[:at]) || !bytes.Equal(pruned[at+record:], blob[at+record:]) {
		t.Fatal("the blob around the dead record")
	}
	if !bytes.Equal(pruned[at:at+3], []byte{blob[at], 0, 2}) || !bytes.Equal(pruned[at+3:at+record], make([]byte, record-3)) {
		t.Fatal("the dead record")
	}
	if !same(held(t, state), rest) {
		t.Fatal("the elements")
	}
	head := state.Series[1].Head
	if head.Elements != 2 || head.Pruned != (datamodel.PrunedCount{Versions: 1}) {
		t.Fatalf("%+v", head)
	}
	if !bytes.Equal(head.GroupHash, ExtendGroupHash(nil, rest)) {
		t.Fatal("the hash")
	}
	root := &top(state).Root
	first, last := WriteSeqRange(root)
	if root.Elements != 2 || DeadBytes(root) != uint64(record) || first != 1 || last != 3 {
		t.Fatal("the root of the chunk")
	}
	if !slices.Equal(entriesOf(&state.Index), indexOf(rest)) {
		t.Fatal("the index")
	}
	if _, is, _ := state.Get(1, key(2, 1)); is {
		t.Fatal("the pruned element is found")
	}
	if found, is, _ := state.Get(1, key(3, 1)); !is || !found.Equal(&added[2]) {
		t.Fatal("an element after the pruned one")
	}
	statedFactsHold(t, state)
}

func TestAPruneWritesAgainTheDataPagesOfItsElementAndNoOther(t *testing.T) {
	state := stateWithNoSeries(t)
	var added []datamodel.Element
	for number := uint64(1); number <= 6; number++ {
		added = append(added, sequenced(number, number, 3000))
	}
	add(t, state, added)
	before := slices.Clone(top(state).Root.DataExtPages)
	firstWriteSeqs := factsOf(&top(state).Root).FirstWriteSeqs
	inUse := pagesInUse(state)
	if len(before) < 4 {
		t.Fatal("few data pages")
	}
	prune(t, state, func(write *Write) error { return write.PruneVersion(1, key(2, 1)) })
	after := top(state).Root.DataExtPages
	if after[0] == before[0] || after[1] == before[1] || !slices.Equal(after[2:], before[2:]) {
		t.Fatalf("%v then %v", before, after)
	}
	if !slices.Equal(factsOf(&top(state).Root).FirstWriteSeqs, firstWriteSeqs) {
		t.Fatal("the facts of the pages")
	}
	if pagesInUse(state) != inUse || len(state.Series[1].Orphans) != 0 {
		t.Fatal("the pages in use")
	}
	if !same(held(t, state), slices.Concat(added[:1], added[2:])) {
		t.Fatal("the elements")
	}
	statedFactsHold(t, state)
}

func TestAPageThatAPruneWritesAgainWaitsForAQueryFromBefore(t *testing.T) {
	state := stateWithNoSeries(t)
	added := []datamodel.Element{sequenced(1, 1, testPage+4050), sequenced(2, 2, 100)}
	add(t, state, added)
	before, mark := state.InitQuery(1, nil)
	inUse := pagesInUse(state)
	prune(t, state, func(write *Write) error { return write.PruneVersion(1, key(1, 1)) })
	if pagesInUse(state) <= inUse {
		t.Fatal("the pages of the query are free")
	}
	read, err := before[0].ReadElements()
	must(t, err)
	if !same(read, added) {
		t.Fatal("the query from before")
	}
	state.FinishQuery(mark)
	if pagesInUse(state) != inUse || !same(held(t, state), added[1:]) {
		t.Fatal("after the query")
	}
}

func stateWithAnOlderChunk(t *testing.T) (*MatState, []datamodel.Element) {
	t.Helper()
	state := stateWithNoSeries(t)
	added := []datamodel.Element{
		versioned(1, 1, 1, halfAChunk),
		versioned(2, 1, 2, halfAChunk),
		versioned(1, 2, 3, 100),
		versioned(3, 1, 4, 100),
	}
	add(t, state, added[:2])
	add(t, state, added[2:])
	if !slices.Equal(elementsOf(state), []uint32{2, 2}) {
		t.Fatalf("%v", elementsOf(state))
	}
	return state, added
}

func TestAPruneOfAnEntityRemovesEveryVersionOfItInEveryChunk(t *testing.T) {
	state, added := stateWithAnOlderChunk(t)
	older := top(state).Children[0].Page
	prune(t, state, func(write *Write) error { return write.PruneEntity(1, 1) })
	rest := []datamodel.Element{added[1], added[3]}
	if !slices.Equal(elementsOf(state), []uint32{1, 1}) || !same(held(t, state), rest) {
		t.Fatal("the elements")
	}
	head := state.Series[1].Head
	if head.Elements != 2 || head.Pruned != (datamodel.PrunedCount{Entities: 1, Versions: 2}) {
		t.Fatalf("%+v", head)
	}
	if !bytes.Equal(head.GroupHash, ExtendGroupHash(nil, rest)) {
		t.Fatal("the hash")
	}
	chunk := top(state)
	if chunk.Children[0].Page == older || !slices.Equal(chunk.Root.Children, []uint32{chunk.Children[0].Page}) {
		t.Fatal("the root of the older chunk")
	}
	if !slices.Equal(entriesOf(&state.Index), indexOf(rest)) {
		t.Fatal("the index")
	}
	statedFactsHold(t, state)
}

func TestAChunkWhoseLastElementIsPrunedIsRemovedWithItsPages(t *testing.T) {
	state, added := stateWithAnOlderChunk(t)
	prune(t, state, func(write *Write) error {
		if err := write.PruneVersion(1, key(1, 1)); err != nil {
			return err
		}
		return write.PruneVersion(1, key(2, 1))
	})
	if !slices.Equal(elementsOf(state), []uint32{2}) || len(top(state).Root.Children) != 0 || len(top(state).Children) != 0 {
		t.Fatal("the chunks")
	}
	if pagesInUse(state) != 3 || !same(held(t, state), added[2:]) {
		t.Fatalf("%d pages in use", pagesInUse(state))
	}
	statedFactsHold(t, state)
}

func TestAnOlderChunkTakesThePlaceOfANewestChunkWhoseLastElementIsPruned(t *testing.T) {
	state, added := stateWithAnOlderChunk(t)
	dataPages := slices.Clone(top(state).Children[0].Root.DataExtPages)
	prune(t, state, func(write *Write) error {
		if err := write.PruneVersion(1, key(1, 2)); err != nil {
			return err
		}
		return write.PruneVersion(1, key(3, 1))
	})
	if !slices.Equal(elementsOf(state), []uint32{2}) || len(top(state).Root.Children) != 0 {
		t.Fatal("the chunks")
	}
	if !slices.Equal(top(state).Root.DataExtPages, dataPages) || pagesInUse(state) != 3+uint32(len(dataPages)) {
		t.Fatal("the pages")
	}
	if !same(held(t, state), added[:2]) {
		t.Fatal("the elements")
	}
	newer := []datamodel.Element{versioned(4, 1, 5, 100)}
	add(t, state, newer)
	if !slices.Equal(elementsOf(state), []uint32{2, 1}) || !same(held(t, state), slices.Concat(added[:2], newer)) {
		t.Fatal("after an add")
	}
	statedFactsHold(t, state)
}

func TestASeriesWhoseLastElementIsPrunedHoldsNoChunkAndTakesAnAdd(t *testing.T) {
	path, state := created(t)
	add(t, state, []datamodel.Element{sequenced(7, 1, 100), sequenced(8, 2, testPage)})
	prune(t, state, func(write *Write) error {
		if err := write.PruneEntity(1, 7); err != nil {
			return err
		}
		return write.PruneEntity(1, 8)
	})
	series := state.Series[1]
	if series.Top != nil || series.Head.Elements != 0 || series.Head.GroupHash != nil {
		t.Fatalf("%+v", series.Head)
	}
	if series.Head.NextEntityID != 9 || series.Head.Pruned.Entities != 2 || len(state.Root.Series) != 1 {
		t.Fatalf("%+v", series.Head)
	}
	if pagesInUse(state) != 3 || state.Index.Len() != 0 {
		t.Fatal("the pages and the index")
	}

	opened := openedAgain(t, path)
	if opened.Series[1].Top != nil || opened.Series[1].Head.Pruned.Versions != 2 || opened.Index.Len() != 0 {
		t.Fatal("after the open")
	}
	newer := []datamodel.Element{sequenced(9, 3, 100)}
	add(t, opened, newer)
	if !same(held(t, opened), newer) || opened.Series[1].Head.Elements != 1 {
		t.Fatal("after an add")
	}
	statedFactsHold(t, opened)
}

func TestAWriteAddsToASeriesAndPrunesOfItAndOfWhatItAdded(t *testing.T) {
	state := stateWithNoSeries(t)
	added := []datamodel.Element{sequenced(1, 1, 100), sequenced(2, 2, 100)}
	newer := []datamodel.Element{sequenced(3, 3, 100), sequenced(4, 4, 100)}
	add(t, state, added)
	prune(t, state, func(write *Write) error {
		if err := write.PruneVersion(1, key(1, 1)); err != nil {
			return err
		}
		if err := write.Add(1, newer); err != nil {
			return err
		}
		return write.PruneVersion(1, key(3, 1))
	})
	rest := []datamodel.Element{added[1], newer[1]}
	if !same(held(t, state), rest) || !slices.Equal(entriesOf(&state.Index), indexOf(rest)) {
		t.Fatal("the elements and the index")
	}
	if state.Series[1].Head.Elements != 2 || pagesInUse(state) != 3 || len(state.Series[1].Orphans) != 0 {
		t.Fatal("the head and the pages")
	}
	statedFactsHold(t, state)
}

func TestAWriteWithAPruneThatIsAbortedLeavesTheIndexAndThePages(t *testing.T) {
	state := stateWithNoSeries(t)
	added := []datamodel.Element{sequenced(1, 1, 100), sequenced(2, 2, 100)}
	add(t, state, added)
	index, inUse := entriesOf(&state.Index), pagesInUse(state)
	write := state.BeginWrite()
	must(t, write.Add(1, []datamodel.Element{sequenced(3, 3, 100)}))
	must(t, write.PruneVersion(1, key(1, 1)))
	write.Abort()
	if !slices.Equal(entriesOf(&state.Index), index) || pagesInUse(state) != inUse || !same(held(t, state), added) {
		t.Fatal("after the abort")
	}
	if _, is, _ := state.Get(1, key(1, 1)); !is {
		t.Fatal("the element of the aborted prune")
	}
}

func TestAPruneOfAnElementThatItsSeriesDoesNotHoldIsABug(t *testing.T) {
	state := stateWithNoSeries(t)
	add(t, state, []datamodel.Element{sequenced(1, 1, 100)})
	defer func() {
		if recover() != "a prune of an element that its series holds" {
			t.Fatal("no panic of the prune")
		}
	}()
	write := state.BeginWrite()
	write.PruneVersion(1, key(1, 2))
}

func TestASeriesHoldsWhatWasAddedAndNotPrunedThroughRandomAddsAndPrunes(t *testing.T) {
	path, state := created(t)
	rng := random(23)
	var live []datamodel.Element
	var versions [30]uint32
	writeSeq := uint64(1)
	var pruned datamodel.PrunedCount
	for round := 0; round < 200; round++ {
		var added []datamodel.Element
		for count := 1 + rng.next(3); count > 0; count-- {
			writeSeq += rng.next(3)
			entity := rng.next(30)
			versions[entity]++
			added = append(added, versioned(entity+1, versions[entity], writeSeq, rng.metadataBytes()))
		}
		commit(t, state, func(write *Write) error {
			if err := write.Add(1, added); err != nil {
				return err
			}
			live = append(live, added...)
			for prunes := rng.next(3); prunes > 0 && len(live) > 0; prunes-- {
				of := live[rng.next(uint64(len(live)))].Key
				if rng.next(3) == 0 {
					if err := write.PruneEntity(1, of.EntityID); err != nil {
						return err
					}
					before := len(live)
					live = slices.DeleteFunc(live, func(element datamodel.Element) bool { return element.Key.EntityID == of.EntityID })
					pruned.Entities++
					pruned.Versions += uint64(before - len(live))
				} else {
					if err := write.PruneVersion(1, of); err != nil {
						return err
					}
					live = slices.DeleteFunc(live, func(element datamodel.Element) bool { return element.Key == of })
					pruned.Versions++
				}
			}
			return nil
		})
		if round%10 == 9 {
			must(t, state.Sync())
		}

		if !same(held(t, state), live) {
			t.Fatalf("the elements of round %d", round)
		}
		head := state.Series[1].Head
		var hash []byte
		if len(live) > 0 {
			hash = ExtendGroupHash(nil, live)
		}
		if head.Elements != uint64(len(live)) || !bytes.Equal(head.GroupHash, hash) || head.Pruned != pruned {
			t.Fatalf("the head of round %d: %+v", round, head)
		}
		if !slices.Equal(entriesOf(&state.Index), indexOf(live)) {
			t.Fatalf("the index of round %d", round)
		}
		statedFactsHold(t, state)
	}
	if len(elementsOf(state)) <= 3 || pruned.Entities <= 10 || len(live) <= 50 {
		t.Fatalf("%d chunks, %d pruned entities, %d live", len(elementsOf(state)), pruned.Entities, len(live))
	}

	opened := openedAgain(t, path)
	if !same(held(t, opened), live) || !slices.Equal(entriesOf(&opened.Index), entriesOf(&state.Index)) {
		t.Fatal("the elements and the index after the open")
	}
	if !reflect.DeepEqual(opened.Free, state.Free) || !reflect.DeepEqual(opened.Series[1].Head, state.Series[1].Head) {
		t.Fatal("the free pages and the head after the open")
	}
	statedFactsHold(t, opened)
}

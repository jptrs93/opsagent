package matstate

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/go/datamodel"
)

func validSlot(rootSeq uint64) slotRead {
	return slotRead{root: datamodel.Root{RootSeq: rootSeq, Format: format, PageSize: testPage}}
}

func noCheck(*datamodel.Root) (bool, error) {
	return true, nil
}

func TestTheRootWithTheHigherSequenceNumberIsTaken(t *testing.T) {
	if slot, root, err := chooseRoot(validSlot(7), validSlot(8), noCheck); slot != SlotB || root.RootSeq != 8 || err != nil {
		t.Fatal("slot B is the newest")
	}
	if slot, root, err := chooseRoot(validSlot(9), validSlot(8), noCheck); slot != SlotA || root.RootSeq != 9 || err != nil {
		t.Fatal("slot A is the newest")
	}
}

func TestASlotThatIsNotValidIsLeftOut(t *testing.T) {
	damaged := slotRead{reason: Checksum}
	if slot, root, err := chooseRoot(validSlot(7), damaged, noCheck); slot != SlotA || root.RootSeq != 7 || err != nil {
		t.Fatal("slot A alone is valid")
	}
	if slot, root, err := chooseRoot(damaged, validSlot(6), noCheck); slot != SlotB || root.RootSeq != 6 || err != nil {
		t.Fatal("slot B alone is valid")
	}
}

func TestTwoSlotsThatAreNotValidGiveNoRoot(t *testing.T) {
	_, _, err := chooseRoot(slotRead{reason: Checksum}, slotRead{reason: Malformed}, noCheck)
	var noRoot *NoValidRoot
	if !errors.As(err, &noRoot) || noRoot.SlotA != Checksum || noRoot.SlotB != Malformed {
		t.Fatalf("%v", err)
	}
}

func TestANewestRootWhosePagesDoNotHoldIsLeftForTheRootBefore(t *testing.T) {
	slot, root, err := chooseRoot(validSlot(7), validSlot(8), func(newest *datamodel.Root) (bool, error) {
		if newest.RootSeq != 8 {
			t.Fatal("the pages of the older root are checked")
		}
		return false, nil
	})
	if slot != SlotA || root.RootSeq != 7 || err != nil {
		t.Fatal("the root before")
	}
	_, _, err = chooseRoot(slotRead{reason: Malformed}, validSlot(8), func(*datamodel.Root) (bool, error) {
		return false, nil
	})
	var noRoot *NoValidRoot
	if !errors.As(err, &noRoot) || noRoot.SlotA != Malformed || noRoot.SlotB != WrittenPages {
		t.Fatalf("%v", err)
	}
}

func damage(t *testing.T, state *MatState, page uint32) {
	t.Helper()
	bytes, err := state.File.ReadPage(page)
	must(t, err)
	bytes[testPage/2] ^= 1
	must(t, writeAtPage(state.File.File, testPage, page, bytes))
}

func corruptPage(err error) (uint32, bool) {
	var corrupt *Corrupt
	if !errors.As(err, &corrupt) {
		return 0, false
	}
	return corrupt.Page, true
}

func TestAReadByWriteSequenceReadsThePagesThatCanHoldItAndNoOther(t *testing.T) {
	state := stateWithNoSeries(t)
	var added []datamodel.Element
	for number := uint64(1); number <= 40; number++ {
		added = append(added, sequenced(number, number, 1000))
	}
	add(t, state, added)
	root := top(state).Root
	firstWriteSeqs := factsOf(&root).FirstWriteSeqs
	if len(root.DataExtPages) <= 8 {
		t.Fatal("few data pages")
	}
	damaged := root.DataExtPages[5]
	damage(t, state, damaged)

	all := readers(state)
	reader := all[len(all)-1]
	for _, writeSeq := range []uint64{1, 40, firstWriteSeqs[8]} {
		read, err := reader.ReadWrittenIn(writeSeq, writeSeq)
		must(t, err)
		if !same(read, added[writeSeq-1:writeSeq]) {
			t.Fatalf("the element written at %d", writeSeq)
		}
	}
	_, err := reader.ReadWrittenIn(firstWriteSeqs[5], firstWriteSeqs[5])
	if page, corrupt := corruptPage(err); !corrupt || page != damaged {
		t.Fatalf("a read of a damaged page: %v", err)
	}
}

func TestADataPageThatIsDamagedIsFoundAtAReadOfItsChunk(t *testing.T) {
	state := stateWithNoSeries(t)
	add(t, state, []datamodel.Element{sequenced(1, 1, 3*testPage)})
	damaged := top(state).Root.DataExtPages[1]
	damage(t, state, damaged)
	_, err := readers(state)[0].ReadBlob()
	if page, corrupt := corruptPage(err); !corrupt || page != damaged {
		t.Fatalf("a read of a damaged page: %v", err)
	}
}

func TestADataPageThatIsWrittenAgainWaitsForAQueryFromBefore(t *testing.T) {
	state := stateWithNoSeries(t)
	added := []datamodel.Element{sequenced(1, 1, testPage+4050), sequenced(2, 2, testPage+200)}
	add(t, state, added[:1])
	before, mark := state.InitQuery(1, nil)
	add(t, state, added[1:])
	if !slices.Equal(state.Series[1].Orphans[0].Pages, []uint32{3, 4}) || state.Free.FreeCount != 0 {
		t.Fatalf("%+v, %d free", state.Series[1].Orphans, state.Free.FreeCount)
	}
	blob, err := before[0].ReadBlob()
	must(t, err)
	if !bytes.Equal(blob, encoded(added[:1])) {
		t.Fatal("the blob of the query from before")
	}
	state.FinishQuery(mark)
	if len(state.Series[1].Orphans) != 0 || state.Free.FreeCount != 2 {
		t.Fatal("the orphans after the query")
	}
}

func TestAQueryOfAnotherSeriesHoldsNoOrphan(t *testing.T) {
	state := stateWithNoSeries(t)
	add(t, state, []datamodel.Element{sequenced(1, 1, 100)})
	_, other := state.InitQuery(2, nil)
	add(t, state, []datamodel.Element{sequenced(2, 2, 100)})
	if len(state.Series[1].Orphans) != 0 || state.Free.FreeCount != 1 {
		t.Fatal("a query of another series holds an orphan")
	}
	state.FinishQuery(other)
}

func TestARootStatesThePagesOfItsWriteAndTheirChecksum(t *testing.T) {
	state := stateWithNoSeries(t)
	add(t, state, []datamodel.Element{sequenced(1, 1, testPage+1900)})
	written := state.Root.Written
	if written == nil || !slices.Equal(written.Pages, []uint32{2, 3}) {
		t.Fatalf("%+v", written)
	}
	first, err := state.File.ReadPage(2)
	must(t, err)
	second, err := state.File.ReadPage(3)
	must(t, err)
	if written.Checksum != extendChecksum(0, slices.Concat(first, second)) {
		t.Fatal("the checksum of the pages")
	}

	commit(t, state, func(*Write) error { return nil })
	must(t, state.Sync())
	written = state.Root.Written
	if written == nil || len(written.Pages) != 0 || written.Checksum != 0 {
		t.Fatalf("%+v", written)
	}
}

func TestARootWhosePagesArePastTheEndOfTheFileIsLeftForTheRootBefore(t *testing.T) {
	path, state := created(t)
	add(t, state, []datamodel.Element{sequenced(1, 1, 100)})
	slot, root, pageCount := state.Slot, state.Root.AppendTo(nil), state.File.PageCount
	add(t, state, []datamodel.Element{sequenced(2, 2, 3*testPage)})
	must(t, state.File.File.Truncate(int64(pageCount)*testPage))

	opened := openedAgain(t, path)
	if opened.Slot != slot || !bytes.Equal(opened.Root.AppendTo(nil), root) || !slices.Equal(elementsOf(opened), []uint32{1}) {
		t.Fatal("the root before")
	}
}

func TestAWriteOfMorePagesThanARootCanStateStatesNone(t *testing.T) {
	path := filepath.Join(t.TempDir(), "state.mat")
	state, err := Create(path, 512)
	must(t, err)
	defer state.Close()
	commit(t, state, func(write *Write) error {
		for entityType := uint32(1); entityType <= 4; entityType++ {
			if err := write.Add(entityType, []datamodel.Element{sequenced(1, 1, 60_000)}); err != nil {
				return err
			}
		}
		return nil
	})
	must(t, state.Sync())
	if state.Root.Written != nil || state.File.PageCount <= 400 {
		t.Fatalf("%+v, %d pages", state.Root.Written, state.File.PageCount)
	}

	opened, err := Open(path, 512)
	must(t, err)
	defer opened.Close()
	if !bytes.Equal(opened.Root.AppendTo(nil), state.Root.AppendTo(nil)) {
		t.Fatal("the root after the open")
	}
	want := sequenced(1, 1, 60_000)
	if found, is, err := opened.Get(4, key(1, 1)); err != nil || !is || !found.Equal(&want) {
		t.Fatal("the element after the open")
	}
}

func TestAPageThatACommitFreesIsNotTakenBeforeTheSync(t *testing.T) {
	state := stateWithNoSeries(t)
	add(t, state, []datamodel.Element{sequenced(1, 1, 100)})
	for number := uint64(2); number <= 3; number++ {
		commit(t, state, func(write *Write) error {
			return write.Add(1, []datamodel.Element{sequenced(number, number, 100)})
		})
	}
	if !slices.Equal(state.Unsynced.Pages, []uint32{3, 4}) || state.File.PageCount != 5 || state.Free.FreeCount != 0 {
		t.Fatalf("%v, %d pages, %d free", state.Unsynced.Pages, state.File.PageCount, state.Free.FreeCount)
	}
	must(t, state.Sync())
	if state.File.PageCount != 5 || state.Free.FreeCount != 2 || state.Series[1].Page != 4 {
		t.Fatal("the pages after the sync")
	}
}

func TestASyncStatesThePagesOfEveryCommitSinceTheSyncBefore(t *testing.T) {
	path, state := created(t)
	add(t, state, []datamodel.Element{sequenced(1, 1, 100)})
	slot, root := state.Slot, state.Root.AppendTo(nil)
	commit(t, state, func(write *Write) error {
		return write.Add(1, []datamodel.Element{sequenced(2, 2, 100)})
	})
	aborted := state.BeginWrite()
	must(t, aborted.Add(1, []datamodel.Element{sequenced(9, 9, 2*testPage)}))
	aborted.Abort()
	commit(t, state, func(write *Write) error {
		return write.Add(1, []datamodel.Element{sequenced(3, 3, 2*testPage)})
	})
	must(t, state.Sync())
	written := state.Root.Written
	if written == nil || !slices.Equal(written.Pages, []uint32{3, 4, 5, 6}) {
		t.Fatalf("%+v", written)
	}
	if state.Root.RootSeq != 4 || state.DurableRootSeq != 4 {
		t.Fatal("the root after the sync")
	}

	copied := filepath.Join(t.TempDir(), "copy.mat")
	file, err := os.ReadFile(path)
	must(t, err)
	must(t, os.WriteFile(copied, file, 0o644))
	opened := openedAgain(t, copied)
	if !bytes.Equal(opened.Root.AppendTo(nil), state.Root.AppendTo(nil)) || !slices.Equal(elementsOf(opened), []uint32{3}) {
		t.Fatal("the copy after the open")
	}

	must(t, writeAtPage(state.File.File, testPage, 3, make([]byte, testPage)))
	opened = openedAgain(t, path)
	if opened.Slot != slot || !bytes.Equal(opened.Root.AppendTo(nil), root) || !slices.Equal(elementsOf(opened), []uint32{1}) {
		t.Fatal("the root before")
	}
}

func TestAStateFileThatIsOpenedAgainHoldsWhatWasCommitted(t *testing.T) {
	path, state := created(t)
	old := []datamodel.Element{sequenced(1, 1, halfAChunk), sequenced(2, 2, halfAChunk)}
	newer := []datamodel.Element{sequenced(3, 3, testPage+4050), sequenced(4, 4, 100)}
	other := []datamodel.Element{sequenced(1, 7, 300)}
	add(t, state, old)
	add(t, state, newer[:1])
	commit(t, state, func(write *Write) error { return write.Add(16, other) })
	must(t, state.Sync())
	add(t, state, newer[1:])

	opened := openedAgain(t, path)
	if opened.Slot != state.Slot || !bytes.Equal(opened.Root.AppendTo(nil), state.Root.AppendTo(nil)) {
		t.Fatal("the root after the open")
	}
	if !slices.Equal(opened.Free.used, state.Free.used) || opened.Free.FreeCount != state.Free.FreeCount {
		t.Fatal("the free pages after the open")
	}
	for entityType, series := range state.Series {
		again := opened.Series[entityType]
		if again.Page != series.Page || !bytes.Equal(again.Head.AppendTo(nil), series.Head.AppendTo(nil)) || again.Head.Elements != series.Head.Elements {
			t.Fatalf("the series of %d", entityType)
		}
		roots, rootsAgain := series.ChunkRoots(), again.ChunkRoots()
		if len(roots) != len(rootsAgain) {
			t.Fatalf("the chunks of %d", entityType)
		}
		for at := range roots {
			if !bytes.Equal(roots[at].AppendTo(nil), rootsAgain[at].AppendTo(nil)) {
				t.Fatalf("chunk %d of %d", at, entityType)
			}
		}
	}
	if !same(held(t, opened), slices.Concat(old, newer)) {
		t.Fatal("the elements after the open")
	}
	if found, is, err := opened.Get(16, key(1, 1)); err != nil || !is || !found.Equal(&other[0]) {
		t.Fatal("the element of the other series")
	}
	if opened.Index.Len() != 5 {
		t.Fatal("the index after the open")
	}
}

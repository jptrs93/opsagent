package matstate

import (
	"bytes"
	"math"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/go/datamodel"
)

func TestEveryPageAfterTheRootSlotsIsFreeAtFirst(t *testing.T) {
	free := newFreePages(6)
	if free.FreeCount != 4 || !slices.Equal(free.Take(4), []uint32{2, 3, 4, 5}) || free.FreeCount != 0 {
		t.Fatal("the free pages of a new file")
	}
}

func TestATakeGivesTheLowestFreePages(t *testing.T) {
	free := newFreePages(200)
	free.claim(3)
	free.claim(64)
	if !slices.Equal(free.Take(3), []uint32{2, 4, 5}) {
		t.Fatal("the lowest pages")
	}
	taken := free.Take(60)
	if taken[59] != 66 || free.FreeCount != 200-2-2-63 {
		t.Fatalf("%d, %d free", taken[59], free.FreeCount)
	}
}

func TestAFreedPageIsTakenAgainAndAFileGrows(t *testing.T) {
	free := newFreePages(10)
	free.Take(8)
	free.Free([]uint32{4, 8})
	if free.FreeCount != 2 || !slices.Equal(free.Take(2), []uint32{4, 8}) {
		t.Fatal("the freed pages")
	}
	free.Grow(100)
	if free.FreeCount != 100 || !slices.Equal(free.Take(2), []uint32{10, 11}) {
		t.Fatal("the pages a file grows by")
	}
}

func TestTheChecksumIsCRC64XZAndIsCarriedOnOverAddedBytes(t *testing.T) {
	if extendChecksum(0, []byte("123456789")) != 0x995dc9bbdf1939fa {
		t.Fatalf("%x", extendChecksum(0, []byte("123456789")))
	}
	if extendChecksum(extendChecksum(0, []byte("1234")), []byte("56789")) != 0x995dc9bbdf1939fa {
		t.Fatal("a checksum carried on")
	}
}

func TestARootSlotIsReadAsItWasWrittenAndADamagedOneIsRefused(t *testing.T) {
	root := datamodel.Root{RootSeq: 5, Format: 1, PageSize: testPage, Block: block(3)}
	page, fits := encodeSlot(&root, testPage)
	if !fits || len(page) != testPage {
		t.Fatal("the slot")
	}
	read, reason := decodeSlot(page)
	if reason != notCorrupt || read.RootSeq != 5 || read.Block.BlockSeq != 3 {
		t.Fatalf("%+v, %v", read, reason)
	}
	page[100] ^= 1
	if _, reason := decodeSlot(page); reason != Checksum {
		t.Fatal("a damaged slot")
	}
	if _, reason := decodeSlot(make([]byte, testPage)); reason != Checksum {
		t.Fatal("a slot of zeros")
	}
}

func TestADeadRecordHasTheLengthOfItsElementAndStatesItsWriteSequence(t *testing.T) {
	element := sequenced(1, 300, 1)
	record := appendRecord(nil, &element)
	dead := deadRecord(300, len(record)-1)
	if !bytes.Equal(dead[:4], []byte{0, 0xac, 2, 0}) {
		t.Fatalf("%x", dead)
	}
	if writeSeq, _, live := decodeRecord(dead); writeSeq != 300 || live {
		t.Fatal("the dead record")
	}
	if writeSeq, read, live := decodeRecord(record[1:]); writeSeq != 300 || !live || !read.Equal(&element) {
		t.Fatal("the element")
	}
	blob := slices.Concat(record, record[:1], dead, record)
	if len(decodeElements(blob)) != 2 || !slices.Equal(recordStarts(blob, 0), []int{0, len(record), 2 * len(record)}) {
		t.Fatal("the records of the blob")
	}
	if writeSeqOfRecord(blob[len(record):]) != 300 {
		t.Fatal("the write sequence of the dead record")
	}
	largest := sequenced(1, math.MaxUint64, 1)
	body := len(appendRecord(nil, &largest)) - 1
	if writeSeq, _, live := decodeRecord(deadRecord(math.MaxUint64, body)); writeSeq != math.MaxUint64 || live {
		t.Fatal("the dead record of the largest write sequence")
	}
}

func TestAGroupHashLessSomeOfItsElementsIsTheHashOfTheRest(t *testing.T) {
	all := []datamodel.Element{sequenced(1, 1, 1), sequenced(2, 1, 1), sequenced(3, 1, 1)}
	rest := []datamodel.Element{all[0], all[2]}
	hash := ExtendGroupHash(nil, all)
	if !bytes.Equal(ReduceGroupHash(hash, all[1:2]), ExtendGroupHash(nil, rest)) {
		t.Fatal("the hash of the rest")
	}
	if !bytes.Equal(ReduceGroupHash(hash, all), make([]byte, 32)) {
		t.Fatal("the hash of no element")
	}
	if !bytes.Equal(ExtendGroupHash(ExtendGroupHash(nil, all[:1]), all[1:]), hash) {
		t.Fatal("a hash carried on")
	}
}

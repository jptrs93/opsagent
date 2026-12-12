package datamodel

import (
	"bytes"
	"math"
	"reflect"
	"testing"
)

func TestAVarintIsReadAsItWasWritten(t *testing.T) {
	for _, value := range []uint64{0, 1, 127, 128, 300, math.MaxUint32, math.MaxUint64} {
		reader := Reader{Bytes: PutVarint(nil, value)}
		read, err := reader.Varint()
		if err != nil || read != value || !reader.IsEmpty() {
			t.Fatalf("%d read as %d, %v", value, read, err)
		}
	}
}

func TestAVarintThatIsNotOfMinimalLengthIsRefused(t *testing.T) {
	tooLong := []byte{0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02}
	for _, encoded := range [][]byte{{0x80, 0x00}, {0x81, 0x80, 0x00}, {0x80}, tooLong} {
		reader := Reader{Bytes: encoded}
		if _, err := reader.Varint(); err != ErrMalformed {
			t.Fatalf("%x read with %v", encoded, err)
		}
	}
}

func TestASignedNumberIsReadAsItWasWritten(t *testing.T) {
	for _, value := range []int64{0, 1, -1, 1_765_324_800_000, math.MaxInt64, math.MinInt64} {
		if Unzigzag(Zigzag(value)) != value {
			t.Fatalf("%d", value)
		}
	}
	if Zigzag(-1) != 1 {
		t.Fatal("the zigzag of -1")
	}
}

func TestFieldsAreReadInTheOrderOfTheirTags(t *testing.T) {
	encoded := PutLenField(PutVarintField(nil, 2, 7), 5, []byte("abc"))
	reader := Reader{Bytes: encoded}
	if _, present, err := reader.VarintField(1); present || err != nil {
		t.Fatal("field 1")
	}
	if value, present, err := reader.VarintField(2); value != 7 || !present || err != nil {
		t.Fatal("field 2")
	}
	if _, present, err := reader.LenField(4); present || err != nil {
		t.Fatal("field 4")
	}
	if body, present, err := reader.LenField(5); string(body) != "abc" || !present || err != nil {
		t.Fatal("field 5")
	}
	if reader.Finish() != nil {
		t.Fatal("the end")
	}
	twice := PutVarintField(PutVarintField(nil, 2, 7), 2, 8)
	reader = Reader{Bytes: twice}
	reader.VarintField(2)
	if _, _, err := reader.VarintField(3); err != ErrMalformed {
		t.Fatal("a field out of order")
	}
	reader = Reader{Bytes: twice}
	if _, _, err := reader.LenField(2); err != ErrMalformed {
		t.Fatal("a field of another wire type")
	}
}

func TestStoredTypesAreReadAsTheyWereWritten(t *testing.T) {
	element := Element{
		Key:      ElementKey{EntityID: math.MaxUint64, Version: math.MaxUint32},
		WriteSeq: 300,
		Metadata: []byte{1, 2},
		Value:    []byte{},
	}
	read, err := DecodeElement(element.AppendTo(nil))
	if err != nil || !read.Equal(&element) {
		t.Fatalf("%+v, %v", read, err)
	}
	deleted := Element{Key: ElementKey{EntityID: 1, Version: 1}, WriteSeq: 1, Metadata: []byte{1}}
	read, err = DecodeElement(deleted.AppendTo(nil))
	if err != nil || !read.Equal(&deleted) || read.Equal(&element) {
		t.Fatalf("%+v, %v", read, err)
	}
	if !bytes.Equal(deleted.AppendTo(nil), []byte{0x0a, 4, 0x08, 1, 0x10, 1, 0x10, 1, 0x1a, 1, 1}) {
		t.Fatalf("%x", deleted.AppendTo(nil))
	}

	root := Root{
		RootSeq:  9,
		Format:   1,
		PageSize: 4096,
		Block: BlockMeta{
			BlockSeq: 7,
			Epoch:    2,
			Time:     -5,
			Seal: BlockSeal{
				Core:      StreamHead{WriteSeq: 3, Hash: [32]byte{1}},
				Reported:  StreamHead{WriteSeq: 4, StateRoot: [32]byte{2}},
				Signature: []byte{9},
			},
		},
		Versions: []VersionRange{{FirstBlock: 1, DataModelVersion: 2}},
		Series:   []Series{{EntityType: 1, Table: 2}, {EntityType: 5, Table: 9}},
		Written:  &WrittenPages{Pages: []uint32{2, 300}, Checksum: 77},
	}
	readRoot, err := DecodeRoot(root.AppendTo(nil))
	if err != nil || !reflect.DeepEqual(readRoot, root) {
		t.Fatalf("%+v, %v", readRoot, err)
	}

	chunk := ChunkRoot{
		Scheme:       WriteOrdered,
		Elements:     3,
		ByteLength:   5000,
		Data:         []byte{1, 2, 3},
		DataExtPages: []uint32{4, 5},
		SchemeFacts:  (&WriteOrderedFacts{FirstWriteSeqs: []uint64{1, 9}, DataRecordStart: 2, DeadBytes: 40}).AppendTo(nil),
		Range:        []byte{0, 9},
		Children:     []uint32{7},
	}
	series := SeriesRoot{
		Head:  SeriesHead{GroupHash: []byte{1}, NextEntityID: 4, Pruned: PrunedCount{Entities: 1, Versions: 2}},
		Chunk: &chunk,
	}
	readSeries, err := DecodeSeriesRoot(series.AppendTo(nil))
	if err != nil || !reflect.DeepEqual(readSeries, series) {
		t.Fatalf("%+v, %v", readSeries, err)
	}
	facts, err := DecodeWriteOrderedFacts(chunk.SchemeFacts)
	if err != nil || facts.DeadBytes != 40 || !reflect.DeepEqual(facts.FirstWriteSeqs, []uint64{1, 9}) {
		t.Fatalf("%+v, %v", facts, err)
	}
}

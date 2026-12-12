package matstate

import (
	"crypto/sha256"
	"encoding/binary"
	"hash/crc64"

	"github.com/jptrs93/opsagent/go/datamodel"
)

const (
	checksumBytes = 8
	rootHeader    = checksumBytes + 4
	rootSpare     = 32
	dataHeader    = checksumBytes + 4
)

var crcTable = crc64.MakeTable(crc64.ECMA)

func extendChecksum(checksum uint64, bytes []byte) uint64 {
	return crc64.Update(checksum, crcTable, bytes)
}

func withChecksum(page []byte) []byte {
	checksum := extendChecksum(0, page[checksumBytes:])
	binary.LittleEndian.PutUint64(page[:checksumBytes], checksum)
	return page
}

func checked(page []byte) ([]byte, CorruptReason) {
	checksum := binary.LittleEndian.Uint64(page[:checksumBytes])
	rest := page[checksumBytes:]
	if extendChecksum(0, rest) != checksum {
		return nil, Checksum
	}
	return rest, notCorrupt
}

func rootPage(body []byte, pageSize uint32) []byte {
	page := make([]byte, pageSize)
	if rootHeader+len(body) > len(page) {
		panic("a root larger than a page")
	}
	binary.LittleEndian.PutUint32(page[checksumBytes:rootHeader], uint32(len(body)))
	copy(page[rootHeader:], body)
	return withChecksum(page)
}

func rootBody(page []byte) ([]byte, CorruptReason) {
	rest, reason := checked(page)
	if reason != notCorrupt {
		return nil, reason
	}
	length := int(binary.LittleEndian.Uint32(rest[:4]))
	body := rest[4:]
	if length > len(body) {
		return nil, Malformed
	}
	return body[:length], notCorrupt
}

func encodeSlot(root *datamodel.Root, pageSize uint32) ([]byte, bool) {
	body := root.AppendTo(nil)
	if rootHeader+len(body) > int(pageSize) {
		return nil, false
	}
	return rootPage(body, pageSize), true
}

func decodeSlot(page []byte) (datamodel.Root, CorruptReason) {
	body, reason := rootBody(page)
	if reason != notCorrupt {
		return datamodel.Root{}, reason
	}
	root, err := datamodel.DecodeRoot(body)
	if err != nil {
		return datamodel.Root{}, Malformed
	}
	return root, notCorrupt
}

func encodeSeriesRoot(root *datamodel.SeriesRoot, pageSize uint32) []byte {
	encoded := *root
	encoded.Head.Elements = 0
	return rootPage(encoded.AppendTo(nil), pageSize)
}

func decodeSeriesRoot(page []byte) (datamodel.SeriesRoot, CorruptReason) {
	body, reason := rootBody(page)
	if reason != notCorrupt {
		return datamodel.SeriesRoot{}, reason
	}
	root, err := datamodel.DecodeSeriesRoot(body)
	if err != nil {
		return datamodel.SeriesRoot{}, Malformed
	}
	return root, notCorrupt
}

func encodeChunkRoot(root *datamodel.ChunkRoot, pageSize uint32) []byte {
	return rootPage(root.AppendTo(nil), pageSize)
}

func decodeChunkRoot(page []byte) (datamodel.ChunkRoot, CorruptReason) {
	body, reason := rootBody(page)
	if reason != notCorrupt {
		return datamodel.ChunkRoot{}, reason
	}
	root, err := datamodel.DecodeChunkRoot(body)
	if err != nil {
		return datamodel.ChunkRoot{}, Malformed
	}
	return root, notCorrupt
}

func dataPage(recordStart int, bytes []byte, pageSize uint32) []byte {
	page := make([]byte, pageSize)
	binary.LittleEndian.PutUint32(page[checksumBytes:dataHeader], uint32(recordStart))
	copy(page[dataHeader:], bytes)
	return withChecksum(page)
}

func dataOfPage(page []byte) (recordStart int, bytes []byte, reason CorruptReason) {
	rest, reason := checked(page)
	if reason != notCorrupt {
		return 0, nil, reason
	}
	return int(binary.LittleEndian.Uint32(rest[:4])), rest[4:], notCorrupt
}

func factsOf(root *datamodel.ChunkRoot) datamodel.WriteOrderedFacts {
	facts, err := datamodel.DecodeWriteOrderedFacts(root.SchemeFacts)
	if err != nil {
		panic("the facts of a chunk root")
	}
	return facts
}

func setFacts(root *datamodel.ChunkRoot, facts *datamodel.WriteOrderedFacts) {
	root.SchemeFacts = facts.AppendTo(nil)
}

func DeadBytes(root *datamodel.ChunkRoot) uint64 {
	return factsOf(root).DeadBytes
}

func rangeOfSeqs(first uint64, last uint64) []byte {
	bytes := make([]byte, 16)
	binary.BigEndian.PutUint64(bytes[:8], first)
	binary.BigEndian.PutUint64(bytes[8:], last)
	return bytes
}

func WriteSeqRange(root *datamodel.ChunkRoot) (first uint64, last uint64) {
	if len(root.Range) != 16 {
		panic("the range of a chunk")
	}
	return binary.BigEndian.Uint64(root.Range[:8]), binary.BigEndian.Uint64(root.Range[8:])
}

func lenPrefixed(reader *datamodel.Reader, what string) []byte {
	body, err := reader.LenPrefixed()
	if err != nil {
		panic(what)
	}
	return body
}

func recordStarts(bytes []byte, first int) []int {
	var starts []int
	at := first
	for at < len(bytes) {
		starts = append(starts, at)
		rest := datamodel.Reader{Bytes: bytes[at:]}
		lenPrefixed(&rest, "a record of a blob")
		at = len(bytes) - rest.Len()
	}
	return starts
}

func writeSeqOfRecord(bytes []byte) uint64 {
	reader := datamodel.Reader{Bytes: bytes}
	writeSeq, _, _ := decodeRecord(lenPrefixed(&reader, "a record of a blob"))
	return writeSeq
}

func deadWriteSeq(body []byte) uint64 {
	reader := datamodel.Reader{Bytes: body[1:]}
	writeSeq, err := reader.Varint()
	if err != nil {
		panic("the write sequence of a dead record")
	}
	return writeSeq
}

func decodeRecord(body []byte) (writeSeq uint64, element datamodel.Element, live bool) {
	if body[0] == 0 {
		return deadWriteSeq(body), datamodel.Element{}, false
	}
	element, err := datamodel.DecodeElement(body)
	if err != nil {
		panic("an element of a blob")
	}
	return element.WriteSeq, element, true
}

func deadRecord(writeSeq uint64, bytes int) []byte {
	body := make([]byte, 1, bytes)
	body = datamodel.PutVarint(body, writeSeq)
	if len(body) > bytes {
		panic("a dead record fits its element")
	}
	return body[:bytes]
}

func dataCapacity(root *datamodel.ChunkRoot, head *datamodel.SeriesHead, pageSize uint32) (int, bool) {
	stated := *head
	stated.Elements = 0
	encoded := root.AppendTo(stated.AppendTo(nil))
	room := int(pageSize) - (rootHeader + len(encoded) + rootSpare)
	return room, room >= 0
}

func appendRecord(out []byte, element *datamodel.Element) []byte {
	return datamodel.PutLenPrefixed(out, element.AppendTo(nil))
}

func decodeElements(blob []byte) []datamodel.Element {
	items := datamodel.Reader{Bytes: blob}
	var elements []datamodel.Element
	for !items.IsEmpty() {
		body := lenPrefixed(&items, "a record of a blob")
		if _, element, live := decodeRecord(body); live {
			elements = append(elements, element)
		}
	}
	return elements
}

func ExtendGroupHash(hash []byte, elements []datamodel.Element) []byte {
	sum := make([]byte, 32)
	if hash != nil {
		if len(hash) != 32 {
			panic("a group hash of 32 bytes")
		}
		copy(sum, hash)
	}
	for at := range elements {
		added := elementHash(&elements[at])
		var carry uint16
		for i := range sum {
			total := uint16(sum[i]) + uint16(added[i]) + carry
			sum[i] = byte(total)
			carry = total >> 8
		}
	}
	return sum
}

func ReduceGroupHash(hash []byte, elements []datamodel.Element) []byte {
	if len(hash) != 32 {
		panic("a group hash of 32 bytes")
	}
	sum := make([]byte, 32)
	copy(sum, hash)
	for at := range elements {
		removed := elementHash(&elements[at])
		var borrow int16
		for i := range sum {
			total := int16(sum[i]) - int16(removed[i]) - borrow
			sum[i] = byte(total)
			borrow = 0
			if total < 0 {
				borrow = 1
			}
		}
	}
	return sum
}

func elementHash(element *datamodel.Element) [32]byte {
	metadata := sha256.Sum256(element.Metadata)
	value := sha256.Sum256(element.Value)
	var hashed [8 + 4 + 32 + 32]byte
	binary.LittleEndian.PutUint64(hashed[:8], element.Key.EntityID)
	binary.LittleEndian.PutUint32(hashed[8:12], element.Key.Version)
	copy(hashed[12:44], metadata[:])
	copy(hashed[44:], value[:])
	return sha256.Sum256(hashed[:])
}

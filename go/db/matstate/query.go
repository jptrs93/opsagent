package matstate

import (
	"os"
	"sort"

	"github.com/jptrs93/opsagent/go/datamodel"
)

type ChunkReader struct {
	Root     datamodel.ChunkRoot
	File     *os.File
	PageSize uint32
}

func (r *ChunkReader) ReadBlob() ([]byte, error) {
	return readBlob(&r.Root, r.File, r.PageSize)
}

func (r *ChunkReader) ReadElements() ([]datamodel.Element, error) {
	return readElements(&r.Root, r.File, r.PageSize)
}

func (r *ChunkReader) ReadWrittenIn(first uint64, last uint64) ([]datamodel.Element, error) {
	return readWrittenIn(&r.Root, r.File, r.PageSize, first, last)
}

func readElements(root *datamodel.ChunkRoot, file *os.File, pageSize uint32) ([]datamodel.Element, error) {
	blob, err := readBlob(root, file, pageSize)
	if err != nil {
		return nil, err
	}
	return decodeElements(blob), nil
}

func readBlob(root *datamodel.ChunkRoot, file *os.File, pageSize uint32) ([]byte, error) {
	inPages := int(root.ByteLength) - len(root.Data)
	blob := make([]byte, 0, root.ByteLength)
	for _, page := range root.DataExtPages {
		read, err := readAtPage(file, pageSize, page, int(pageSize))
		if err != nil {
			return nil, err
		}
		_, bytes, reason := dataOfPage(read)
		if reason != notCorrupt {
			return nil, &Corrupt{Page: page, Reason: reason}
		}
		byteLength := min(inPages, len(bytes))
		blob = append(blob, bytes[:byteLength]...)
		inPages -= byteLength
	}
	return append(blob, root.Data...), nil
}

func readWrittenIn(root *datamodel.ChunkRoot, file *os.File, pageSize uint32, first uint64, last uint64) ([]datamodel.Element, error) {
	parts := newParts(root, file, pageSize)
	records, err := recordsWrittenIn(parts, first, last)
	if err != nil {
		return nil, err
	}
	var elements []datamodel.Element
	for at := range records {
		if records[at].live {
			elements = append(elements, records[at].element)
		}
	}
	return elements, nil
}

type record struct {
	at        int
	bodyAt    int
	bodyBytes int
	element   datamodel.Element
	live      bool
}

func recordsWrittenIn(parts *parts, first uint64, last uint64) ([]record, error) {
	root := parts.root
	facts := factsOf(root)
	firstWriteSeqs := facts.FirstWriteSeqs
	fromPage := sort.Search(len(firstWriteSeqs), func(at int) bool { return firstWriteSeqs[at] >= first })
	toPage := sort.Search(len(firstWriteSeqs), func(at int) bool { return firstWriteSeqs[at] > last })

	start := -1
	for number := max(fromPage-1, 0); number < toPage; number++ {
		page, err := parts.page(number)
		if err != nil {
			return nil, err
		}
		if page.recordStart < int(parts.pageSize) {
			start = number*parts.inAPage + page.recordStart - dataHeader
			break
		}
	}
	end := toPage * parts.inAPage
	if toPage == len(firstWriteSeqs) {
		if start < 0 {
			start = parts.inPages + int(facts.DataRecordStart)
		}
		end = int(root.ByteLength)
	}
	if start < 0 {
		return nil, nil
	}

	var records []record
	for at := start; at < end; {
		prefix, err := parts.bytes(at, min(at+10, int(root.ByteLength)))
		if err != nil {
			return nil, err
		}
		length := datamodel.Reader{Bytes: prefix}
		bodyBytes, err := length.Varint()
		if err != nil {
			panic("a record of a blob")
		}
		bodyAt := at + len(prefix) - length.Len()
		body, err := parts.bytes(bodyAt, bodyAt+int(bodyBytes))
		if err != nil {
			return nil, err
		}
		writeSeq, element, live := decodeRecord(body)
		found := record{at: at, bodyAt: bodyAt, bodyBytes: int(bodyBytes), element: element, live: live}
		at = bodyAt + int(bodyBytes)
		if writeSeq > last {
			break
		}
		if writeSeq >= first {
			records = append(records, found)
		}
	}
	return records, nil
}

type parts struct {
	root     *datamodel.ChunkRoot
	file     *os.File
	pageSize uint32
	inAPage  int
	inPages  int
	read     map[int]*dataPageRead
}

type dataPageRead struct {
	recordStart int
	page        []byte
}

func newParts(root *datamodel.ChunkRoot, file *os.File, pageSize uint32) *parts {
	return &parts{
		root:     root,
		file:     file,
		pageSize: pageSize,
		inAPage:  int(pageSize) - dataHeader,
		inPages:  int(root.ByteLength) - len(root.Data),
		read:     make(map[int]*dataPageRead),
	}
}

func (p *parts) page(number int) (*dataPageRead, error) {
	if read, held := p.read[number]; held {
		return read, nil
	}
	page := p.root.DataExtPages[number]
	bytes, err := readAtPage(p.file, p.pageSize, page, int(p.pageSize))
	if err != nil {
		return nil, err
	}
	recordStart, _, reason := dataOfPage(bytes)
	if reason != notCorrupt {
		return nil, &Corrupt{Page: page, Reason: reason}
	}
	read := &dataPageRead{recordStart: recordStart, page: bytes}
	p.read[number] = read
	return read, nil
}

// The bytes are of a page that was read, or of the root, where they are in
// one of the two. A caller does not change them.
func (p *parts) bytes(from int, to int) ([]byte, error) {
	if from >= p.inPages {
		return p.root.Data[from-p.inPages : to-p.inPages], nil
	}
	inPage := func(at int) int { return dataHeader + at%p.inAPage }
	endOfPage := (from/p.inAPage + 1) * p.inAPage
	if to <= min(endOfPage, p.inPages) {
		read, err := p.page(from / p.inAPage)
		if err != nil {
			return nil, err
		}
		return read.page[inPage(from) : inPage(from)+to-from], nil
	}
	bytes := make([]byte, 0, to-from)
	for at := from; at < min(to, p.inPages); {
		end := min(to, p.inPages, (at/p.inAPage+1)*p.inAPage)
		read, err := p.page(at / p.inAPage)
		if err != nil {
			return nil, err
		}
		bytes = append(bytes, read.page[inPage(at):inPage(at)+end-at]...)
		at = end
	}
	if to > p.inPages {
		bytes = append(bytes, p.root.Data[:to-p.inPages]...)
	}
	return bytes, nil
}

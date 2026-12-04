// Package blockfile is the frame of a file of blocks: a sequence of records,
// each one block.
//
//	version  1 byte
//	length   4 bytes, little endian: the bytes of the payload
//	checksum 4 bytes, little endian: CRC-32C of the payload
//	payload
//
// The package does not read a payload.
package blockfile

import (
	"bufio"
	"encoding/binary"
	"errors"
	"fmt"
	"hash/crc32"
	"io"
	"math"
)

const (
	Version    = 1
	headerSize = 9
)

var castagnoli = crc32.MakeTable(crc32.Castagnoli)

// RecordSize is the bytes of a record whose payload has payloadSize bytes.
func RecordSize(payloadSize int) int { return headerSize + payloadSize }

// WriteRecord writes one record and returns the bytes it wrote.
func WriteRecord(w io.Writer, payload []byte) (int, error) {
	if len(payload) > math.MaxUint32 {
		return 0, fmt.Errorf("a record of %d bytes is over the size a frame states", len(payload))
	}
	header := make([]byte, headerSize)
	header[0] = Version
	binary.LittleEndian.PutUint32(header[1:], uint32(len(payload)))
	binary.LittleEndian.PutUint32(header[5:], crc32.Checksum(payload, castagnoli))
	if n, err := w.Write(header); err != nil {
		return n, err
	}
	n, err := w.Write(payload)
	return headerSize + n, err
}

type Reader struct {
	r *bufio.Reader
	n int
}

func NewReader(r io.Reader) *Reader { return &Reader{r: bufio.NewReader(r)} }

// Next returns the payload of the next record, and io.EOF after the last. A
// file that ends inside a record, a version it does not know and a payload
// that does not match its checksum are errors.
func (r *Reader) Next() ([]byte, error) {
	header := make([]byte, headerSize)
	if _, err := io.ReadFull(r.r, header); err != nil {
		if errors.Is(err, io.EOF) {
			return nil, io.EOF
		}
		return nil, fmt.Errorf("record %d: the file ends inside its frame", r.n+1)
	}
	r.n++
	if header[0] != Version {
		return nil, fmt.Errorf("record %d: frame version %d", r.n, header[0])
	}
	payload := make([]byte, binary.LittleEndian.Uint32(header[1:]))
	if _, err := io.ReadFull(r.r, payload); err != nil {
		return nil, fmt.Errorf("record %d: the file ends inside its payload", r.n)
	}
	if sum := crc32.Checksum(payload, castagnoli); sum != binary.LittleEndian.Uint32(header[5:]) {
		return nil, fmt.Errorf("record %d: the payload does not match its checksum", r.n)
	}
	return payload, nil
}

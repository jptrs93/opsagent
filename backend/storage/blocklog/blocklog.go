// Package blocklog writes and recovers the block log files of the Rust
// primary. docs/engineering/block-log-appender.md states the format and
// rust/crates/blocklog is the implementation it matches byte for byte.
package blocklog

import (
	"bytes"
	"crypto/rand"
	"encoding/binary"
	"errors"
	"fmt"
	"hash/crc32"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
)

const (
	headerLen  = 10
	overhead   = headerLen + 4
	entryLen   = 32 + 8
	MaxRecords = 1023
	ChunkBytes = 128 << 20

	outerFormat = 0
)

var (
	magic      = []byte("BLKGROUP")
	castagnoli = crc32.MakeTable(crc32.Castagnoli)

	ErrDamaged = errors.New("block log: damaged")
	errTorn    = errors.New("block log: incomplete group")
)

type TenantID = [32]byte

type Record struct {
	Tenant  TenantID
	Seq     uint64
	Version uint16
	Payload []byte
}

func frame(version uint16, payload []byte) []byte {
	out := make([]byte, headerLen, overhead+len(payload))
	binary.LittleEndian.PutUint16(out, version)
	binary.LittleEndian.PutUint32(out[2:], uint32(len(payload)))
	binary.LittleEndian.PutUint32(out[6:], crc32.Checksum(out[:6], castagnoli))
	out = append(out, payload...)
	return binary.LittleEndian.AppendUint32(out, crc32.Checksum(payload, castagnoli))
}

func outerHeader(records []Record) []byte {
	body := make([]byte, 0, len(magic)+entryLen*len(records))
	body = append(body, magic...)
	for _, r := range records {
		body = append(body, r.Tenant[:]...)
		body = binary.LittleEndian.AppendUint64(body, r.Seq)
	}
	return frame(outerFormat, body)
}

func damaged(reason string) error { return fmt.Errorf("%w: %s", ErrDamaged, reason) }

// readFrame takes the bytes left in the file so that a corrupt length never
// sizes an allocation.
func readFrame(in io.Reader, available int64) ([]byte, error) {
	head := make([]byte, headerLen)
	if _, err := io.ReadFull(in, head); err != nil {
		return nil, tornIfShort(err)
	}
	if crc32.Checksum(head[:6], castagnoli) != binary.LittleEndian.Uint32(head[6:]) {
		return nil, damaged("bad frame header checksum")
	}
	n := int64(binary.LittleEndian.Uint32(head[2:6]))
	if n+overhead > available {
		return nil, errTorn
	}
	out := make([]byte, n+overhead)
	copy(out, head)
	if _, err := io.ReadFull(in, out[headerLen:]); err != nil {
		return nil, tornIfShort(err)
	}
	if crc32.Checksum(out[headerLen:headerLen+n], castagnoli) != binary.LittleEndian.Uint32(out[headerLen+n:]) {
		return nil, damaged("bad frame payload checksum")
	}
	return out, nil
}

func tornIfShort(err error) error {
	if errors.Is(err, io.EOF) || errors.Is(err, io.ErrUnexpectedEOF) {
		return errTorn
	}
	return err
}

type entry struct {
	tenant TenantID
	seq    uint64
}

func entries(header []byte) ([]entry, error) {
	body := header[headerLen : len(header)-4]
	if !bytes.HasPrefix(body, magic) {
		return nil, damaged("missing outer header magic")
	}
	if binary.LittleEndian.Uint16(header) != outerFormat {
		return nil, errors.New("block log: unknown outer header format")
	}
	body = body[len(magic):]
	if len(body) == 0 || len(body)%entryLen != 0 {
		return nil, damaged("invalid outer header entries")
	}
	out := make([]entry, len(body)/entryLen)
	for i := range out {
		e := body[i*entryLen:]
		out[i] = entry{tenant: TenantID(e[:32]), seq: binary.LittleEndian.Uint64(e[32:entryLen])}
	}
	return out, nil
}

type location struct {
	file   *os.File
	offset int64
	len    int
}

type Log struct {
	ID [16]byte

	dir        string
	lock       *os.File
	chunk      uint64
	file       *os.File
	end        int64
	chunkBytes int64
	files      []*os.File
	index      map[TenantID][]location
	failed     bool
}

func chunkPath(dir string, chunk uint64) string {
	return filepath.Join(dir, fmt.Sprintf("%020d.log", chunk))
}

func syncDir(dir string) error {
	d, err := os.Open(dir)
	if err != nil {
		return err
	}
	defer d.Close()
	return d.Sync()
}

func createChunk(dir string, chunk uint64) (*os.File, error) {
	f, err := os.OpenFile(chunkPath(dir, chunk), os.O_CREATE|os.O_EXCL|os.O_RDWR, 0o600)
	if err != nil {
		return nil, err
	}
	return f, syncDir(dir)
}

func physicalID(dir string) ([16]byte, error) {
	var id [16]byte
	path := filepath.Join(dir, "log.id")
	b, err := os.ReadFile(path)
	if err == nil {
		if len(b) != len(id) {
			return id, damaged("bad physical log ID")
		}
		return [16]byte(b), nil
	}
	if !errors.Is(err, os.ErrNotExist) {
		return id, err
	}
	rand.Read(id[:])
	tmp := path + ".tmp"
	f, err := os.OpenFile(tmp, os.O_CREATE|os.O_TRUNC|os.O_WRONLY, 0o600)
	if err != nil {
		return id, err
	}
	if _, err = f.Write(id[:]); err == nil {
		err = f.Sync()
	}
	f.Close()
	if err != nil {
		return id, err
	}
	if err = os.Rename(tmp, path); err != nil {
		return id, err
	}
	return id, syncDir(dir)
}

// Open takes an existing directory, holds its writer lock and recovers the
// complete groups. An incomplete last group of the active chunk is cut off.
func Open(dir string, chunkBytes int64) (*Log, error) {
	lock, err := os.OpenFile(filepath.Join(dir, "writer.lock"), os.O_CREATE|os.O_WRONLY, 0o600)
	if err != nil {
		return nil, err
	}
	if err = syscall.Flock(int(lock.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); err != nil {
		lock.Close()
		return nil, fmt.Errorf("block log: another writer holds %s: %w", dir, err)
	}
	l := &Log{dir: dir, lock: lock, chunkBytes: chunkBytes, index: map[TenantID][]location{}}
	if l.ID, err = physicalID(dir); err == nil {
		err = l.recover()
	}
	if err != nil {
		l.Close()
		return nil, err
	}
	return l, nil
}

func (l *Log) Close() {
	for _, f := range l.files {
		f.Close()
	}
	l.lock.Close()
}

func (l *Log) recover() error {
	names, err := os.ReadDir(l.dir)
	if err != nil {
		return err
	}
	var chunks []uint64
	for _, e := range names {
		stem, ok := strings.CutSuffix(e.Name(), ".log")
		if !ok {
			continue
		}
		id, err := strconv.ParseUint(stem, 10, 64)
		if err != nil || filepath.Base(chunkPath(l.dir, id)) != e.Name() {
			return damaged("invalid chunk name")
		}
		chunks = append(chunks, id)
	}
	sort.Slice(chunks, func(i, j int) bool { return chunks[i] < chunks[j] })
	if len(chunks) == 0 {
		f, err := createChunk(l.dir, 1)
		if err != nil {
			return err
		}
		l.chunk, l.file, l.files = 1, f, []*os.File{f}
		return nil
	}
	last := chunks[len(chunks)-1]
	if chunks[0] != 1 || last != uint64(len(chunks)) {
		return damaged("missing log chunk")
	}
	for chunk := uint64(1); chunk < last; chunk++ {
		f, err := os.Open(chunkPath(l.dir, chunk))
		if err != nil {
			return err
		}
		l.files = append(l.files, f)
		end, err := l.scan(f, false)
		if err != nil {
			return err
		}
		if end == 0 {
			return damaged("empty closed chunk")
		}
	}
	f, err := os.OpenFile(chunkPath(l.dir, last), os.O_RDWR, 0)
	if err != nil {
		return err
	}
	l.files = append(l.files, f)
	// An interrupted roll can leave the new chunk visible before its
	// directory entry is durable.
	if err = syncDir(l.dir); err != nil {
		return err
	}
	end, err := l.scan(f, true)
	if err != nil {
		return err
	}
	l.chunk, l.file, l.end = last, f, end
	return nil
}

type group struct {
	header  []byte
	entries []entry
	lens    []int
	len     int64
}

func readGroup(in io.Reader, available int64) (group, error) {
	var g group
	var err error
	if g.header, err = readFrame(in, available); err != nil {
		return g, err
	}
	if g.entries, err = entries(g.header); err != nil {
		return g, err
	}
	g.len = int64(len(g.header))
	for range g.entries {
		record, err := readFrame(in, available-g.len)
		if err != nil {
			return g, err
		}
		g.lens = append(g.lens, len(record))
		g.len += int64(len(record))
	}
	return g, nil
}

func (l *Log) scan(f *os.File, active bool) (int64, error) {
	info, err := f.Stat()
	if err != nil {
		return 0, err
	}
	size := info.Size()
	var end, lastStart int64 = 0, -1
	for end < size {
		in := io.NewSectionReader(f, end, size-end)
		g, err := readGroup(in, size-end)
		if err != nil {
			if !errors.Is(err, ErrDamaged) && !errors.Is(err, errTorn) {
				return 0, err
			}
			if !active {
				return 0, damaged("incomplete group in a closed chunk")
			}
			later, err := laterHeader(f, end, size)
			if err != nil {
				return 0, err
			}
			if later {
				return 0, damaged("damaged group followed by another outer header")
			}
			if err = f.Truncate(end); err != nil {
				return 0, err
			}
			if err = f.Sync(); err != nil {
				return 0, err
			}
			break
		}
		offset := end + int64(len(g.header))
		for i, e := range g.entries {
			records := l.index[e.tenant]
			if e.seq != uint64(len(records))+1 {
				return 0, damaged("tenant sequence gap or duplicate")
			}
			l.index[e.tenant] = append(records, location{file: f, offset: offset, len: g.lens[i]})
			offset += int64(g.lens[i])
		}
		lastStart = end
		end += g.len
	}
	if active && lastStart >= 0 {
		// A process crash can leave the whole last group in the page cache
		// alone. It is written again before any reader is told it survived.
		buf := make([]byte, end-lastStart)
		if _, err = f.ReadAt(buf, lastStart); err != nil {
			return 0, err
		}
		if _, err = f.WriteAt(buf, lastStart); err != nil {
			return 0, err
		}
		if err = f.Sync(); err != nil {
			return 0, err
		}
	}
	return end, nil
}

// laterHeader runs after a failed read alone. The length of the failed frame
// cannot be trusted, so the search is for the next outer header that passes
// its own checksums.
func laterHeader(f *os.File, start, size int64) (bool, error) {
	rest := make([]byte, size-start)
	if _, err := f.ReadAt(rest, start); err != nil {
		return false, err
	}
	from := headerLen + 1
	for {
		i := bytes.Index(rest[min(from, len(rest)):], magic)
		if i < 0 {
			return false, nil
		}
		at := from + i - headerLen
		header, err := readFrame(bytes.NewReader(rest[at:]), int64(len(rest)-at))
		if err == nil {
			if _, err = entries(header); err == nil {
				return true, nil
			}
		}
		from += i + 1
	}
}

func (l *Log) Head(tenant TenantID) uint64 { return uint64(len(l.index[tenant])) }

func (l *Log) Tenants() []TenantID {
	out := make([]TenantID, 0, len(l.index))
	for t := range l.index {
		out = append(out, t)
	}
	return out
}

func (l *Log) Get(tenant TenantID, seq uint64) (version uint16, payload []byte, err error) {
	records := l.index[tenant]
	if seq == 0 || seq > uint64(len(records)) {
		return 0, nil, fmt.Errorf("block log: block %d outside the durable log", seq)
	}
	at := records[seq-1]
	buf := make([]byte, at.len)
	if _, err = at.file.ReadAt(buf, at.offset); err != nil {
		return 0, nil, err
	}
	n := len(buf) - overhead
	if crc32.Checksum(buf[:6], castagnoli) != binary.LittleEndian.Uint32(buf[6:]) ||
		binary.LittleEndian.Uint32(buf[2:6]) != uint32(n) ||
		crc32.Checksum(buf[headerLen:headerLen+n], castagnoli) != binary.LittleEndian.Uint32(buf[headerLen+n:]) {
		return 0, nil, damaged("corrupt indexed frame")
	}
	return binary.LittleEndian.Uint16(buf), buf[headerLen : headerLen+n], nil
}

// Append writes the records as one group with one write and one sync. After
// an error the log is unusable until it is opened again.
func (l *Log) Append(records []Record) error {
	if l.failed {
		return errors.New("block log: requires recovery")
	}
	if len(records) == 0 || len(records) > MaxRecords {
		return errors.New("block log: invalid number of records in a group")
	}
	heads := map[TenantID]uint64{}
	for _, r := range records {
		head, ok := heads[r.Tenant]
		if !ok {
			head = l.Head(r.Tenant)
		}
		if r.Seq != head+1 {
			return fmt.Errorf("block log: block %d does not follow %d", r.Seq, head)
		}
		heads[r.Tenant] = r.Seq
	}
	header := outerHeader(records)
	buf := header
	lens := make([]int, len(records))
	for i, r := range records {
		framed := frame(r.Version, r.Payload)
		lens[i] = len(framed)
		buf = append(buf, framed...)
	}
	l.failed = true
	if l.end != 0 && l.end+int64(len(buf)) > l.chunkBytes {
		f, err := createChunk(l.dir, l.chunk+1)
		if err != nil {
			return err
		}
		l.chunk, l.file, l.end = l.chunk+1, f, 0
		l.files = append(l.files, f)
	}
	if _, err := l.file.WriteAt(buf, l.end); err != nil {
		return err
	}
	if err := l.file.Sync(); err != nil {
		return err
	}
	offset := l.end + int64(len(header))
	for i, r := range records {
		l.index[r.Tenant] = append(l.index[r.Tenant], location{file: l.file, offset: offset, len: lens[i]})
		offset += int64(lens[i])
	}
	l.end = offset
	l.failed = false
	return nil
}

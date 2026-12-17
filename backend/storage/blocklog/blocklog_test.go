package blocklog

import (
	"bytes"
	"encoding/hex"
	"errors"
	"os"
	"testing"
)

func tenant(b byte) TenantID {
	var t TenantID
	for i := range t {
		t[i] = b
	}
	return t
}

func record(t byte, seq uint64) Record {
	return Record{Tenant: tenant(t), Seq: seq, Version: uint16(t), Payload: []byte{t, byte(seq)}}
}

func open(t *testing.T, dir string, chunkBytes int64) *Log {
	t.Helper()
	l, err := Open(dir, chunkBytes)
	if err != nil {
		t.Fatal(err)
	}
	return l
}

func appendAll(t *testing.T, l *Log, groups ...[]Record) {
	t.Helper()
	for _, g := range groups {
		if err := l.Append(g); err != nil {
			t.Fatal(err)
		}
	}
}

func payload(t *testing.T, l *Log, tn byte, seq uint64) []byte {
	t.Helper()
	_, p, err := l.Get(tenant(tn), seq)
	if err != nil {
		t.Fatal(err)
	}
	return p
}

// The Rust test go_log_bytes in rust/crates/blocklog/tests/go_vectors.rs
// writes the same groups and checks the same file.
func TestBytesMatchTheRustLog(t *testing.T) {
	dir := t.TempDir()
	l := open(t, dir, ChunkBytes)
	appendAll(t, l, []Record{record(2, 1), record(1, 1), record(2, 2)}, []Record{record(1, 2)})
	l.Close()
	got, err := os.ReadFile(chunkPath(dir, 1))
	if err != nil {
		t.Fatal(err)
	}
	want, err := os.ReadFile("testdata/rust-chunk.hex")
	if err != nil {
		t.Fatal(err)
	}
	if hex.EncodeToString(got) != string(bytes.TrimSpace(want)) {
		t.Fatalf("chunk bytes differ from the Rust log:\n%s", hex.EncodeToString(got))
	}
}

func TestRollsBetweenGroupsAndRebuildsTheIndex(t *testing.T) {
	dir := t.TempDir()
	l := open(t, dir, 1)
	if _, err := Open(dir, 1); err == nil {
		t.Fatal("a second writer opened the log")
	}
	appendAll(t, l, []Record{record(2, 1), record(1, 1), record(2, 2)})
	if got := payload(t, l, 2, 2); !bytes.Equal(got, []byte{2, 2}) {
		t.Fatalf("payload %v", got)
	}
	if err := l.Append([]Record{record(2, 4)}); err == nil {
		t.Fatal("a gap was accepted")
	}
	if l.Head(tenant(2)) != 2 {
		t.Fatalf("head %d", l.Head(tenant(2)))
	}
	appendAll(t, l, []Record{record(1, 2)})
	if _, err := os.Stat(chunkPath(dir, 2)); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(chunkPath(dir, 3)); err == nil {
		t.Fatal("a third chunk exists")
	}
	l.Close()

	l = open(t, dir, 4096)
	defer l.Close()
	if l.Head(tenant(2)) != 2 || l.Head(tenant(1)) != 2 {
		t.Fatalf("heads %d %d", l.Head(tenant(2)), l.Head(tenant(1)))
	}
	version, _, err := l.Get(tenant(1), 2)
	if err != nil || version != 1 {
		t.Fatalf("version %d, %v", version, err)
	}
	appendAll(t, l, []Record{record(1, 3)})
	if got := payload(t, l, 1, 3); !bytes.Equal(got, []byte{1, 3}) {
		t.Fatalf("payload %v", got)
	}
	if got := payload(t, l, 2, 1); !bytes.Equal(got, []byte{2, 1}) {
		t.Fatalf("payload %v", got)
	}
}

func twoGroups(t *testing.T) (dir string, first int64, whole []byte) {
	t.Helper()
	dir = t.TempDir()
	l := open(t, dir, ChunkBytes)
	appendAll(t, l, []Record{record(1, 1), record(2, 1)})
	first = l.end
	appendAll(t, l, []Record{record(1, 2), record(2, 2), record(1, 3)})
	l.Close()
	whole, err := os.ReadFile(chunkPath(dir, 1))
	if err != nil {
		t.Fatal(err)
	}
	return dir, first, whole
}

func TestAGroupCutAtAnyByteIsDroppedWhole(t *testing.T) {
	dir, first, whole := twoGroups(t)
	for cut := first; cut < int64(len(whole)); cut++ {
		if err := os.WriteFile(chunkPath(dir, 1), whole[:cut], 0o600); err != nil {
			t.Fatal(err)
		}
		l := open(t, dir, ChunkBytes)
		if l.Head(tenant(1)) != 1 || l.Head(tenant(2)) != 1 || l.end != first {
			t.Fatalf("cut at %d: heads %d %d, end %d", cut, l.Head(tenant(1)), l.Head(tenant(2)), l.end)
		}
		appendAll(t, l, []Record{record(1, 2)})
		l.Close()
		l = open(t, dir, ChunkBytes)
		if got := payload(t, l, 1, 2); !bytes.Equal(got, []byte{1, 2}) {
			t.Fatalf("cut at %d: payload %v", cut, got)
		}
		l.Close()
	}
}

func TestAFlippedByteInTheLastGroupDropsIt(t *testing.T) {
	dir, first, whole := twoGroups(t)
	for at := first; at < int64(len(whole)); at++ {
		damagedBytes := bytes.Clone(whole)
		damagedBytes[at] ^= 0x40
		if err := os.WriteFile(chunkPath(dir, 1), damagedBytes, 0o600); err != nil {
			t.Fatal(err)
		}
		l, err := Open(dir, ChunkBytes)
		if err != nil {
			t.Fatalf("flip at %d: %v", at, err)
		}
		if l.Head(tenant(1)) != 1 || l.end != first {
			t.Fatalf("flip at %d: head %d, end %d", at, l.Head(tenant(1)), l.end)
		}
		l.Close()
	}
}

func TestDamageBeforeAnotherGroupStopsTheOpen(t *testing.T) {
	dir, first, whole := twoGroups(t)
	for at := int64(0); at < first; at++ {
		damagedBytes := bytes.Clone(whole)
		damagedBytes[at] ^= 0x40
		if err := os.WriteFile(chunkPath(dir, 1), damagedBytes, 0o600); err != nil {
			t.Fatal(err)
		}
		if _, err := Open(dir, ChunkBytes); !errors.Is(err, ErrDamaged) {
			t.Fatalf("flip at %d: %v", at, err)
		}
		if got, _ := os.ReadFile(chunkPath(dir, 1)); len(got) != len(whole) {
			t.Fatalf("flip at %d: the file was cut to %d bytes", at, len(got))
		}
	}
}

func TestAClosedChunkIsReadStrictly(t *testing.T) {
	dir := t.TempDir()
	l := open(t, dir, 1)
	appendAll(t, l, []Record{record(1, 1)}, []Record{record(1, 2)})
	l.Close()
	whole, err := os.ReadFile(chunkPath(dir, 1))
	if err != nil {
		t.Fatal(err)
	}
	if err = os.WriteFile(chunkPath(dir, 1), whole[:len(whole)-1], 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err = Open(dir, 1); !errors.Is(err, ErrDamaged) {
		t.Fatalf("a cut closed chunk opened: %v", err)
	}
	if err = os.Remove(chunkPath(dir, 1)); err != nil {
		t.Fatal(err)
	}
	if _, err = Open(dir, 1); !errors.Is(err, ErrDamaged) {
		t.Fatalf("a missing chunk opened: %v", err)
	}
}

func TestTheLogIDIsKept(t *testing.T) {
	dir := t.TempDir()
	l := open(t, dir, ChunkBytes)
	id := l.ID
	l.Close()
	l = open(t, dir, ChunkBytes)
	defer l.Close()
	if l.ID != id || id == [16]byte{} {
		t.Fatalf("id %x then %x", id, l.ID)
	}
}

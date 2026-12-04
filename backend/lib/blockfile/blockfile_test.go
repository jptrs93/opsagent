package blockfile

import (
	"bytes"
	"errors"
	"io"
	"testing"
)

func TestRecordsReadBackAsWritten(t *testing.T) {
	var file bytes.Buffer
	payloads := [][]byte{[]byte("one"), {}, bytes.Repeat([]byte{7}, 70_000)}
	written := 0
	for _, p := range payloads {
		n, err := WriteRecord(&file, p)
		if err != nil {
			t.Fatal(err)
		}
		written += n
	}
	if written != file.Len() {
		t.Fatalf("WriteRecord counted %d bytes of %d", written, file.Len())
	}
	r := NewReader(bytes.NewReader(file.Bytes()))
	for i, want := range payloads {
		got, err := r.Next()
		if err != nil || !bytes.Equal(got, want) {
			t.Fatalf("record %d: %d bytes, %v", i+1, len(got), err)
		}
	}
	if _, err := r.Next(); !errors.Is(err, io.EOF) {
		t.Fatalf("after the last record: %v", err)
	}
}

func TestAFileThatIsCutOrChangedIsRefused(t *testing.T) {
	var file bytes.Buffer
	if _, err := WriteRecord(&file, []byte("payload")); err != nil {
		t.Fatal(err)
	}
	whole := file.Bytes()
	changed := bytes.Clone(whole)
	changed[len(changed)-1] ^= 1
	versioned := bytes.Clone(whole)
	versioned[0] = 9
	for name, b := range map[string][]byte{"cut in the frame": whole[:4], "cut in the payload": whole[:len(whole)-2], "changed": changed, "another version": versioned} {
		if _, err := NewReader(bytes.NewReader(b)).Next(); err == nil || errors.Is(err, io.EOF) {
			t.Fatalf("%s: %v", name, err)
		}
	}
}

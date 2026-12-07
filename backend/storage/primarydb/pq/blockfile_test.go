package pq

import (
	"bytes"
	"context"
	"io"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/blockfile"
)

func blockFilesForTest(t *testing.T) (dbPath string, last int64, files [][]byte) {
	t.Helper()
	dbPath = filepath.Join(t.TempDir(), "primary.db")
	q := openForTest(dbPath)
	defer q.Close()
	stateForTest(t, q)
	ctx := context.Background()
	last, err := q.LastBlockSeq(ctx)
	if err != nil || last < 6 {
		t.Fatalf("the fixture holds %d blocks, %v", last, err)
	}
	for from := int64(1); from <= last; {
		var file bytes.Buffer
		wrote, err := q.WriteBlocks(ctx, &file, from, last, 1)
		if err != nil || wrote != from {
			t.Fatalf("a file cut at one byte holds blocks %d to %d, %v", from, wrote, err)
		}
		files = append(files, file.Bytes())
		from = wrote + 1
	}
	return dbPath, last, files
}

func readFilesForTest(files ...[]byte) func(func(io.Reader) error) error {
	return func(appendFile func(io.Reader) error) error {
		for _, f := range files {
			if err := appendFile(bytes.NewReader(f)); err != nil {
				return err
			}
		}
		return nil
	}
}

// A database made from the files of a log holds the rows of the log and of
// the entity tables that the writes made, and the log verifies.
func TestADatabaseMadeFromBlockFilesHoldsWhatTheWritesMade(t *testing.T) {
	dbPath, last, files := blockFilesForTest(t)
	ctx := context.Background()
	q := Open(dbPath)
	var whole, overlap bytes.Buffer
	if wrote, err := q.WriteBlocks(ctx, &whole, 1, last, 0); err != nil || wrote != last {
		t.Fatalf("a file with no size limit ends at block %d of %d, %v", wrote, last, err)
	}
	if _, err := q.WriteBlocks(ctx, &overlap, 2, 4, 0); err != nil {
		t.Fatal(err)
	}
	if _, err := q.WriteBlocks(ctx, io.Discard, last, last+1, 0); err == nil {
		t.Fatal("a range past the last block was written")
	}
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	tables := append(append([]string{}, logTablesForTest...), entityTablesForTest...)
	want := dumpTablesForTest(t, dbPath, tables)
	for name, read := range map[string]func(func(io.Reader) error) error{
		"a file for each block": readFilesForTest(files...),
		"one file":              readFilesForTest(whole.Bytes()),
		"files that overlap":    readFilesForTest(files[0], files[1], files[2], overlap.Bytes(), whole.Bytes()),
	} {
		restored := filepath.Join(t.TempDir(), "primary.db")
		if got, err := CreateFromBlocks(ctx, restored, read); err != nil || got != last {
			t.Fatalf("%s: the database ends at block %d of %d, %v", name, got, last, err)
		}
		if differ := differingTablesForTest(want, dumpTablesForTest(t, restored, tables)); len(differ) != 0 {
			t.Fatalf("%s: the database differs from the one the writes made in %v", name, differ)
		}
		q := Open(restored)
		if err := q.VerifyLog(ctx); err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if err := q.Close(); err != nil {
			t.Fatal(err)
		}
	}
}

// The size of the log is the bytes of a file that holds every block. A
// database made from files of the log holds the same size, and a database
// that holds no size is measured when it is opened.
func TestTheSizeOfTheLogIsTheBytesOfAFileOfEveryBlock(t *testing.T) {
	dbPath, last, files := blockFilesForTest(t)
	ctx := context.Background()
	sizeOf := func(path string) int64 {
		t.Helper()
		q := Open(path)
		defer q.Close()
		size, err := q.LogBytes(ctx)
		if err != nil {
			t.Fatal(err)
		}
		return size
	}
	q := Open(dbPath)
	var whole bytes.Buffer
	if _, err := q.WriteBlocks(ctx, &whole, 1, last, 0); err != nil {
		t.Fatal(err)
	}
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	want := int64(whole.Len())
	if got := sizeOf(dbPath); got != want {
		t.Fatalf("the log is %d bytes and a file of its %d blocks is %d", got, last, want)
	}
	restored := filepath.Join(t.TempDir(), "primary.db")
	if _, err := CreateFromBlocks(ctx, restored, readFilesForTest(files...)); err != nil {
		t.Fatal(err)
	}
	if got := sizeOf(restored); got != want {
		t.Fatalf("the log of a database made from files is %d bytes, want %d", got, want)
	}
	execForTest(t, dbPath, `DELETE FROM log_size`)
	if got := sizeOf(dbPath); got != want {
		t.Fatalf("a database that held no size was measured as %d bytes, want %d", got, want)
	}
}

func TestBlockFilesWithAGapOrAChangedBlockAreRefused(t *testing.T) {
	_, _, files := blockFilesForTest(t)
	ctx := context.Background()
	record, err := blockfile.NewReader(bytes.NewReader(files[2])).Next()
	if err != nil {
		t.Fatal(err)
	}
	b, err := decodeBlockRecord(record)
	if err != nil {
		t.Fatal(err)
	}
	changed := false
	for _, events := range b.events {
		for _, e := range events {
			e.header.AuthorTime++
			changed = true
		}
	}
	var tampered bytes.Buffer
	if _, err := blockfile.WriteRecord(&tampered, encodeBlockRecord(b)); err != nil || !changed {
		t.Fatalf("block 3 holds no event to change, %v", err)
	}
	for name, c := range map[string]struct {
		read func(func(io.Reader) error) error
		want string
	}{
		"a gap":           {readFilesForTest(files[0], files[1], files[3]), "block 4 follows block 2"},
		"a changed block": {readFilesForTest(files[0], files[1], tampered.Bytes()), "block 3: the seal of"},
		"no file":         {readFilesForTest(), "the files hold no block"},
	} {
		if _, err := CreateFromBlocks(ctx, filepath.Join(t.TempDir(), "primary.db"), c.read); err == nil || !strings.Contains(err.Error(), c.want) {
			t.Fatalf("%s: %v", name, err)
		}
	}
}

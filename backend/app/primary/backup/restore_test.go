package backup

import (
	"context"
	"io"
	"net/netip"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq/pqtest"
)

type logSource struct{ q *pq.Queries }

func (s logSource) LastBlockSeq() int64 {
	last, err := s.q.LastBlockSeq(context.Background())
	if err != nil {
		panic(err)
	}
	return last
}

func (s logSource) WriteBlocks(ctx context.Context, w io.Writer, from, to, stopAtSize int64) (int64, error) {
	return s.q.WriteBlocks(ctx, w, from, to, stopAtSize)
}

func writeSpacesForTest(t *testing.T, q *pq.Queries, from, n uint64) {
	t.Helper()
	ctx := context.Background()
	for id := from; id < from+n; id++ {
		last, err := q.LastBlock(ctx)
		if err != nil {
			t.Fatal(err)
		}
		at := int64(1_800_000_000_000 + id)
		if err := q.Tx(ctx, func(tx *pq.Queries) error {
			w := tx.OpenBlock(last, at)
			w.Begin(apigen.UserAuthor(1).Header(at))
			w.Apply(ctx, pq.SpaceMutation(pq.Create, apigen.Space{ID: id, Name: strings.Repeat("s", 40) + string(rune('a'+id%26))}))
			w.End(ctx)
			_, err := w.Seal(ctx)
			return err
		}); err != nil {
			t.Fatal(err)
		}
	}
}

// The log a replicator uploaded, in closed files and a growing file, makes
// a database that holds what the primary wrote.
func TestTheLogRestoredFromTheBucketIsTheLogThePrimaryWrote(t *testing.T) {
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	pq.CreateCluster(dbPath, pq.PrimaryNode{Name: "primary", Identifier: "primary", Underlay: netip.MustParseAddr("192.0.2.1"), Release: pqtest.Release()})
	q := pq.Open(dbPath)
	defer q.Close()
	writeSpacesForTest(t, q, 10, 30)
	bucket := newFakeBucket()
	opts := Options{Format: pq.DataModelFormatVersion, WorkDir: t.TempDir(), TargetSize: 2_000}.withDefaults()
	r := newRun(logSource{q}, opts, bucket)
	if err := r.load(ctx); err != nil {
		t.Fatal(err)
	}
	r.upload(ctx)
	writeSpacesForTest(t, q, 40, 5)
	r.upload(ctx)
	status := r.status()
	if !status.InSync || status.RemoteBlockSeq != 36 || status.LastSyncAt.IsZero() || status.Error != "" {
		t.Fatalf("the run is not in sync at block 36: %+v", status)
	}
	keys := bucket.keys(formatDir(opts.Format))
	if closed := len(keys) - 1; closed < 2 || !strings.HasSuffix(keys[0], gzipSuffix) {
		t.Fatalf("the bucket does not hold closed files and a growing file: %v", keys)
	}

	copied := t.TempDir()
	if err := os.MkdirAll(filepath.Join(copied, formatDir(opts.Format)), 0o755); err != nil {
		t.Fatal(err)
	}
	for _, name := range keys {
		key := formatDir(opts.Format) + "/" + name
		body, err := bucket.Get(ctx, key)
		if err != nil {
			t.Fatal(err)
		}
		content, err := io.ReadAll(body)
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(copied, key), content, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(copied, formatDir(opts.Format), "notes.txt"), []byte("not a block file"), 0o644); err != nil {
		t.Fatal(err)
	}

	restored := filepath.Join(t.TempDir(), "primary.db")
	last, err := pq.CreateFromBlocks(ctx, restored, func(appendFile func(io.Reader) error) error {
		_, err := RestoreDir(ctx, copied, opts.Format, appendFile)
		return err
	})
	if err != nil || last != 36 {
		t.Fatalf("the restore ends at block %d, %v", last, err)
	}
	got := pq.Open(restored)
	defer got.Close()
	if err := got.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	want, err := q.Blocks(ctx, 0, 36)
	if err != nil {
		t.Fatal(err)
	}
	blocks, err := got.Blocks(ctx, 0, 36)
	if err != nil || len(blocks) != 36 {
		t.Fatalf("the restored log holds %d blocks, %v", len(blocks), err)
	}
	for i := range want {
		if string(want[i].Encode()) != string(blocks[i].Encode()) {
			t.Fatalf("block %d of the restored log differs", i+1)
		}
	}
	if spaces, err := got.ListSpaces(ctx); err != nil || len(spaces) != 37 {
		t.Fatalf("the restored tables hold %d spaces, %v", len(spaces), err)
	}
}

func TestARestoreRefusesADirectoryWithNoBlockOfTheFormat(t *testing.T) {
	ctx := context.Background()
	none := func(io.Reader) error { return nil }
	dir := t.TempDir()
	if _, err := RestoreDir(ctx, dir, 6, none); err == nil || !strings.Contains(err.Error(), "no block of storage format 6") {
		t.Fatalf("an empty directory: %v", err)
	}
	if err := os.MkdirAll(filepath.Join(dir, "format5"), 0o755); err != nil {
		t.Fatal(err)
	}
	if _, err := RestoreDir(ctx, dir, 6, none); err == nil || !strings.Contains(err.Error(), "it holds storage formats [5]") {
		t.Fatalf("a directory of another format: %v", err)
	}
	if _, err := RestoreDir(ctx, filepath.Join(dir, "absent"), 6, none); err == nil {
		t.Fatal("a directory that does not exist was restored")
	}
}

func TestARestoreRefusesABucketWithAGapOrNoBlock(t *testing.T) {
	ctx := context.Background()
	src := newFakeSource(30, 100)
	bucket := newFakeBucket()
	none := func(io.Reader) error { return nil }
	bucket.put(t, src, "format5", 1, 30, false)
	if _, err := restore(ctx, bucket, 6, none); err == nil || !strings.Contains(err.Error(), "no block of storage format 6; it holds storage formats [5]") {
		t.Fatalf("a bucket of another format: %v", err)
	}
	bucket.put(t, src, "format6", 1, 10, false)
	bucket.put(t, src, "format6", 5, 12, false)
	read := 0
	if last, err := restore(ctx, bucket, 6, func(io.Reader) error { read++; return nil }); err != nil || last != 12 || read != 2 {
		t.Fatalf("files that overlap: read %d files to block %d, %v", read, last, err)
	}
	bucket.put(t, src, "format6", 14, 30, false)
	if _, err := restore(ctx, bucket, 6, none); err == nil || !strings.Contains(err.Error(), "block 13 is missing") {
		t.Fatalf("a bucket with a gap: %v", err)
	}
}

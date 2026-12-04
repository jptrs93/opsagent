package backup

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"testing"
)

func (b *fakeBucket) putRaw(key string) {
	b.mu.Lock()
	defer b.mu.Unlock()
	b.objects[key] = []byte("x")
}

func TestTheFilesOfLitestreamAreDeletedOnceTheLogIsInTheBucket(t *testing.T) {
	src := newFakeSource(30, 100)
	bucket := newFakeBucket()
	for _, key := range []string{
		"0000/0000000000000001-0000000000000001.ltx",
		"0000/0000000000000002-0000000000000002.ltx",
		"0009/0000000000000001-00000000000034e6.ltx",
		"0009/notes.txt",
		"assets/0000000000000001-0000000000000001.ltx",
	} {
		bucket.putRaw(key)
	}
	r := testRun(src, bucket, t)

	bucket.failPut = errors.New("unreachable")
	r.upload(context.Background())
	if got := bucket.keys("0000"); len(got) != 2 {
		t.Fatalf("the files of Litestream were deleted before the log was in the bucket: %v", got)
	}

	bucket.failPut = nil
	r.upload(context.Background())
	if got := append(bucket.keys("0000"), bucket.keys("0009")...); !slices.Equal(got, []string{"notes.txt"}) {
		t.Fatalf("after the upload the directories of Litestream hold %v, want the one file that is not its own", got)
	}
	if got := bucket.keys("assets"); len(got) != 1 {
		t.Fatalf("a directory that is not a level of Litestream holds %v", got)
	}
	if got := bucket.keys("format6"); len(got) == 0 {
		t.Fatal("the block files are gone")
	}
	if s := r.status(); s.Error != "" || !s.InSync {
		t.Fatalf("status %+v", s)
	}
}

func TestTheStateOfLitestreamBesideTheDatabaseIsRemoved(t *testing.T) {
	dir := t.TempDir()
	dbPath := filepath.Join(dir, "primary.db")
	meta := filepath.Join(dir, ".primary.db-litestream")
	if err := os.MkdirAll(filepath.Join(meta, "ltx", "0"), 0o750); err != nil {
		t.Fatal(err)
	}
	for _, p := range []string{dbPath, dbPath + "-wal", dbPath + ".litestream-lock", filepath.Join(meta, "ltx", "0", "1.ltx")} {
		if err := os.WriteFile(p, []byte("x"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	removeLitestreamState(context.Background(), dbPath)
	removeLitestreamState(context.Background(), dbPath)
	entries, err := os.ReadDir(dir)
	if err != nil {
		t.Fatal(err)
	}
	var names []string
	for _, e := range entries {
		names = append(names, e.Name())
	}
	if !slices.Equal(names, []string{"primary.db", "primary.db-wal"}) {
		t.Fatalf("the data directory holds %v", names)
	}
}

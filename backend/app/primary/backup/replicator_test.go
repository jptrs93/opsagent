package backup

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"path"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

type fakeSource struct {
	mu    sync.Mutex
	sizes []int
	last  atomic.Int64
}

func newFakeSource(n, size int) *fakeSource {
	s := &fakeSource{}
	s.append(n, size)
	return s
}

func (s *fakeSource) append(n, size int) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for range n {
		s.sizes = append(s.sizes, size)
	}
	s.last.Store(int64(len(s.sizes)))
}

func (s *fakeSource) LastBlockSeq() int64 { return s.last.Load() }

func record(seq int64, size int) string {
	head := fmt.Sprintf("block %012d ", seq)
	return head + strings.Repeat("x", max(size-len(head)-1, 0)) + "\n"
}

func (s *fakeSource) WriteBlocks(_ context.Context, w io.Writer, from, to, stopAtSize int64) (int64, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if from < 1 || to < from || to > int64(len(s.sizes)) {
		return 0, fmt.Errorf("blocks %d to %d are not in the log of %d", from, to, len(s.sizes))
	}
	var written int64
	for seq := from; seq <= to; seq++ {
		n, err := io.WriteString(w, record(seq, s.sizes[seq-1]))
		if err != nil {
			return 0, err
		}
		written += int64(n)
		if stopAtSize > 0 && written >= stopAtSize {
			return seq, nil
		}
	}
	return to, nil
}

type fakeBucket struct {
	mu      sync.Mutex
	objects map[string][]byte
	puts    int
	failPut error
}

func newFakeBucket() *fakeBucket { return &fakeBucket{objects: map[string][]byte{}} }

func (b *fakeBucket) Dirs(context.Context) ([]string, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	var dirs []string
	for key := range b.objects {
		if dir, _, ok := strings.Cut(key, "/"); ok && !slices.Contains(dirs, dir) {
			dirs = append(dirs, dir)
		}
	}
	return dirs, nil
}

func (b *fakeBucket) List(_ context.Context, dir string) ([]Object, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	var out []Object
	for key, data := range b.objects {
		if strings.HasPrefix(key, dir+"/") {
			out = append(out, Object{Key: key, Size: int64(len(data))})
		}
	}
	return out, nil
}

func (b *fakeBucket) Put(_ context.Context, key string, body io.ReadSeeker, size int64) error {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.failPut != nil {
		return b.failPut
	}
	data, err := io.ReadAll(body)
	if err != nil {
		return err
	}
	if int64(len(data)) != size {
		return fmt.Errorf("put %s: read %d bytes, told %d", key, len(data), size)
	}
	b.objects[key] = data
	b.puts++
	return nil
}

func (b *fakeBucket) Get(_ context.Context, key string) (io.ReadCloser, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	data, ok := b.objects[key]
	if !ok {
		return nil, fmt.Errorf("get %s: no such object", key)
	}
	return io.NopCloser(bytes.NewReader(data)), nil
}

func (b *fakeBucket) Delete(_ context.Context, keys []string) error {
	b.mu.Lock()
	defer b.mu.Unlock()
	for _, k := range keys {
		delete(b.objects, k)
	}
	return nil
}

func (b *fakeBucket) keys(dir string) []string {
	b.mu.Lock()
	defer b.mu.Unlock()
	var out []string
	for key := range b.objects {
		if strings.HasPrefix(key, dir+"/") {
			out = append(out, path.Base(key))
		}
	}
	slices.Sort(out)
	return out
}

func (b *fakeBucket) put(t *testing.T, src *fakeSource, dir string, first, last int64, compressed bool) {
	t.Helper()
	var buf bytes.Buffer
	if _, err := src.WriteBlocks(context.Background(), &buf, first, last, 0); err != nil {
		t.Fatal(err)
	}
	data := buf.Bytes()
	if compressed {
		var gz bytes.Buffer
		zw := gzip.NewWriter(&gz)
		_, _ = zw.Write(data)
		_ = zw.Close()
		data = gz.Bytes()
	}
	b.mu.Lock()
	b.objects[path.Join(dir, fileName(first, last, compressed))] = data
	b.mu.Unlock()
}

// blocksIn reads the cover of a directory and checks that every file of it
// holds its range in order. It returns the last block of the cover.
func blocksIn(t *testing.T, b *fakeBucket, dir string) int64 {
	t.Helper()
	objects, _ := b.List(context.Background(), dir)
	desc, unknown := newDescriptor(objects)
	if len(unknown) > 0 {
		t.Fatalf("unknown files %v", unknown)
	}
	chosen, _, end := desc.cover()
	for _, f := range chosen {
		b.mu.Lock()
		data := b.objects[f.Key]
		b.mu.Unlock()
		var r io.Reader = bytes.NewReader(data)
		if f.Compressed {
			zr, err := gzip.NewReader(r)
			if err != nil {
				t.Fatalf("%s: %v", f.Key, err)
			}
			r = zr
		}
		want := f.First
		sc := bufio.NewScanner(r)
		sc.Buffer(make([]byte, 0, 1<<16), 1<<20)
		for sc.Scan() {
			var seq int64
			if _, err := fmt.Sscanf(sc.Text(), "block %d", &seq); err != nil || seq != want {
				t.Fatalf("%s: record %q, want block %d", f.Key, sc.Text(), want)
			}
			want++
		}
		if want != f.Last+1 {
			t.Fatalf("%s: ends at block %d", f.Key, want-1)
		}
	}
	return end
}

func testRun(src *fakeSource, bucket Bucket, t *testing.T) *run {
	opts := Options{Format: 6, WorkDir: t.TempDir(), TargetSize: 1000}.withDefaults()
	r := newRun(src, opts, bucket)
	if err := r.load(context.Background()); err != nil {
		t.Fatal(err)
	}
	return r
}

func TestTheFirstUploadClosesFilesAtTheTargetSize(t *testing.T) {
	src := newFakeSource(105, 100)
	bucket := newFakeBucket()
	r := testRun(src, bucket, t)
	r.upload(context.Background())

	keys := bucket.keys("format6")
	if len(keys) != 11 {
		t.Fatalf("files %v", keys)
	}
	for _, k := range keys[:10] {
		if !strings.HasSuffix(k, ".bin.gz") {
			t.Fatalf("a full file is not compressed: %v", keys)
		}
	}
	if keys[0] != "blocks_000000000001_000000000010.bin.gz" || keys[10] != "blocks_000000000101_000000000105.bin" {
		t.Fatalf("files %v", keys)
	}
	if end := blocksIn(t, bucket, "format6"); end != 105 {
		t.Fatalf("cover ends at %d", end)
	}
	if s := r.status(); !s.InSync || s.RemoteBlockSeq != 105 || s.Error != "" {
		t.Fatalf("status %+v", s)
	}
}

func TestAnUploadWritesTheBlocksAfterThePosition(t *testing.T) {
	src := newFakeSource(3, 100)
	bucket := newFakeBucket()
	r := testRun(src, bucket, t)
	r.upload(context.Background())
	src.append(2, 100)
	r.upload(context.Background())
	r.upload(context.Background())

	want := []string{"blocks_000000000001_000000000003.bin", "blocks_000000000004_000000000005.bin"}
	if got := bucket.keys("format6"); !slices.Equal(got, want) {
		t.Fatalf("files %v", got)
	}
	if bucket.puts != 2 {
		t.Fatalf("%d puts", bucket.puts)
	}
}

func TestCompactionMergesTwentySmallFilesIntoTheGrowingFile(t *testing.T) {
	src := newFakeSource(0, 20)
	bucket := newFakeBucket()
	r := testRun(src, bucket, t)
	uploads := func(n, size int) {
		for range n {
			src.append(2, size)
			r.upload(context.Background())
		}
	}

	uploads(19, 20)
	r.compact(context.Background())
	if got := bucket.keys("format6"); len(got) != 19 {
		t.Fatalf("19 files were merged: %v", got)
	}

	uploads(1, 20)
	r.compact(context.Background())
	if got := bucket.keys("format6"); !slices.Equal(got, []string{"blocks_000000000001_000000000040.bin"}) {
		t.Fatalf("files %v", got)
	}

	uploads(19, 100)
	r.compact(context.Background())
	want := []string{
		"blocks_000000000001_000000000042.bin.gz",
		"blocks_000000000043_000000000052.bin.gz",
		"blocks_000000000053_000000000062.bin.gz",
		"blocks_000000000063_000000000072.bin.gz",
		"blocks_000000000073_000000000078.bin",
	}
	if got := bucket.keys("format6"); !slices.Equal(got, want) {
		t.Fatalf("files %v", got)
	}
	if end := blocksIn(t, bucket, "format6"); end != 78 {
		t.Fatalf("cover ends at %d", end)
	}
}

func TestAStartReadsItsPositionFromTheBucket(t *testing.T) {
	src := newFakeSource(25, 100)
	bucket := newFakeBucket()
	testRun(src, bucket, t).upload(context.Background())
	src.append(4, 100)
	puts := bucket.puts

	r := testRun(src, bucket, t)
	r.upload(context.Background())
	if bucket.puts != puts+1 {
		t.Fatalf("%d puts after the restart", bucket.puts-puts)
	}
	if end := blocksIn(t, bucket, "format6"); end != 29 {
		t.Fatalf("cover ends at %d", end)
	}
}

func TestCompactionDeletesCoveredFilesWithoutAMerge(t *testing.T) {
	src := newFakeSource(9, 100)
	bucket := newFakeBucket()
	bucket.put(t, src, "format6", 1, 3, false)
	bucket.put(t, src, "format6", 4, 6, false)
	bucket.put(t, src, "format6", 1, 6, false)
	bucket.put(t, src, "format6", 7, 9, false)
	r := testRun(src, bucket, t)
	r.compact(context.Background())

	want := []string{"blocks_000000000001_000000000006.bin", "blocks_000000000007_000000000009.bin"}
	if got := bucket.keys("format6"); !slices.Equal(got, want) {
		t.Fatalf("files %v", got)
	}
	if bucket.puts != 0 {
		t.Fatalf("%d puts", bucket.puts)
	}
	if end := blocksIn(t, bucket, "format6"); end != 9 {
		t.Fatalf("cover ends at %d", end)
	}
}

func TestAnUploadFillsAGapAndCompactionDropsWhatItCovers(t *testing.T) {
	src := newFakeSource(9, 100)
	bucket := newFakeBucket()
	bucket.put(t, src, "format6", 1, 3, false)
	bucket.put(t, src, "format6", 7, 9, false)
	r := testRun(src, bucket, t)
	r.upload(context.Background())

	if got := bucket.keys("format6"); !slices.Contains(got, "blocks_000000000004_000000000009.bin") {
		t.Fatalf("files %v", got)
	}
	r.compact(context.Background())
	want := []string{"blocks_000000000001_000000000003.bin", "blocks_000000000004_000000000009.bin"}
	if got := bucket.keys("format6"); !slices.Equal(got, want) {
		t.Fatalf("files %v", got)
	}
}

func TestABucketPastTheLocalLogIsAnError(t *testing.T) {
	src := newFakeSource(5, 100)
	bucket := newFakeBucket()
	bucket.put(t, newFakeSource(8, 100), "format6", 1, 8, false)
	r := testRun(src, bucket, t)
	r.upload(context.Background())

	if s := r.status(); !strings.Contains(s.Error, "past the last local block") || s.InSync {
		t.Fatalf("status %+v", s)
	}
	if bucket.puts != 0 {
		t.Fatalf("%d puts", bucket.puts)
	}
}

func TestOnlyTheDirectoryOfTheFormatIsWritten(t *testing.T) {
	src := newFakeSource(4, 100)
	bucket := newFakeBucket()
	bucket.put(t, src, "format7", 1, 4, false)
	bucket.mu.Lock()
	bucket.objects["format6/notes.txt"] = []byte("x")
	bucket.mu.Unlock()
	r := testRun(src, bucket, t)
	r.upload(context.Background())
	r.compact(context.Background())

	if got := bucket.keys("format7"); len(got) != 1 {
		t.Fatalf("format7 files %v", got)
	}
	if got := bucket.keys("format6"); !slices.Equal(got, []string{"blocks_000000000001_000000000004.bin", "notes.txt"}) {
		t.Fatalf("format6 files %v", got)
	}
	if s := r.status(); !slices.Equal(s.OtherFormats, []int{7}) {
		t.Fatalf("status %+v", s)
	}
}

func TestOlderFormatsAreDeletedOnceTheFormatIsCaughtUp(t *testing.T) {
	src := newFakeSource(30, 100)
	bucket := newFakeBucket()
	bucket.put(t, src, "format4", 1, 10, false)
	bucket.put(t, src, "format5", 1, 20, true)
	bucket.put(t, src, "format5", 21, 30, false)
	bucket.put(t, src, "format7", 1, 30, false)
	r := testRun(src, bucket, t)
	if s := r.status(); !slices.Equal(s.OtherFormats, []int{4, 5, 7}) {
		t.Fatalf("status %+v", s)
	}

	bucket.failPut = errors.New("unreachable")
	r.upload(context.Background())
	if got := bucket.keys("format5"); len(got) != 2 {
		t.Fatalf("format5 was deleted before format6 caught up: %v", got)
	}

	bucket.failPut = nil
	r.upload(context.Background())
	if got := append(bucket.keys("format4"), bucket.keys("format5")...); len(got) != 0 {
		t.Fatalf("older formats left: %v", got)
	}
	if got := bucket.keys("format7"); len(got) != 1 {
		t.Fatalf("format7 files %v", got)
	}
	if s := r.status(); !slices.Equal(s.OtherFormats, []int{7}) || s.Error != "" {
		t.Fatalf("status %+v", s)
	}
}

func TestAFailedUploadIsTriedAgainWithTheWholeGap(t *testing.T) {
	src := newFakeSource(2, 100)
	bucket := newFakeBucket()
	r := testRun(src, bucket, t)
	bucket.failPut = errors.New("unreachable")
	r.upload(context.Background())
	src.append(2, 100)
	r.upload(context.Background())
	if s := r.status(); !strings.Contains(s.Error, "unreachable") {
		t.Fatalf("status %+v", s)
	}
	bucket.failPut = nil
	r.upload(context.Background())

	if got := bucket.keys("format6"); !slices.Equal(got, []string{"blocks_000000000001_000000000004.bin"}) {
		t.Fatalf("files %v", got)
	}
	if s := r.status(); s.Error != "" || !s.InSync {
		t.Fatalf("status %+v", s)
	}
}

func TestStartStopAndAChangeOfConfig(t *testing.T) {
	src := newFakeSource(3, 100)
	buckets := map[string]*fakeBucket{"a": newFakeBucket(), "b": newFakeBucket()}
	rep := NewS3BackupReplicator(src, Options{
		Format:         6,
		WorkDir:        t.TempDir(),
		UploadInterval: 10 * time.Millisecond,
		TargetSize:     1000,
		NewBucket:      func(c Config) (Bucket, error) { return buckets[c.Bucket], nil },
	})
	cfg := Config{AccessKeyID: "id", SecretAccessKey: "secret", Bucket: "a", Region: "r"}
	ctx := context.Background()

	if err := rep.Start(ctx, Config{Bucket: "a"}); err == nil {
		t.Fatal("an incomplete config started")
	}
	if err := rep.Start(ctx, cfg); err != nil {
		t.Fatal(err)
	}
	waitFor(t, func() bool { return rep.Status().InSync })
	if err := rep.Start(ctx, cfg); err != nil {
		t.Fatal(err)
	}

	src.append(2, 100)
	rep.Stop(ctx)
	if end := blocksIn(t, buckets["a"], "format6"); end != 5 {
		t.Fatalf("the stop left the bucket at block %d", end)
	}
	if s := rep.Status(); s.Running || s.LocalBlockSeq != 5 {
		t.Fatalf("status %+v", s)
	}

	if err := rep.Start(ctx, cfg); err != nil {
		t.Fatal(err)
	}
	cfg.Bucket = "b"
	if err := rep.Start(ctx, cfg); err != nil {
		t.Fatal(err)
	}
	waitFor(t, func() bool { return rep.Status().InSync })
	if end := blocksIn(t, buckets["b"], "format6"); end != 5 {
		t.Fatalf("bucket b holds blocks to %d", end)
	}
	rep.Stop(ctx)
}

func waitFor(t *testing.T, ok func() bool) {
	t.Helper()
	deadline := time.Now().Add(5 * time.Second)
	for !ok() {
		if time.Now().After(deadline) {
			t.Fatal("timed out")
		}
		time.Sleep(5 * time.Millisecond)
	}
}

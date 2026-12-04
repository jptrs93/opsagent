package backup

import (
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/jptrs93/goutil/logu"
)

// BlockSource is the write log of the primary.
type BlockSource interface {
	// LastBlockSeq is the number of the last block on disk. It is safe to
	// call from any goroutine.
	LastBlockSeq() int64
	// WriteBlocks writes the blocks from..to, both included, as the records
	// of a backup file. It stops after the first block that brings what it
	// wrote to stopAtSize bytes or more, with 0 as no limit, and returns the
	// last block it wrote. It writes at least one block.
	WriteBlocks(ctx context.Context, w io.Writer, from, to, stopAtSize int64) (last int64, err error)
}

// Config is where the backup goes.
type Config struct {
	AccessKeyID     string
	SecretAccessKey string
	Bucket          string
	Path            string
	Region          string
	Endpoint        string
}

func (c Config) validate() error {
	var missing []string
	for _, f := range []struct{ name, value string }{
		{"access key ID", c.AccessKeyID},
		{"secret access key", c.SecretAccessKey},
		{"bucket", c.Bucket},
		{"region", c.Region},
	} {
		if f.value == "" {
			missing = append(missing, f.name)
		}
	}
	if len(missing) > 0 {
		return fmt.Errorf("backup config is missing %s", strings.Join(missing, ", "))
	}
	return nil
}

type Options struct {
	// Format is the storage format of the log, and names the directory of
	// the bucket the replicator writes.
	Format          int
	WorkDir         string
	UploadInterval  time.Duration
	CompactInterval time.Duration
	// TargetSize is the size, before compression, at which a file is closed.
	TargetSize int64
	// CompactMinFiles is the number of files after the last closed file at
	// which a compaction merges them.
	CompactMinFiles int
	NewBucket       func(Config) (Bucket, error)
}

func (o Options) withDefaults() Options {
	if o.UploadInterval == 0 {
		o.UploadInterval = 5 * time.Second
	}
	if o.CompactInterval == 0 {
		o.CompactInterval = 6 * time.Hour
	}
	if o.TargetSize == 0 {
		o.TargetSize = 128 << 20
	}
	if o.CompactMinFiles == 0 {
		o.CompactMinFiles = 20
	}
	if o.NewBucket == nil {
		o.NewBucket = newS3Bucket
	}
	return o
}

type Status struct {
	Running bool
	Format  int
	// LocalBlockSeq is the last block of the log, and RemoteBlockSeq the
	// last block the bucket holds from block 1 with no gap.
	LocalBlockSeq  int64
	RemoteBlockSeq int64
	InSync         bool
	Files          int
	OtherFormats   []int
	// LastSyncAt is the last time an upload left the bucket with every
	// block the log held, whether it wrote a file or had none to write.
	LastSyncAt       time.Time
	LastCompactionAt time.Time
	Error            string
}

// S3BackupReplicator uploads the blocks of the write log to a bucket and
// compacts the files it wrote. It keeps no state of its own: at each start
// it reads its position from the bucket.
type S3BackupReplicator struct {
	src  BlockSource
	opts Options

	mu      sync.Mutex
	current *run
	config  Config
}

func NewS3BackupReplicator(src BlockSource, opts Options) *S3BackupReplicator {
	return &S3BackupReplicator{src: src, opts: opts.withDefaults()}
}

// Start replicates to cfg. A replicator already running with cfg carries
// on; one running with another config is stopped first.
func (r *S3BackupReplicator) Start(ctx context.Context, cfg Config) error {
	if err := cfg.validate(); err != nil {
		return err
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.current != nil && r.config == cfg {
		return nil
	}
	if r.current != nil {
		r.current.stop(ctx)
		r.current = nil
	}
	bucket, err := r.opts.NewBucket(cfg)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(r.opts.WorkDir, 0o700); err != nil {
		return err
	}
	clearWorkDir(r.opts.WorkDir)
	r.current = startRun(logu.AddTag(context.WithoutCancel(ctx), "Backup"), r.src, r.opts, bucket)
	r.config = cfg
	return nil
}

// Stop stops the replication. It uploads the blocks written since the last
// upload while ctx allows.
func (r *S3BackupReplicator) Stop(ctx context.Context) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.current == nil {
		return
	}
	r.current.stop(ctx)
	r.current = nil
}

func (r *S3BackupReplicator) Status() Status {
	r.mu.Lock()
	current := r.current
	r.mu.Unlock()
	if current == nil {
		return Status{Format: r.opts.Format, LocalBlockSeq: r.src.LastBlockSeq()}
	}
	return current.status()
}

type run struct {
	src    BlockSource
	opts   Options
	bucket Bucket
	dir    string
	cancel context.CancelFunc
	done   chan struct{}

	mu               sync.Mutex
	desc             *descriptor
	otherFormats     []int
	litestreamDirs   []string
	lastSyncAt       time.Time
	lastCompactionAt time.Time
	loadErr          error
	uploadErr        error
	compactErr       error
	cleanupErr       error
}

func newRun(src BlockSource, opts Options, bucket Bucket) *run {
	return &run{src: src, opts: opts, bucket: bucket, dir: formatDir(opts.Format)}
}

func startRun(ctx context.Context, src BlockSource, opts Options, bucket Bucket) *run {
	r := newRun(src, opts, bucket)
	ctx, r.cancel = context.WithCancel(ctx)
	r.done = make(chan struct{})
	go func() {
		defer close(r.done)
		r.loop(ctx)
	}()
	return r
}

func (r *run) loop(ctx context.Context) {
	for r.load(ctx) != nil {
		select {
		case <-ctx.Done():
			return
		case <-time.After(r.opts.UploadInterval):
		}
	}
	r.compact(ctx)
	var wg sync.WaitGroup
	wg.Add(2)
	go func() {
		defer wg.Done()
		every(ctx, r.opts.UploadInterval, r.upload)
	}()
	go func() {
		defer wg.Done()
		every(ctx, r.opts.CompactInterval, r.compact)
	}()
	wg.Wait()
}

func every(ctx context.Context, d time.Duration, f func(context.Context)) {
	t := time.NewTicker(d)
	defer t.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-t.C:
			f(ctx)
		}
	}
}

func (r *run) stop(ctx context.Context) {
	r.cancel()
	<-r.done
	r.mu.Lock()
	loaded := r.desc != nil
	r.mu.Unlock()
	if loaded {
		r.upload(ctx)
	}
}

func (r *run) load(ctx context.Context) error {
	err := r.loadOnce(ctx)
	r.mu.Lock()
	r.loadErr = err
	r.mu.Unlock()
	if err != nil {
		slog.ErrorContext(ctx, fmt.Sprintf("reading backup bucket directory %s failed", r.dir), "err", err)
	}
	return err
}

func (r *run) loadOnce(ctx context.Context) error {
	dirs, err := r.bucket.Dirs(ctx)
	if err != nil {
		return err
	}
	var others []int
	for _, d := range dirs {
		if format, ok := parseFormatDir(d); ok && format != r.opts.Format {
			others = append(others, format)
		}
	}
	slices.Sort(others)
	objects, err := r.bucket.List(ctx, r.dir)
	if err != nil {
		return err
	}
	desc, unknown := newDescriptor(objects)
	for _, key := range unknown {
		slog.WarnContext(ctx, fmt.Sprintf("backup bucket holds %s, which is not a block file; it is left as it is", key))
	}
	_, _, end := desc.cover()
	slog.InfoContext(ctx, fmt.Sprintf("backup bucket directory %s holds blocks to %d in %d files", r.dir, end, len(desc.files)))
	r.mu.Lock()
	r.desc = desc
	r.otherFormats = others
	r.litestreamDirs = litestreamDirsOf(dirs)
	r.mu.Unlock()
	return nil
}

func (r *run) position() int64 {
	r.mu.Lock()
	defer r.mu.Unlock()
	_, _, end := r.desc.cover()
	return end
}

func (r *run) upload(ctx context.Context) {
	err := r.uploadOnce(ctx)
	r.mu.Lock()
	r.uploadErr = err
	if err == nil {
		r.lastSyncAt = time.Now()
	}
	r.mu.Unlock()
	if err != nil {
		if ctx.Err() == nil {
			slog.ErrorContext(ctx, "backup upload failed", "err", err)
		}
		return
	}
	r.deleteOlderFormats(ctx)
	r.deleteLitestreamObjects(ctx)
}

// deleteOlderFormats deletes the directories of every format older than the
// run's own, once the run's directory holds the whole local log. A newer
// format is kept: a newer release wrote it.
func (r *run) deleteOlderFormats(ctx context.Context) {
	local := r.src.LastBlockSeq()
	r.mu.Lock()
	_, _, end := r.desc.cover()
	var older []int
	for _, f := range r.otherFormats {
		if f < r.opts.Format {
			older = append(older, f)
		}
	}
	r.mu.Unlock()
	if len(older) == 0 || end < local {
		return
	}
	var errs []error
	for _, format := range older {
		if err := r.deleteFormat(ctx, format); err != nil {
			errs = append(errs, fmt.Errorf("delete %s: %w", formatDir(format), err))
			continue
		}
		r.mu.Lock()
		r.otherFormats = slices.DeleteFunc(r.otherFormats, func(f int) bool { return f == format })
		r.mu.Unlock()
		slog.InfoContext(ctx, fmt.Sprintf("backup deleted %s, older than %s, which holds blocks to %d", formatDir(format), r.dir, end))
	}
	err := errors.Join(errs...)
	r.mu.Lock()
	r.cleanupErr = err
	r.mu.Unlock()
	if err != nil && ctx.Err() == nil {
		slog.ErrorContext(ctx, "backup could not delete an older format", "err", err)
	}
}

func (r *run) deleteFormat(ctx context.Context, format int) error {
	objects, err := r.bucket.List(ctx, formatDir(format))
	if err != nil {
		return err
	}
	keys := make([]string, 0, len(objects))
	for _, obj := range objects {
		keys = append(keys, obj.Key)
	}
	if len(keys) == 0 {
		return nil
	}
	return r.bucket.Delete(ctx, keys)
}

func (r *run) uploadOnce(ctx context.Context) error {
	local := r.src.LastBlockSeq()
	pos := r.position()
	if pos > local {
		return fmt.Errorf("the bucket holds blocks to %d, past the last local block %d", pos, local)
	}
	for pos < local {
		f, err := r.writeFile(ctx, pos+1, local)
		if err != nil {
			return err
		}
		r.mu.Lock()
		r.desc.add(f)
		r.mu.Unlock()
		pos = f.Last
	}
	return nil
}

func (r *run) compact(ctx context.Context) {
	err := r.compactOnce(ctx)
	r.mu.Lock()
	r.compactErr = err
	if err == nil {
		r.lastCompactionAt = time.Now()
	}
	r.mu.Unlock()
	if err != nil && ctx.Err() == nil {
		slog.ErrorContext(ctx, "backup compaction failed", "err", err)
	}
}

func (r *run) compactOnce(ctx context.Context) error {
	r.mu.Lock()
	c, ok := r.desc.plan(r.opts.TargetSize, r.opts.CompactMinFiles)
	r.mu.Unlock()
	if !ok {
		return nil
	}
	if local := r.src.LastBlockSeq(); c.to > local {
		return fmt.Errorf("the bucket holds blocks to %d, past the last local block %d", c.to, local)
	}
	var written []file
	for from := c.from; len(c.tail) > 0 && from <= c.to; {
		f, err := r.writeFile(ctx, from, c.to)
		if err != nil {
			return err
		}
		written = append(written, f)
		from = f.Last + 1
	}
	var stale []string
	for _, key := range c.delete {
		if !slices.ContainsFunc(written, func(f file) bool { return f.Key == key }) {
			stale = append(stale, key)
		}
	}
	r.mu.Lock()
	for _, f := range written {
		r.desc.add(f)
	}
	r.mu.Unlock()
	if len(stale) == 0 {
		return nil
	}
	if err := r.bucket.Delete(ctx, stale); err != nil {
		return err
	}
	r.mu.Lock()
	r.desc.remove(stale)
	r.mu.Unlock()
	slog.InfoContext(ctx, fmt.Sprintf("backup compaction wrote %d files and deleted %d", len(written), len(stale)))
	return nil
}

// writeFile writes the blocks from..to to the work directory, as far as the
// target size, and uploads them. The name of the file follows the last block
// written; a file that reached the target size is closed and uploaded
// compressed.
func (r *run) writeFile(ctx context.Context, from, to int64) (file, error) {
	tmp, err := os.CreateTemp(r.opts.WorkDir, "blocks-*.bin")
	if err != nil {
		return file{}, err
	}
	defer removeFile(tmp)
	last, err := r.src.WriteBlocks(ctx, tmp, from, to, r.opts.TargetSize)
	if err != nil {
		return file{}, fmt.Errorf("write blocks %d to %d: %w", from, to, err)
	}
	if last < from || last > to {
		return file{}, fmt.Errorf("write blocks %d to %d: the source stopped at block %d", from, to, last)
	}
	size, err := tmp.Seek(0, io.SeekCurrent)
	if err != nil {
		return file{}, err
	}
	compressed := size >= r.opts.TargetSize
	body := tmp
	if compressed {
		if body, err = gzipFile(r.opts.WorkDir, tmp); err != nil {
			return file{}, err
		}
		defer removeFile(body)
	}
	length, err := body.Seek(0, io.SeekEnd)
	if err != nil {
		return file{}, err
	}
	if _, err := body.Seek(0, io.SeekStart); err != nil {
		return file{}, err
	}
	key := path.Join(r.dir, fileName(from, last, compressed))
	if err := r.bucket.Put(ctx, key, body, length); err != nil {
		return file{}, fmt.Errorf("upload %s: %w", key, err)
	}
	return file{Key: key, First: from, Last: last, Size: length, Compressed: compressed}, nil
}

func gzipFile(dir string, src *os.File) (*os.File, error) {
	if _, err := src.Seek(0, io.SeekStart); err != nil {
		return nil, err
	}
	out, err := os.CreateTemp(dir, "blocks-*.bin.gz")
	if err != nil {
		return nil, err
	}
	zw := gzip.NewWriter(out)
	_, err = io.Copy(zw, src)
	if closeErr := zw.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		removeFile(out)
		return nil, err
	}
	return out, nil
}

func removeFile(f *os.File) {
	_ = f.Close()
	_ = os.Remove(f.Name())
}

func clearWorkDir(dir string) {
	names, _ := filepath.Glob(filepath.Join(dir, "blocks-*"))
	for _, name := range names {
		_ = os.Remove(name)
	}
}

func (r *run) status() Status {
	local := r.src.LastBlockSeq()
	r.mu.Lock()
	defer r.mu.Unlock()
	s := Status{
		Running:          true,
		Format:           r.opts.Format,
		LocalBlockSeq:    local,
		OtherFormats:     slices.Clone(r.otherFormats),
		LastSyncAt:       r.lastSyncAt,
		LastCompactionAt: r.lastCompactionAt,
	}
	if r.desc != nil {
		_, _, s.RemoteBlockSeq = r.desc.cover()
		s.Files = len(r.desc.files)
		s.InSync = s.RemoteBlockSeq == local
	}
	if err := errors.Join(r.loadErr, r.uploadErr, r.compactErr, r.cleanupErr); err != nil {
		s.Error = err.Error()
	}
	return s
}

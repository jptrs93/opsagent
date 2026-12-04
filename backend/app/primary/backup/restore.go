package backup

import (
	"compress/gzip"
	"context"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"slices"
)

// blockFiles is what a restore reads: a copy of the backup path, in a
// bucket or in a local directory.
type blockFiles interface {
	Dirs(ctx context.Context) ([]string, error)
	List(ctx context.Context, dir string) ([]Object, error)
	Get(ctx context.Context, key string) (io.ReadCloser, error)
}

// localCopy is a copy of the backup path in a local directory: the
// directory of each storage format with its files.
type localCopy struct{ root string }

func (c localCopy) Dirs(context.Context) ([]string, error) {
	entries, err := os.ReadDir(c.root)
	if err != nil {
		return nil, err
	}
	var dirs []string
	for _, e := range entries {
		if e.IsDir() {
			dirs = append(dirs, e.Name())
		}
	}
	return dirs, nil
}

func (c localCopy) List(_ context.Context, dir string) ([]Object, error) {
	entries, err := os.ReadDir(filepath.Join(c.root, dir))
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	var objects []Object
	for _, e := range entries {
		info, err := e.Info()
		if err != nil {
			return nil, err
		}
		if info.Mode().IsRegular() {
			objects = append(objects, Object{Key: path.Join(dir, e.Name()), Size: info.Size()})
		}
	}
	return objects, nil
}

func (c localCopy) Get(_ context.Context, key string) (io.ReadCloser, error) {
	return os.Open(filepath.Join(c.root, filepath.FromSlash(key)))
}

// RestoreDir reads the log from a local copy of the backup path, in the
// directory of a storage format (dir/format<N>): the files that hold every
// block from 1, in order, each handed to appendFile uncompressed. It
// returns the last block the files hold. A copy with a file after a gap is
// refused. Any tool that copies the objects of the bucket makes the copy.
func RestoreDir(ctx context.Context, dir string, format int, appendFile func(io.Reader) error) (int64, error) {
	return restore(ctx, localCopy{root: dir}, format, appendFile)
}

func restore(ctx context.Context, bucket blockFiles, format int, appendFile func(io.Reader) error) (int64, error) {
	dir := formatDir(format)
	objects, err := bucket.List(ctx, dir)
	if err != nil {
		return 0, fmt.Errorf("list %s: %w", dir, err)
	}
	desc, _ := newDescriptor(objects)
	chosen, _, end := desc.cover()
	if end == 0 {
		return 0, fmt.Errorf("the backup holds no block of storage format %d%s", format, otherFormatsNote(ctx, bucket, format))
	}
	if i := slices.IndexFunc(desc.files, func(f file) bool { return f.Last > end }); i >= 0 {
		return 0, fmt.Errorf("the backup holds blocks to %d and then %s: block %d is missing", end, desc.files[i].Key, end+1)
	}
	for _, f := range chosen {
		if err := restoreFile(ctx, bucket, f, appendFile); err != nil {
			return 0, fmt.Errorf("%s: %w", f.Key, err)
		}
	}
	return end, nil
}

func restoreFile(ctx context.Context, bucket blockFiles, f file, appendFile func(io.Reader) error) error {
	body, err := bucket.Get(ctx, f.Key)
	if err != nil {
		return err
	}
	defer body.Close()
	var r io.Reader = body
	if f.Compressed {
		zr, err := gzip.NewReader(body)
		if err != nil {
			return err
		}
		defer zr.Close()
		r = zr
	}
	return appendFile(r)
}

func otherFormatsNote(ctx context.Context, bucket blockFiles, format int) string {
	dirs, err := bucket.Dirs(ctx)
	if err != nil {
		return ""
	}
	var others []int
	for _, d := range dirs {
		if other, ok := parseFormatDir(d); ok && other != format {
			others = append(others, other)
		}
	}
	if len(others) == 0 {
		return ""
	}
	slices.Sort(others)
	return fmt.Sprintf("; it holds storage formats %v, which another release restores", others)
}

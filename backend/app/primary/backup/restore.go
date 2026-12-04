package backup

import (
	"compress/gzip"
	"context"
	"fmt"
	"io"
	"slices"
)

// Restore reads the log from the directory of a storage format in the
// bucket: the files that hold every block from 1, in order, each handed to
// appendFile uncompressed. It returns the last block the files hold. A
// bucket with a file after a gap is refused.
func Restore(ctx context.Context, cfg Config, format int, appendFile func(io.Reader) error) (int64, error) {
	if err := cfg.validate(); err != nil {
		return 0, err
	}
	bucket, err := newS3Bucket(cfg)
	if err != nil {
		return 0, err
	}
	return restore(ctx, bucket, format, appendFile)
}

func restore(ctx context.Context, bucket Bucket, format int, appendFile func(io.Reader) error) (int64, error) {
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

func restoreFile(ctx context.Context, bucket Bucket, f file, appendFile func(io.Reader) error) error {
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

func otherFormatsNote(ctx context.Context, bucket Bucket, format int) string {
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

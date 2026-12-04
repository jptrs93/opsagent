package backup

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path"
	"path/filepath"
	"regexp"
)

// What Litestream left behind. v0.0.641 replaced it with the backup of the
// write log and removed nothing of it. This release removes it once, and the
// release after it does not hold this file.
//
// Litestream 0.5 wrote <backup path>/<level as four hex digits>/<first
// transaction>-<last transaction>.ltx, and kept its state beside the
// database in .primary.db-litestream and primary.db.litestream-lock.

var (
	litestreamLevelDir = regexp.MustCompile(`^[0-9a-f]{4}$`)
	litestreamFile     = regexp.MustCompile(`^[0-9a-f]{16}-[0-9a-f]{16}\.ltx$`)
)

func litestreamDirsOf(dirs []string) []string {
	var out []string
	for _, d := range dirs {
		if litestreamLevelDir.MatchString(d) {
			out = append(out, d)
		}
	}
	return out
}

// deleteLitestreamObjects deletes the files Litestream wrote under the
// backup path, once the run's directory holds the whole local log. It
// deletes a file by its name, and leaves any other object of a directory.
func (r *run) deleteLitestreamObjects(ctx context.Context) {
	local := r.src.LastBlockSeq()
	r.mu.Lock()
	_, _, end := r.desc.cover()
	dirs := r.litestreamDirs
	r.mu.Unlock()
	if len(dirs) == 0 || end < local {
		return
	}
	deleted := 0
	for _, dir := range dirs {
		objects, err := r.bucket.List(ctx, dir)
		if err != nil {
			slog.ErrorContext(ctx, "backup could not list the files of Litestream", "err", err)
			return
		}
		var keys []string
		for _, obj := range objects {
			if litestreamFile.MatchString(path.Base(obj.Key)) {
				keys = append(keys, obj.Key)
			}
		}
		if len(keys) == 0 {
			continue
		}
		if err := r.bucket.Delete(ctx, keys); err != nil {
			slog.ErrorContext(ctx, "backup could not delete the files of Litestream", "err", err)
			return
		}
		deleted += len(keys)
	}
	r.mu.Lock()
	r.litestreamDirs = nil
	r.mu.Unlock()
	slog.InfoContext(ctx, fmt.Sprintf("backup deleted %d files of Litestream: %s holds blocks to %d", deleted, r.dir, end))
}

// removeLitestreamState removes what Litestream kept beside the database.
func removeLitestreamState(ctx context.Context, dbPath string) {
	dir, base := filepath.Split(dbPath)
	for _, p := range []string{filepath.Join(dir, "."+base+"-litestream"), dbPath + ".litestream-lock"} {
		if _, err := os.Lstat(p); err != nil {
			continue
		}
		if err := os.RemoveAll(p); err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("could not remove %s, which Litestream left", p), "err", err)
			continue
		}
		slog.InfoContext(ctx, fmt.Sprintf("removed %s, which Litestream left", p))
	}
}

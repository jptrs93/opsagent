package backup

import (
	"cmp"
	"fmt"
	"path"
	"slices"
	"strings"
)

const (
	filePrefix     = "blocks_"
	plainSuffix    = ".bin"
	gzipSuffix     = ".bin.gz"
	formatDirLabel = "format"
)

type file struct {
	Key        string
	First      int64
	Last       int64
	Size       int64
	Compressed bool
}

func fileName(first, last int64, compressed bool) string {
	name := fmt.Sprintf("%s%012d_%012d", filePrefix, first, last)
	if compressed {
		return name + gzipSuffix
	}
	return name + plainSuffix
}

func formatDir(format int) string { return fmt.Sprintf("%s%d", formatDirLabel, format) }

func parseFormatDir(name string) (int, bool) {
	var format int
	if _, err := fmt.Sscanf(name, formatDirLabel+"%d", &format); err != nil || formatDir(format) != name {
		return 0, false
	}
	return format, true
}

func parseFile(obj Object) (file, bool) {
	name := path.Base(obj.Key)
	compressed := strings.HasSuffix(name, gzipSuffix)
	var first, last int64
	if _, err := fmt.Sscanf(name, filePrefix+"%d_%d", &first, &last); err != nil {
		return file{}, false
	}
	if first < 1 || last < first || fileName(first, last, compressed) != name {
		return file{}, false
	}
	return file{Key: obj.Key, First: first, Last: last, Size: obj.Size, Compressed: compressed}, true
}

// descriptor is what the bucket holds for one storage format.
type descriptor struct {
	files []file
}

func newDescriptor(objects []Object) (*descriptor, []string) {
	d := &descriptor{}
	var unknown []string
	for _, obj := range objects {
		f, ok := parseFile(obj)
		if !ok {
			unknown = append(unknown, obj.Key)
			continue
		}
		d.files = append(d.files, f)
	}
	return d, unknown
}

func (d *descriptor) add(f file) {
	d.files = slices.DeleteFunc(d.files, func(g file) bool { return g.Key == f.Key })
	d.files = append(d.files, f)
}

func (d *descriptor) remove(keys []string) {
	gone := make(map[string]bool, len(keys))
	for _, k := range keys {
		gone[k] = true
	}
	d.files = slices.DeleteFunc(d.files, func(f file) bool { return gone[f.Key] })
}

// cover is the run of files that holds every block from 1 to end, each file
// reaching furthest from where the one before it ends. A file that cover
// leaves out and that ends at or before end is redundant.
func (d *descriptor) cover() (chosen []file, redundant []file, end int64) {
	fs := slices.Clone(d.files)
	slices.SortFunc(fs, func(a, b file) int {
		if c := cmp.Compare(a.First, b.First); c != 0 {
			return c
		}
		return cmp.Compare(b.Last, a.Last)
	})
	picked := map[string]bool{}
	next := int64(1)
	i := 0
	for {
		best := -1
		for i < len(fs) && fs[i].First <= next {
			if fs[i].Last >= next && (best < 0 || fs[i].Last > fs[best].Last) {
				best = i
			}
			i++
		}
		if best < 0 {
			break
		}
		chosen = append(chosen, fs[best])
		picked[fs[best].Key] = true
		next = fs[best].Last + 1
	}
	end = next - 1
	for _, f := range fs {
		if !picked[f.Key] && f.Last <= end {
			redundant = append(redundant, f)
		}
	}
	return chosen, redundant, end
}

// final reports whether a file is closed: it reached the target size, and
// no merge writes it again.
func final(f file, targetSize int64) bool {
	return f.Compressed || f.Size >= targetSize
}

type compaction struct {
	from, to int64
	tail     []file
	delete   []string
}

// plan is the merge of the files after the last closed file of the cover
// into a growing file, when there are minFiles of them, and the removal of
// the redundant files, which does not wait for a merge.
func (d *descriptor) plan(targetSize int64, minFiles int) (compaction, bool) {
	chosen, redundant, _ := d.cover()
	start := 0
	for i, f := range chosen {
		if final(f, targetSize) {
			start = i + 1
		}
	}
	var c compaction
	if tail := chosen[start:]; len(tail) >= max(minFiles, 2) {
		c.tail = tail
		c.from, c.to = tail[0].First, tail[len(tail)-1].Last
		for _, f := range tail {
			c.delete = append(c.delete, f.Key)
		}
	}
	for _, f := range redundant {
		c.delete = append(c.delete, f.Key)
	}
	return c, len(c.delete) > 0
}

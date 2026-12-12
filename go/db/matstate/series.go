package matstate

import "github.com/jptrs93/opsagent/go/datamodel"

// A SeriesTree and its chunks are not changed once they are in a MatState: a
// write makes new ones, and a reader keeps the ones it was given.
type SeriesTree struct {
	Page    uint32
	Head    datamodel.SeriesHead
	Top     *Chunk
	Orphans []Orphans
}

type Chunk struct {
	Page     uint32
	Root     datamodel.ChunkRoot
	Children []*Chunk
}

type Orphans struct {
	RootSeq uint64
	Pages   []uint32
}

func (s *SeriesTree) ChunkRoots() []*datamodel.ChunkRoot {
	if s.Top == nil {
		return nil
	}
	return chunkRoots(nil, s.Top)
}

func chunkRoots(roots []*datamodel.ChunkRoot, chunk *Chunk) []*datamodel.ChunkRoot {
	for _, child := range chunk.Children {
		roots = chunkRoots(roots, child)
	}
	return append(roots, &chunk.Root)
}

func (s *SeriesTree) freeOrphans(oldestReader uint64, free *FreePages) {
	for len(s.Orphans) > 0 && oldestReader >= s.Orphans[0].RootSeq {
		free.Free(s.Orphans[0].Pages)
		s.Orphans = s.Orphans[1:]
	}
}

func loadAll(file *PageFile, series []datamodel.Series, free *FreePages) (map[uint32]*SeriesTree, error) {
	loaded := make(map[uint32]*SeriesTree, len(series))
	for _, stated := range series {
		tree, err := loadSeries(file, stated.Table, free)
		if err != nil {
			return nil, err
		}
		loaded[stated.EntityType] = tree
	}
	return loaded, nil
}

func loadSeries(file *PageFile, page uint32, free *FreePages) (*SeriesTree, error) {
	free.claim(page)
	bytes, err := file.ReadPage(page)
	if err != nil {
		return nil, err
	}
	root, reason := decodeSeriesRoot(bytes)
	if reason != notCorrupt {
		return nil, &Corrupt{Page: page, Reason: reason}
	}
	series := &SeriesTree{Page: page, Head: root.Head}
	if root.Chunk != nil {
		if series.Top, err = loadChunk(file, page, *root.Chunk, free); err != nil {
			return nil, err
		}
	}
	for _, root := range series.ChunkRoots() {
		series.Head.Elements += uint64(root.Elements)
	}
	return series, nil
}

func loadChunk(file *PageFile, page uint32, root datamodel.ChunkRoot, free *FreePages) (*Chunk, error) {
	for _, dataPage := range root.DataExtPages {
		free.claim(dataPage)
	}
	var children []*Chunk
	for _, child := range root.Children {
		free.claim(child)
		bytes, err := file.ReadPage(child)
		if err != nil {
			return nil, err
		}
		childRoot, reason := decodeChunkRoot(bytes)
		if reason != notCorrupt {
			return nil, &Corrupt{Page: child, Reason: reason}
		}
		loaded, err := loadChunk(file, child, childRoot, free)
		if err != nil {
			return nil, err
		}
		children = append(children, loaded)
	}
	return &Chunk{Page: page, Root: root, Children: children}, nil
}

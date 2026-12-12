package matstate

import (
	"cmp"
	"slices"

	"github.com/jptrs93/opsagent/go/datamodel"
)

type IndexEntry struct {
	EntityType uint32
	EntityID   uint64
	Version    uint32
	WriteSeq   uint64
}

func indexEntryOf(entityType uint32, element *datamodel.Element) IndexEntry {
	return IndexEntry{
		EntityType: entityType,
		EntityID:   element.Key.EntityID,
		Version:    element.Key.Version,
		WriteSeq:   element.WriteSeq,
	}
}

type entityRef struct {
	entityType uint32
	entityID   uint64
}

type written struct {
	version  uint32
	writeSeq uint64
}

func compareWritten(a written, b written) int {
	return cmp.Or(cmp.Compare(a.version, b.version), cmp.Compare(a.writeSeq, b.writeSeq))
}

// The Rust engine holds one ordered set of entries. Go has no ordered set, so
// the index is a map from an entity to its versions in order. An entity with
// no version has no entry in the map.
type Index struct {
	entities map[entityRef][]written
	count    int
}

func (ix *Index) Len() int {
	return ix.count
}

func (ix *Index) insert(entry IndexEntry) bool {
	if ix.entities == nil {
		ix.entities = make(map[entityRef][]written)
	}
	ref := entityRef{entry.EntityType, entry.EntityID}
	versions := ix.entities[ref]
	added := written{entry.Version, entry.WriteSeq}
	at, found := slices.BinarySearchFunc(versions, added, compareWritten)
	if found {
		return false
	}
	ix.entities[ref] = slices.Insert(versions, at, added)
	ix.count++
	return true
}

func (ix *Index) remove(entry IndexEntry) bool {
	ref := entityRef{entry.EntityType, entry.EntityID}
	versions := ix.entities[ref]
	removed := written{entry.Version, entry.WriteSeq}
	at, found := slices.BinarySearchFunc(versions, removed, compareWritten)
	if !found {
		return false
	}
	if len(versions) == 1 {
		delete(ix.entities, ref)
	} else {
		ix.entities[ref] = slices.Delete(versions, at, at+1)
	}
	ix.count--
	return true
}

func (ix *Index) writtenOf(entityType uint32, entityID uint64, firstVersion uint32, lastVersion uint32) []IndexEntry {
	versions := ix.entities[entityRef{entityType, entityID}]
	from, _ := slices.BinarySearchFunc(versions, written{firstVersion, 0}, compareWritten)
	var entries []IndexEntry
	for _, written := range versions[from:] {
		if written.version > lastVersion {
			break
		}
		entries = append(entries, IndexEntry{entityType, entityID, written.version, written.writeSeq})
	}
	return entries
}

func loadIndex(file *PageFile, series map[uint32]*SeriesTree) (Index, error) {
	var index Index
	for entityType, tree := range series {
		for _, root := range tree.ChunkRoots() {
			elements, err := readElements(root, file.File, file.PageSize)
			if err != nil {
				return Index{}, err
			}
			for at := range elements {
				index.insert(indexEntryOf(entityType, &elements[at]))
			}
		}
	}
	return index, nil
}

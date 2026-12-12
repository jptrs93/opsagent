package main

import (
	"cmp"
	"fmt"
	"math"
	"slices"
	"time"

	"github.com/jptrs93/opsagent/go/datamodel"
	"github.com/jptrs93/opsagent/go/db/matstate"
)

const (
	lookups        = 1000
	prunedVersions = 1000
	prunedEntities = 200
)

var scanShares = [3]uint64{10, 100, 1000}

type asked struct {
	entityType uint32
	element    datamodel.Element
	versions   []datamodel.Element
}

type placed struct {
	entityType uint32
	position   uint64
}

type scan struct {
	entityType uint32
	from       uint64
	writeSeq   uint64
}

type entityOf struct {
	entityType uint32
	entityID   uint64
}

type versionOf struct {
	entityType uint32
	key        datamodel.ElementKey
}

func must(holds bool, what string, of ...any) {
	if !holds {
		panic(fmt.Sprintf(what, of...))
	}
}

func run(name string, store *matStore, log *log) error {
	var all []asked
	for _, chosen := range chosen(log, 11, lookups) {
		all = append(all, asked{
			entityType: chosen.entityType,
			element:    log.element(chosen.entityType, chosen.position),
			versions:   log.versions(chosen.entityType, chosen.position),
		})
	}
	var byKey []*asked
	for at := range all {
		sameKey := 0
		for _, version := range all[at].versions {
			if version.Key == all[at].element.Key {
				sameKey++
			}
		}
		if sameKey == 1 {
			byKey = append(byKey, &all[at])
		}
	}

	started := time.Now()
	found := make([]*datamodel.Element, 0, len(byKey))
	for _, asked := range byKey {
		element, err := store.byKey(asked.entityType, asked.element.Key)
		if err != nil {
			return err
		}
		found = append(found, element)
	}
	taken := time.Since(started)
	for at, asked := range byKey {
		must(found[at] != nil && found[at].Equal(&asked.element), "%+v", asked.element.Key)
	}
	report(name, "lookups by key", len(byKey), len(byKey), taken)

	started = time.Now()
	found = make([]*datamodel.Element, 0, len(all))
	for at := range all {
		element, err := store.newest(all[at].entityType, all[at].element.Key.EntityID)
		if err != nil {
			return err
		}
		found = append(found, element)
	}
	taken = time.Since(started)
	for at := range all {
		newest := &all[at].versions[0]
		for version := range all[at].versions {
			if all[at].versions[version].Key.Version >= newest.Key.Version {
				newest = &all[at].versions[version]
			}
		}
		must(found[at] != nil && found[at].Equal(newest), "the newest of %+v", all[at].element.Key)
	}
	report(name, "lookups of the newest version of an entity", len(all), len(all), taken)

	started = time.Now()
	histories := make([][]datamodel.Element, 0, len(all))
	for at := range all {
		history, err := store.history(all[at].entityType, all[at].element.Key.EntityID)
		if err != nil {
			return err
		}
		histories = append(histories, history)
	}
	taken = time.Since(started)
	read := 0
	for at := range all {
		must(same(histories[at], all[at].versions), "the versions of %+v", all[at].element.Key)
		read += len(histories[at])
	}
	report(name, "reads of every version of an entity", len(all), read, taken)

	var scans []scan
	for _, entityType := range log.entityTypes {
		elements := log.elements(entityType)
		for _, share := range scanShares {
			from := elements - elements/share
			if from == elements {
				continue
			}
			writeSeq := log.element(entityType, from).WriteSeq
			for from > 0 && log.element(entityType, from-1).WriteSeq == writeSeq {
				from--
			}
			scans = append(scans, scan{entityType: entityType, from: from, writeSeq: writeSeq})
		}
	}
	started = time.Now()
	scanned := make([][]datamodel.Element, 0, len(scans))
	for _, scan := range scans {
		elements, err := store.writtenFrom(scan.entityType, scan.writeSeq)
		if err != nil {
			return err
		}
		scanned = append(scanned, elements)
	}
	taken = time.Since(started)
	read = 0
	for at, scan := range scans {
		elements := log.elements(scan.entityType)
		must(uint64(len(scanned[at])) == elements-scan.from, "the scan of %d", scan.entityType)
		for of := range scanned[at] {
			expected := log.element(scan.entityType, scan.from+uint64(of))
			must(scanned[at][of].Equal(&expected), "%+v", expected.Key)
		}
		read += len(scanned[at])
	}
	report(name, "scans of a series from a write sequence", len(scans), read, taken)

	return prune(name, store, log)
}

func prune(name string, store *matStore, log *log) error {
	isEntity := make(map[entityOf]bool)
	for _, chosen := range chosen(log, 131, prunedEntities) {
		entityID := log.element(chosen.entityType, chosen.position).Key.EntityID
		isEntity[entityOf{chosen.entityType, entityID}] = true
	}
	isVersion := make(map[versionOf]bool)
	for _, chosen := range chosen(log, 97, prunedVersions) {
		key := log.element(chosen.entityType, chosen.position).Key
		if !isEntity[entityOf{chosen.entityType, key.EntityID}] {
			isVersion[versionOf{chosen.entityType, key}] = true
		}
	}
	entities := make([]entityOf, 0, len(isEntity))
	for entity := range isEntity {
		entities = append(entities, entity)
	}
	slices.SortFunc(entities, func(a, b entityOf) int {
		return cmp.Or(cmp.Compare(a.entityType, b.entityType), cmp.Compare(a.entityID, b.entityID))
	})
	versions := make([]versionOf, 0, len(isVersion))
	for version := range isVersion {
		versions = append(versions, version)
	}
	slices.SortFunc(versions, func(a, b versionOf) int {
		return cmp.Or(
			cmp.Compare(a.entityType, b.entityType),
			cmp.Compare(a.key.EntityID, b.key.EntityID),
			cmp.Compare(a.key.Version, b.key.Version),
		)
	})
	held := func(entityType uint32, key datamodel.ElementKey) bool {
		return !isEntity[entityOf{entityType, key.EntityID}] && !isVersion[versionOf{entityType, key}]
	}
	prunedOfVersions, prunedOfEntities := 0, 0
	for _, entityType := range log.entityTypes {
		for position := uint64(0); position < log.elements(entityType); position++ {
			key := log.element(entityType, position).Key
			if isEntity[entityOf{entityType, key.EntityID}] {
				prunedOfEntities++
			} else if !held(entityType, key) {
				prunedOfVersions++
			}
		}
	}

	started := time.Now()
	for _, version := range versions {
		if err := store.pruneVersion(version.entityType, version.key); err != nil {
			return err
		}
	}
	if err := store.flush(); err != nil {
		return err
	}
	report(name, "prunes of a version", len(versions), prunedOfVersions, time.Since(started))
	started = time.Now()
	for _, entity := range entities {
		if err := store.pruneEntity(entity.entityType, entity.entityID); err != nil {
			return err
		}
	}
	if err := store.flush(); err != nil {
		return err
	}
	report(name, "prunes of an entity with its versions", len(entities), prunedOfEntities, time.Since(started))

	started = time.Now()
	read := 0
	for _, entityType := range log.entityTypes {
		found, err := store.every(entityType)
		if err != nil {
			return err
		}
		at := 0
		for position := uint64(0); position < log.elements(entityType); position++ {
			expected := log.element(entityType, position)
			if !held(entityType, expected.Key) {
				continue
			}
			must(at < len(found) && found[at].Equal(&expected), "%+v", expected.Key)
			at++
		}
		must(at == len(found), "an element past the last")
		read += len(found)
	}
	for _, version := range versions {
		found, err := store.byKey(version.entityType, version.key)
		if err != nil {
			return err
		}
		must(found == nil, "%+v", version.key)
	}
	for _, entity := range entities {
		newest, err := store.newest(entity.entityType, entity.entityID)
		if err != nil {
			return err
		}
		history, err := store.history(entity.entityType, entity.entityID)
		if err != nil {
			return err
		}
		must(newest == nil && len(history) == 0, "the pruned entity %d", entity.entityID)
	}
	fmt.Printf("%s: every element read after the prunes and compared in %s, %d elements\n",
		name, rounded(time.Since(started)), read)
	return nil
}

func chosen(log *log, seed uint64, count int) []placed {
	total := uint64(0)
	for _, entityType := range log.entityTypes {
		total += log.elements(entityType)
	}
	random := seed
	chosen := make([]placed, 0, count)
next:
	for len(chosen) < count {
		random = random*6364136223846793005 + 1442695040888963407
		position := (random >> 11) % total
		for _, entityType := range log.entityTypes {
			elements := log.elements(entityType)
			if position < elements {
				chosen = append(chosen, placed{entityType, position})
				continue next
			}
			position -= elements
		}
		panic("a position below the count of the elements")
	}
	return chosen
}

func same(a []datamodel.Element, b []datamodel.Element) bool {
	return slices.EqualFunc(a, b, func(a, b datamodel.Element) bool { return a.Equal(&b) })
}

func report(name string, what string, asked int, read int, taken time.Duration) {
	each := taken / time.Duration(max(asked, 1))
	fmt.Printf("%s: %d %s in %s, %s each, %d elements\n", name, asked, what, rounded(taken), rounded(each), read)
}

// A time as the Rust replay prints it, with two decimals in the largest unit
// that leaves it at 1 or more.
func rounded(taken time.Duration) string {
	nanos := float64(taken.Nanoseconds())
	switch {
	case taken >= time.Second:
		return fmt.Sprintf("%.2fs", nanos/1e9)
	case taken >= time.Millisecond:
		return fmt.Sprintf("%.2fms", nanos/1e6)
	case taken >= time.Microsecond:
		return fmt.Sprintf("%.2fµs", nanos/1e3)
	}
	return fmt.Sprintf("%.2fns", nanos)
}

type matStore struct {
	state       *matstate.MatState
	blocksASync uint64
	unsynced    uint64
}

func (s *matStore) writtenIn(entityType uint32, first uint64, last uint64) ([]datamodel.Element, error) {
	readers, mark := s.state.InitQuery(entityType, func(roots []*datamodel.ChunkRoot) []*datamodel.ChunkRoot {
		var holding []*datamodel.ChunkRoot
		for _, root := range roots {
			if chunkFirst, chunkLast := matstate.WriteSeqRange(root); chunkFirst <= last && first <= chunkLast {
				holding = append(holding, root)
			}
		}
		return holding
	})
	s.state.FinishQuery(mark)
	var elements []datamodel.Element
	for at := range readers {
		read, err := readers[at].ReadWrittenIn(first, last)
		if err != nil {
			return nil, err
		}
		elements = append(elements, read...)
	}
	return elements, nil
}

func (s *matStore) pruned(prune func(write *matstate.Write) error) error {
	block := s.state.Root.Block
	write := s.state.BeginWrite()
	defer write.Abort()
	if err := prune(write); err != nil {
		return err
	}
	write.Commit(block)
	s.unsynced++
	if s.unsynced == s.blocksASync {
		return s.flush()
	}
	return nil
}

func (s *matStore) byKey(entityType uint32, key datamodel.ElementKey) (*datamodel.Element, error) {
	element, found, err := s.state.Get(entityType, key)
	if err != nil || !found {
		return nil, err
	}
	return &element, nil
}

func (s *matStore) newest(entityType uint32, entityID uint64) (*datamodel.Element, error) {
	written := s.state.WrittenOfEntity(entityType, entityID)
	if len(written) == 0 {
		return nil, nil
	}
	writeSeq := written[len(written)-1].WriteSeq
	elements, err := s.writtenIn(entityType, writeSeq, writeSeq)
	if err != nil {
		return nil, err
	}
	var newest *datamodel.Element
	for at := range elements {
		element := &elements[at]
		if element.Key.EntityID == entityID && (newest == nil || element.Key.Version >= newest.Key.Version) {
			newest = element
		}
	}
	return newest, nil
}

func (s *matStore) history(entityType uint32, entityID uint64) ([]datamodel.Element, error) {
	written := s.state.WrittenOfEntity(entityType, entityID)
	if len(written) == 0 {
		return nil, nil
	}
	first, last := uint64(math.MaxUint64), uint64(0)
	for _, entry := range written {
		first, last = min(first, entry.WriteSeq), max(last, entry.WriteSeq)
	}
	elements, err := s.writtenIn(entityType, first, last)
	if err != nil {
		return nil, err
	}
	return slices.DeleteFunc(elements, func(element datamodel.Element) bool {
		return element.Key.EntityID != entityID
	}), nil
}

func (s *matStore) writtenFrom(entityType uint32, writeSeq uint64) ([]datamodel.Element, error) {
	return s.writtenIn(entityType, writeSeq, math.MaxUint64)
}

func (s *matStore) every(entityType uint32) ([]datamodel.Element, error) {
	readers, mark := s.state.InitQuery(entityType, nil)
	s.state.FinishQuery(mark)
	var elements []datamodel.Element
	for at := range readers {
		read, err := readers[at].ReadElements()
		if err != nil {
			return nil, err
		}
		elements = append(elements, read...)
	}
	return elements, nil
}

func (s *matStore) pruneVersion(entityType uint32, key datamodel.ElementKey) error {
	return s.pruned(func(write *matstate.Write) error { return write.PruneVersion(entityType, key) })
}

func (s *matStore) pruneEntity(entityType uint32, entityID uint64) error {
	return s.pruned(func(write *matstate.Write) error { return write.PruneEntity(entityType, entityID) })
}

func (s *matStore) flush() error {
	if s.unsynced == 0 {
		return nil
	}
	s.unsynced = 0
	return s.state.Sync()
}

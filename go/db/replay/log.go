package main

import (
	"bytes"
	"errors"
	"os"
	"slices"

	"github.com/jptrs93/opsagent/go/datamodel"
)

type seriesElements struct {
	entityType uint32
	elements   []datamodel.Element
}

type block struct {
	meta     datamodel.BlockMeta
	elements []seriesElements
}

type log struct {
	repeats       uint64
	entityTypes   []uint32
	written       map[uint32][]datamodel.Element
	once          []block
	blockSeqs     uint64
	coreSeqs      uint64
	reportedSeqs  uint64
	reportedTypes map[uint32]bool
	entityIDs     uint64
	ofEntity      map[uint32]map[uint64][]uint64
}

const logHeader = "opslog 1\n"

func readLog(file string, repeats uint64) (*log, error) {
	exported, err := os.ReadFile(file)
	if err != nil {
		return nil, err
	}
	if !bytes.HasPrefix(exported, []byte(logHeader)) {
		return nil, errors.New("not a log that the Rust replay exported")
	}
	reader := datamodel.Reader{Bytes: exported[len(logHeader):]}
	read := &log{
		repeats:       repeats,
		written:       make(map[uint32][]datamodel.Element),
		reportedTypes: make(map[uint32]bool),
		ofEntity:      make(map[uint32]map[uint64][]uint64),
	}
	number := func() uint64 {
		value, err := reader.Varint()
		if err != nil {
			panic("a number of the exported log")
		}
		return value
	}
	body := func() []byte {
		body, err := reader.LenPrefixed()
		if err != nil {
			panic("a body of the exported log")
		}
		return body
	}
	for count := number(); count > 0; count-- {
		read.reportedTypes[uint32(number())] = true
	}
	for blocks := number(); blocks > 0; blocks-- {
		meta, err := datamodel.DecodeBlockMeta(body())
		if err != nil {
			return nil, err
		}
		added := block{meta: meta}
		for types := number(); types > 0; types-- {
			of := seriesElements{entityType: uint32(number())}
			for elements := number(); elements > 0; elements-- {
				element, err := datamodel.DecodeElement(body())
				if err != nil {
					return nil, err
				}
				of.elements = append(of.elements, element)
			}
			added.elements = append(added.elements, of)
			read.written[of.entityType] = append(read.written[of.entityType], of.elements...)
		}
		read.once = append(read.once, added)
	}
	if !reader.IsEmpty() {
		return nil, errors.New("bytes after the last block of the exported log")
	}
	for entityType, elements := range read.written {
		read.entityTypes = append(read.entityTypes, entityType)
		ofType := make(map[uint64][]uint64)
		for position := range elements {
			entityID := elements[position].Key.EntityID
			ofType[entityID] = append(ofType[entityID], uint64(position))
			read.entityIDs = max(read.entityIDs, entityID+1)
		}
		read.ofEntity[entityType] = ofType
	}
	slices.Sort(read.entityTypes)
	last := &read.once[len(read.once)-1].meta
	read.blockSeqs = last.BlockSeq
	read.coreSeqs = last.Seal.Core.WriteSeq
	read.reportedSeqs = last.Seal.Reported.WriteSeq
	return read, nil
}

func (l *log) blocks(repeat uint64) []block {
	blocks := make([]block, len(l.once))
	for at := range l.once {
		once := &l.once[at]
		meta := once.meta
		meta.BlockSeq += repeat * l.blockSeqs
		meta.Seal.Core.WriteSeq += repeat * l.coreSeqs
		meta.Seal.Reported.WriteSeq += repeat * l.reportedSeqs
		written := make([]seriesElements, len(once.elements))
		for of := range once.elements {
			entityType := once.elements[of].entityType
			elements := slices.Clone(once.elements[of].elements)
			for element := range elements {
				elements[element].Key.EntityID += repeat * l.entityIDs
				elements[element].WriteSeq += repeat * l.writeSeqs(entityType)
			}
			written[of] = seriesElements{entityType: entityType, elements: elements}
		}
		blocks[at] = block{meta: meta, elements: written}
	}
	return blocks
}

func (l *log) blockCount() uint64 {
	return uint64(len(l.once)) * l.repeats
}

func (l *log) elements(entityType uint32) uint64 {
	return uint64(len(l.written[entityType])) * l.repeats
}

func (l *log) element(entityType uint32, position uint64) datamodel.Element {
	once := l.written[entityType]
	element := once[position%uint64(len(once))]
	repeat := position / uint64(len(once))
	element.Key.EntityID += repeat * l.entityIDs
	element.WriteSeq += repeat * l.writeSeqs(entityType)
	return element
}

func (l *log) versions(entityType uint32, position uint64) []datamodel.Element {
	once := l.written[entityType]
	length := uint64(len(once))
	entityID := once[position%length].Key.EntityID
	first := position / length * length
	var versions []datamodel.Element
	for _, at := range l.ofEntity[entityType][entityID] {
		versions = append(versions, l.element(entityType, first+at))
	}
	return versions
}

func (l *log) writeSeqs(entityType uint32) uint64 {
	if l.reportedTypes[entityType] {
		return l.reportedSeqs
	}
	return l.coreSeqs
}

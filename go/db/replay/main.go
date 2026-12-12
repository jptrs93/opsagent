package main

import (
	"bytes"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"time"

	"github.com/jptrs93/opsagent/go/db/matstate"
)

func main() {
	if err := replay(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "Error:", err)
		os.Exit(1)
	}
}

func replay(args []string) error {
	if len(args) < 4 {
		return errors.New("usage: replay <exported log> <directory for the files> <page size in bytes> <times the log is written> [<run>...]")
	}
	logFile, outDir, only := args[0], args[1], args[4:]
	pageBytes, err := strconv.ParseUint(args[2], 10, 32)
	if err != nil {
		return err
	}
	repeats, err := strconv.ParseUint(args[3], 10, 64)
	if err != nil {
		return err
	}
	log, err := readLog(logFile, repeats)
	if err != nil {
		return err
	}
	elements, payload := uint64(0), uint64(0)
	for _, written := range log.written {
		elements += uint64(len(written))
		for at := range written {
			payload += uint64(len(written[at].Metadata) + len(written[at].Value))
		}
	}
	fmt.Printf("log: %d blocks, %d elements of %d entity types, %d bytes of metadata and values\n",
		log.blockCount(), elements*log.repeats, len(log.written), payload*log.repeats)

	runs := []struct {
		name        string
		blocksASync uint64
	}{{"matstate", 1}, {"matstate-10", 10}, {"matstate-100", 100}}
	for _, run := range runs {
		if len(only) > 0 && !slices.Contains(only, run.name) {
			continue
		}
		stateFile := filepath.Join(outDir, "state-go-"+run.name+".mat")
		taken, size, err := replayMatstate(stateFile, uint32(pageBytes), run.blocksASync, log)
		if err != nil {
			return err
		}
		fmt.Printf("go matstate, a sync every %d blocks: wrote in %s, file of %d bytes before the prunes\n",
			run.blocksASync, rounded(taken), size)
	}
	return nil
}

func replayMatstate(file string, pageBytes uint32, blocksASync uint64, log *log) (time.Duration, int64, error) {
	if pageBytes == 0 {
		return 0, 0, errors.New("a page size of 0")
	}
	state, err := matstate.Create(file, pageBytes)
	if err != nil {
		return 0, 0, err
	}
	taken, written := time.Duration(0), uint64(0)
	for repeat := uint64(0); repeat < log.repeats; repeat++ {
		blocks := log.blocks(repeat)
		started := time.Now()
		for at := range blocks {
			if err := writeBlock(state, &blocks[at]); err != nil {
				return 0, 0, err
			}
			written++
			if written%blocksASync == 0 || written == log.blockCount() {
				if err := state.Sync(); err != nil {
					return 0, 0, err
				}
			}
		}
		taken += time.Since(started)
	}
	fmt.Printf("go matstate: %d pages of %d bytes, %d free, root %d\n",
		state.File.PageCount, pageBytes, state.Free.FreeCount, state.Root.RootSeq)
	lastRoot := state.Root.AppendTo(nil)
	if err := state.Close(); err != nil {
		return 0, 0, err
	}
	stat, err := os.Stat(file)
	if err != nil {
		return 0, 0, err
	}

	started := time.Now()
	if state, err = matstate.Open(file, pageBytes); err != nil {
		return 0, 0, err
	}
	defer state.Close()
	fmt.Printf("go matstate: opened again, with an index of %d keys made in memory, in %s\n",
		state.Index.Len(), rounded(time.Since(started)))
	must(bytes.Equal(state.Root.AppendTo(nil), lastRoot), "the root after the open")
	blocks := log.blocks(log.repeats - 1)
	lastBlock := blocks[len(blocks)-1].meta
	must(bytes.Equal(state.Root.Block.AppendTo(nil), lastBlock.AppendTo(nil)), "the block of the root")
	must(len(state.Series) == len(log.written), "the series")
	chunks, dataPages, inRoots, largest := 0, 0, 0, 0
	blobBytes := uint64(0)
	for _, series := range state.Series {
		roots := series.ChunkRoots()
		chunks += len(roots)
		largest = max(largest, len(roots))
		for _, root := range roots {
			dataPages += len(root.DataExtPages)
			blobBytes += root.ByteLength
			inRoots += len(root.Data)
		}
	}
	fmt.Printf("go matstate: %d chunks with %d bytes of blobs, in %d data pages and %d bytes in %d root pages\n",
		chunks, blobBytes, dataPages, inRoots, chunks)
	fmt.Printf("go matstate: %d chunks in the largest series\n", largest)

	started = time.Now()
	for _, entityType := range log.entityTypes {
		readers, mark := state.InitQuery(entityType, nil)
		state.FinishQuery(mark)
		position := uint64(0)
		for at := range readers {
			elements, err := readers[at].ReadElements()
			if err != nil {
				return 0, 0, err
			}
			for of := range elements {
				expected := log.element(entityType, position)
				must(elements[of].Equal(&expected), "the element of %+v", expected.Key)
				position++
			}
		}
		must(position == log.elements(entityType), "the elements of %d", entityType)
		must(state.Series[entityType].Head.Elements == position, "the head of %d", entityType)
	}
	fmt.Printf("go matstate: read every element back in %s\n", rounded(time.Since(started)))

	store := &matStore{state: state, blocksASync: blocksASync}
	if err := run("go matstate", store, log); err != nil {
		return 0, 0, err
	}
	deadBytes := uint64(0)
	for _, series := range state.Series {
		for _, root := range series.ChunkRoots() {
			deadBytes += matstate.DeadBytes(root)
		}
	}
	fmt.Printf("go matstate: %d pages after the prunes, %d free, %d bytes of dead records\n",
		state.File.PageCount, state.Free.FreeCount, deadBytes)
	return taken, stat.Size(), nil
}

func writeBlock(state *matstate.MatState, block *block) error {
	write := state.BeginWrite()
	defer write.Abort()
	for _, of := range block.elements {
		if err := write.Add(of.entityType, of.elements); err != nil {
			return err
		}
	}
	write.Commit(block.meta)
	return nil
}

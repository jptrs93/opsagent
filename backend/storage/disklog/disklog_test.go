package disklog

import (
	"bytes"
	"context"
	"database/sql"
	"path/filepath"
	"strings"
	"testing"

	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/storage/blocklog"
	log2 "github.com/jptrs93/opsagent/backend/storage/primarydb2"
	_ "modernc.org/sqlite"
)

var tenant = blocklog.TenantID{1, 2, 3}

func block(seq uint64) dm.Block {
	value := &dm.PlainValue{ID: seq, Key: "name", Value: "value", SpaceID: 5}
	return dm.Block{Seq: seq, Epoch: 1, Time: int64(1000 + seq), Core: []dm.Event{{
		Header:    dm.EventHeader{AuthorKind: dm.AuthorKindUser, Author: 1},
		Mutations: []dm.Mutation{{Header: dm.MutationHeader{EntityType: uint32(dm.TypePlainValue), EntityID: seq, Version: 1, Kind: dm.MutationKindCreate}, Value: value}},
	}}}
}

func database(t *testing.T, blocks uint64) *sql.DB {
	t.Helper()
	db, err := sql.Open("sqlite", "file:"+filepath.Join(t.TempDir(), "log.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	tx, err := db.Begin()
	if err != nil {
		t.Fatal(err)
	}
	if err = log2.Create(context.Background(), tx); err != nil {
		t.Fatal(err)
	}
	if err = tx.Commit(); err != nil {
		t.Fatal(err)
	}
	for seq := uint64(1); seq <= blocks; seq++ {
		appendBlock(t, db, seq)
	}
	return db
}

func appendBlock(t *testing.T, db *sql.DB, seq uint64) {
	t.Helper()
	tx, err := db.Begin()
	if err != nil {
		t.Fatal(err)
	}
	if err = log2.Append(context.Background(), tx, block(seq), nil); err != nil {
		t.Fatal(err)
	}
	if err = tx.Commit(); err != nil {
		t.Fatal(err)
	}
}

func files(t *testing.T, dir string) *blocklog.Log {
	t.Helper()
	l, err := blocklog.Open(dir, blocklog.ChunkBytes)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(l.Close)
	return l
}

func TestLevelAppendsWhatTheFilesLack(t *testing.T) {
	db := database(t, 3)
	l := files(t, t.TempDir())
	if n, err := Level(t.Context(), db, l, tenant); err != nil || n != 3 {
		t.Fatalf("appended %d, %v", n, err)
	}
	appendBlock(t, db, 4)
	appendBlock(t, db, 5)
	if n, err := Level(t.Context(), db, l, tenant); err != nil || n != 2 || l.Head(tenant) != 5 {
		t.Fatalf("appended %d, head %d, %v", n, l.Head(tenant), err)
	}
	if n, err := Level(t.Context(), db, l, tenant); err != nil || n != 0 {
		t.Fatalf("appended %d, %v", n, err)
	}
	err := log2.Replay(t.Context(), db, func(b dm.Block) error {
		want, err := b.EncodeUnsigned()
		if err != nil {
			return err
		}
		version, got, err := l.Get(tenant, b.Seq)
		if err != nil {
			return err
		}
		if version != BlockVersion || !bytes.Equal(got, want) {
			t.Fatalf("block %d differs", b.Seq)
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
}

func TestAppendFollowsACommit(t *testing.T) {
	db := database(t, 1)
	l := files(t, t.TempDir())
	if _, err := Level(t.Context(), db, l, tenant); err != nil {
		t.Fatal(err)
	}
	appendBlock(t, db, 2)
	if err := Append(l, tenant, sealed(t, db, 2)); err != nil {
		t.Fatal(err)
	}
	if n, err := Level(t.Context(), db, l, tenant); err != nil || n != 0 {
		t.Fatalf("appended %d, %v", n, err)
	}
}

func sealed(t *testing.T, db *sql.DB, seq uint64) dm.Block {
	t.Helper()
	var out dm.Block
	err := log2.Replay(t.Context(), db, func(b dm.Block) error {
		if b.Seq == seq {
			out = b
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	return out
}

func TestLevelRefusesFilesOfAnotherHistory(t *testing.T) {
	l := files(t, t.TempDir())
	if _, err := Level(t.Context(), database(t, 2), l, tenant); err != nil {
		t.Fatal(err)
	}
	other := database(t, 0)
	tx, err := other.Begin()
	if err != nil {
		t.Fatal(err)
	}
	b := block(1)
	b.Time = 7
	if err = log2.Append(t.Context(), tx, b, nil); err != nil {
		t.Fatal(err)
	}
	if err = tx.Commit(); err != nil {
		t.Fatal(err)
	}
	if _, err = Level(t.Context(), other, l, tenant); err == nil || !strings.Contains(err.Error(), "differs") {
		t.Fatalf("files of another history were accepted: %v", err)
	}
}

func TestLevelRefusesFilesAheadOfTheDatabase(t *testing.T) {
	l := files(t, t.TempDir())
	if _, err := Level(t.Context(), database(t, 3), l, tenant); err != nil {
		t.Fatal(err)
	}
	if _, err := Level(t.Context(), database(t, 2), l, tenant); err == nil || !strings.Contains(err.Error(), "ends at block 2") {
		t.Fatalf("files ahead of the database were accepted: %v", err)
	}
}

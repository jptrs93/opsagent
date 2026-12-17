// Package disklog keeps the block log files of the Rust primary level with
// the SQLite log. SQLite commits a block first and the files follow, so the
// files are never ahead of a database that was not replaced.
package disklog

import (
	"bytes"
	"context"
	"database/sql"
	"fmt"

	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/storage/blocklog"
	log2 "github.com/jptrs93/opsagent/backend/storage/primarydb2"
)

const (
	// BlockVersion is BLOCK_VERSION of rust/crates/engine/src/commit.rs.
	BlockVersion = 4
	groupBytes   = 4 << 20
)

func record(tenant blocklog.TenantID, b dm.Block) (blocklog.Record, error) {
	payload, err := b.EncodeUnsigned()
	return blocklog.Record{Tenant: tenant, Seq: b.Seq, Version: BlockVersion, Payload: payload}, err
}

func Append(log *blocklog.Log, tenant blocklog.TenantID, b dm.Block) error {
	r, err := record(tenant, b)
	if err != nil {
		return err
	}
	return log.Append([]blocklog.Record{r})
}

// Level compares every block the files hold with the database and appends
// the blocks the files lack. It returns the number of blocks appended.
func Level(ctx context.Context, db *sql.DB, log *blocklog.Log, tenant blocklog.TenantID) (uint64, error) {
	held := log.Head(tenant)
	var group []blocklog.Record
	var size int
	var last, appended uint64
	flush := func() error {
		if len(group) == 0 {
			return nil
		}
		if err := log.Append(group); err != nil {
			return err
		}
		appended += uint64(len(group))
		group, size = group[:0], 0
		return nil
	}
	err := log2.Replay(ctx, db, func(b dm.Block) error {
		r, err := record(tenant, b)
		if err != nil {
			return err
		}
		last = b.Seq
		if b.Seq <= held {
			version, payload, err := log.Get(tenant, b.Seq)
			if err != nil {
				return err
			}
			if version != BlockVersion || !bytes.Equal(payload, r.Payload) {
				return fmt.Errorf("block %d of the log files differs from the database", b.Seq)
			}
			return nil
		}
		if len(group) == blocklog.MaxRecords || (len(group) > 0 && size+len(r.Payload) > groupBytes) {
			if err := flush(); err != nil {
				return err
			}
		}
		group, size = append(group, r), size+len(r.Payload)
		return nil
	})
	if err != nil {
		return appended, err
	}
	if held > last {
		return 0, fmt.Errorf("the log files hold block %d and the database ends at block %d", held, last)
	}
	err = flush()
	return appended, err
}

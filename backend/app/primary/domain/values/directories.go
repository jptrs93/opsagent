package values

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func ListDirectories(q *pq.Queries) []*apigen.VaultDirectory {
	return erru.Must(q.ListVaultDirectories(context.Background()))
}

func DirectoryMeta(q *pq.Queries, directoryID uint64) (*apigen.VaultDirectory, bool) {
	row, err := q.GetVaultDirectoryByID(context.Background(), directoryID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, false
	}
	if err != nil {
		panic(fmt.Sprintf("GetVaultDirectoryByID: %v", err))
	}
	return row, true
}

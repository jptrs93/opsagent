package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// SystemConfigRevision is the live settings document with the metadata of
// the write that made it. The block of that write is its revision.
type SystemConfigRevision struct {
	Meta       apigen.WriteMetadata
	ConfigBlob []byte
}

func (q *Queries) GetSystemConfig(ctx context.Context) (SystemConfigRevision, error) {
	var i SystemConfigRevision
	err := q.db.QueryRowContext(ctx, `SELECT metadata, config_blob FROM system_config WHERE id = ?`, SystemConfigEntityID).Scan(metadataInto(&i.Meta), &i.ConfigBlob)
	return i, err
}

func (q *Queries) reduceSystemConfig(ctx context.Context, md *apigen.WriteMetadata, id uint64, cfg *apigen.SystemConfig) error {
	if cfg == nil {
		return fmt.Errorf("payload has no config")
	}
	value := *cfg
	value.ID = uint32(SystemConfigEntityID)
	apigen.FillClusterSettingDefaults(&value.Settings)
	return q.exec(ctx, `INSERT INTO system_config (id, config_blob, metadata) VALUES (?, ?, ?)
ON CONFLICT (id) DO UPDATE SET config_blob = excluded.config_blob, metadata = excluded.metadata`,
		id, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteSystemConfigRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM system_config WHERE id = ?`, id)
	return err
}

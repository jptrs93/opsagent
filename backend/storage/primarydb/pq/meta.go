package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// Every entity table holds the write metadata of its row in one column, as
// the encoding of apigen.WriteMetadata. The reducer builds it from the event
// of the write and the row before it.

type metadataColumn struct {
	md *apigen.WriteMetadata
}

func (c metadataColumn) Scan(src any) error {
	raw, ok := src.([]byte)
	if !ok {
		return fmt.Errorf("the metadata column holds %T", src)
	}
	md, err := apigen.DecodeWriteMetadata(raw)
	if err != nil {
		return err
	}
	*c.md = *md
	return nil
}

func metadataInto(md *apigen.WriteMetadata) sql.Scanner { return metadataColumn{md} }

func metadataBlob(md *apigen.WriteMetadata) []byte { return md.Encode() }

type entityTable struct {
	name, id string
}

var entityTables = map[apigen.CoreEntityType]entityTable{
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:               {"deployments", "id"},
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE:                 {"scheduled_instances", "id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE:                     {"nodes", "id"},
	apigen.CoreEntityType_CORE_ENTITY_SECRET:                   {"secrets", "id"},
	apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:              {"configs", "id"},
	apigen.CoreEntityType_CORE_ENTITY_ASSET:                    {"assets", "id"},
	apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:           {"network_policies", "id"},
	apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:      {"space_domain_policies", "id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:       {"node_access_policies", "id"},
	apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:    {"acme_issuance_attempts", "id"},
	apigen.CoreEntityType_CORE_ENTITY_SPACE:                    {"spaces", "id"},
	apigen.CoreEntityType_CORE_ENTITY_USER:                     {"users", "id"},
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:          {"value_directories", "id"},
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:          {"asset_directories", "id"},
	apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:     {"authz_grant_templates", "id"},
	apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:              {"authz_grants", "id"},
	apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:            {"system_config", "id"},
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:          {"scheduled_instance_status", "scheduled_instance_id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS:     {"node_observed_status", "node_id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:     {"node_reported_status", "node_id"},
	apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:            {"agent_sessions", "id"},
	apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:             {"user_sessions", "id"},
	apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET:          {"nix_store_resets", "id"},
	apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:              {"user_invites", "id"},
	apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY:            {"user_recoveries", "id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE:              {"node_invites", "id"},
	apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:     {"agent_session_invites", "id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:             {"node_profiles", "id"},
	apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT:          {"service_accounts", "id"},
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION:         {"instance_sessions", "id"},
	apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT:           {"secret_keyslots", "id"},
	apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY:                 {"root_keys", "id"},
	apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK:                {"log_chunks", "id"},
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK: {"deployment_metrics_chunks", "id"},
	apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK:       {"node_metrics_chunks", "id"},
}

// MetadataOf returns the write metadata of a live entity from its row, or
// nil when the entity has none.
func (q *Queries) MetadataOf(ctx context.Context, t apigen.CoreEntityType, id uint64) (*apigen.WriteMetadata, error) {
	table, ok := entityTables[t]
	if !ok {
		return nil, fmt.Errorf("metadata of %v: unknown entity type", t)
	}
	var md apigen.WriteMetadata
	err := q.db.QueryRowContext(ctx, `SELECT metadata FROM `+table.name+` WHERE `+table.id+` = ?`, id).Scan(metadataInto(&md))
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return &md, nil
}

// reduceStatus writes a status as the latest of its parent with query, and
// as the entry of its history that has the version of the write as its
// number with history.
func (q *Queries) reduceStatus(ctx context.Context, md *apigen.WriteMetadata, id uint64, history, query string, args ...any) error {
	if err := q.exec(ctx, query, args...); err != nil {
		return err
	}
	return q.exec(ctx, history, md.Authorship.Version, id)
}

// StatusVersion is the version of the latest status of an instance or a
// node, and 0 when it has none.
func (q *Queries) StatusVersion(ctx context.Context, t apigen.CoreEntityType, id uint64) (uint32, error) {
	md, err := q.MetadataOf(ctx, t, id)
	if err != nil || md == nil {
		return 0, err
	}
	return md.Authorship.Version, nil
}

func (q *Queries) exec(ctx context.Context, query string, args ...any) error {
	_, err := q.db.ExecContext(ctx, query, args...)
	return err
}

package pq

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/hex"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// reducedTypes are the entity types whose tables the reducer owns. Writers
// of these types pass mutations to Apply, which materialises them.
var reducedTypes = []apigen.CoreEntityType{
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT,
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE,
	apigen.CoreEntityType_CORE_ENTITY_NODE,
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_SECRET,
	apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE,
	apigen.CoreEntityType_CORE_ENTITY_ASSET,
	apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY,
	apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY,
	apigen.CoreEntityType_CORE_ENTITY_SPACE,
	apigen.CoreEntityType_CORE_ENTITY_USER,
	apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY,
	apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY,
	apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY,
	apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE,
	apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT,
	apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION,
	apigen.CoreEntityType_CORE_ENTITY_USER_SESSION,
	apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET,
	apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT,
	apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG,
	apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK,
	apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK,
	apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK,
	apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT,
	apigen.CoreEntityType_CORE_ENTITY_USER_INVITE,
	apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY,
	apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE,
	apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE,
	apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS,
	apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT,
	apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION,
	apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY,
	apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE,
}

var materialisedTables = []string{
	"value_keys", "secret_versions", "secrets", "config_versions", "configs", "value_directories",
	"asset_keys", "asset_versions", "assets", "asset_directories",
	"spaces", "users", "network_policies", "space_domain_policies", "node_access_policies", "authz_grant_templates", "authz_grants",
	"agent_sessions", "user_sessions", "nix_store_resets", "secret_keyslots", "system_config",
	"deployments", "deployment_versions", "scheduled_instances", "scheduled_instance_status", "scheduled_instance_status_history",
	"nodes", "node_observed_status", "node_observed_status_history", "node_reported_status", "node_reported_status_history",
	"log_chunks", "deployment_metrics_chunks", "node_metrics_chunks",
	"acme_issuance_attempts",
	"user_invites", "user_recoveries",
	"node_invites",
	"node_profiles",
	"service_accounts", "instance_sessions",
	"root_keys",
	"agent_session_invites",
}

// firstEntityID is the first id of a type. Deployment 1 and instance 1 are
// the proxy of every node, which is no entity, so the ids of deployments and
// of instances start at 2.
func firstEntityID(t apigen.CoreEntityType) uint64 {
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		return 2
	}
	return 1
}

// NextEntityID allocates the next id of a reduced type. Ids are never reused:
// the counter only moves forward, here and in the reducer.
func (q *Queries) NextEntityID(ctx context.Context, t apigen.CoreEntityType) (uint64, error) {
	var id uint64
	err := q.db.QueryRowContext(ctx, `INSERT INTO entity_ids (entity_type, next) VALUES (?, ?)
ON CONFLICT (entity_type) DO UPDATE SET next = next + 1
RETURNING next - 1`, int64(t), firstEntityID(t)+1).Scan(&id)
	return id, err
}

// PeekEntityID is the id NextEntityID would return, without taking it. An
// operation that may still reject reads its id here: the apply of the create
// moves the counter past it, so a rejection leaves the counter as it was.
func (q *Queries) PeekEntityID(ctx context.Context, t apigen.CoreEntityType) (uint64, error) {
	var id uint64
	err := q.db.QueryRowContext(ctx, `SELECT next FROM entity_ids WHERE entity_type = ?`, int64(t)).Scan(&id)
	if errors.Is(err, sql.ErrNoRows) {
		return firstEntityID(t), nil
	}
	return id, err
}

func (q *Queries) bumpEntityID(ctx context.Context, t apigen.CoreEntityType, id uint64) error {
	_, err := q.db.ExecContext(ctx, `INSERT INTO entity_ids (entity_type, next) VALUES (?, ?)
ON CONFLICT (entity_type) DO UPDATE SET next = MAX(next, excluded.next)`, int64(t), id+1)
	return err
}

// reduction is the fold of the log into the tables over one stretch of
// mutations. It notes which deployments the mutations touched, for the marks
// of the view state, and which statuses may be left with nothing to attach
// to.
type reduction struct {
	q                *Queries
	deployments      map[uint64]struct{}
	instanceStatuses map[uint64]struct{}
	nodeStatuses     map[uint64]struct{}
}

func note(set *map[uint64]struct{}, id uint64) {
	if *set == nil {
		*set = map[uint64]struct{}{}
	}
	(*set)[id] = struct{}{}
}

// close ends an event: the marks of the view state are set again on the
// deployments its mutations touched, and the statuses of an instance or a
// node that is not in the tables go. A report on an instance or a node that
// does not exist has nothing to attach to, and the statuses of an instance
// or a node are pruned with it. No rule prunes a deployment, a version of
// one or an instance.
func (r *reduction) close(ctx context.Context) error {
	for id := range r.deployments {
		if err := r.q.markDeploymentView(ctx, id); err != nil {
			return fmt.Errorf("view state of deployment %d: %w", id, err)
		}
	}
	r.deployments = nil
	for id := range r.instanceStatuses {
		if err := r.pruneUnheld(ctx, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, "scheduled_instance_status", "scheduled_instance_id", "scheduled_instances", id); err != nil {
			return err
		}
	}
	for id := range r.nodeStatuses {
		if err := r.pruneUnheld(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, "node_observed_status", "node_id", "nodes", id); err != nil {
			return err
		}
		if err := r.pruneUnheld(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS, "node_reported_status", "node_id", "nodes", id); err != nil {
			return err
		}
	}
	r.instanceStatuses, r.nodeStatuses = nil, nil
	return nil
}

// pruneUnheld removes the statuses of an instance or a node the tables do
// not hold, and counts the versions that went.
func (r *reduction) pruneUnheld(ctx context.Context, t apigen.CoreEntityType, table, column, parents string, id uint64) error {
	unheld := ` WHERE ` + column + ` = ? AND NOT EXISTS (SELECT 1 FROM ` + parents + ` WHERE id = ?)`
	res, err := r.q.db.ExecContext(ctx, `DELETE FROM `+table+`_history`+unheld, id, id)
	if err != nil {
		return err
	}
	versions, err := res.RowsAffected()
	if err != nil {
		return err
	}
	if err := r.q.addPruned(ctx, t, 0, versions); err != nil {
		return err
	}
	return r.q.exec(ctx, `DELETE FROM `+table+unheld, id, id)
}

func (r *reduction) touched(ctx context.Context, m *apigen.Mutation) error {
	deleted := m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE
	switch m.Type() {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		note(&r.deployments, m.EntityID())
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		if e := m.Entity(); e != nil && e.Value.Instance != nil {
			note(&r.deployments, e.Value.Instance.Deployment.DeploymentID)
		}
		deployment, ok, err := r.q.instanceDeploymentID(ctx, m.EntityID())
		if err != nil {
			return err
		}
		if ok {
			note(&r.deployments, deployment)
		}
		if deleted {
			note(&r.instanceStatuses, m.EntityID())
		}
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
		if !deleted {
			note(&r.instanceStatuses, m.EntityID())
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		if deleted {
			note(&r.nodeStatuses, m.EntityID())
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
		if !deleted {
			note(&r.nodeStatuses, m.EntityID())
		}
	}
	return nil
}

// reduce applies one mutation of an event to the tables of its entity type:
// a create, clone or update writes the rows the payload describes, a delete
// removes them. It states the version the write makes in the header, when
// the mutation states none, and returns the metadata of the write.
func (r *reduction) reduce(ctx context.Context, event *storedEvent, m *apigen.Mutation) (apigen.WriteMetadata, error) {
	q := r.q
	t, id, kind := m.Type(), m.EntityID(), m.Kind()
	md := event.metadata(0, event.blockTime)
	switch kind {
	case apigen.MutationKind_MUTATION_KIND_CREATE, apigen.MutationKind_MUTATION_KIND_UPDATE, apigen.MutationKind_MUTATION_KIND_DELETE, apigen.MutationKind_MUTATION_KIND_CLONE:
	default:
		return md, fmt.Errorf("reduce %v %d in block %d: mutation has no kind", t, id, event.blockSeq)
	}
	if source, ok := m.SourceID(); ok && (source == 0 || source == id) {
		return md, fmt.Errorf("reduce %v %d in block %d: a clone of %d names no other entity", t, id, event.blockSeq, source)
	}
	deleted := kind == apigen.MutationKind_MUTATION_KIND_DELETE
	e := m.Entity()
	if e == nil && !deleted {
		return md, fmt.Errorf("reduce %v %d in block %d: mutation has no payload", t, id, event.blockSeq)
	}
	prev, err := q.MetadataOf(ctx, t, id)
	if err != nil {
		return md, err
	}
	if prev != nil {
		md.CreatedTime = prev.CreatedTime
	}
	if m.Header.Version == 0 {
		m.Header.Version = 1
		if prev != nil {
			m.Header.Version = prev.Authorship.Version + 1
		}
	}
	md.Authorship.Version = m.Header.Version
	if err := r.touched(ctx, m); err != nil {
		return md, err
	}
	if deleted {
		if err = q.countDelete(ctx, t, id, prev != nil); err == nil {
			err = q.reduceDelete(ctx, &md, t, id)
		}
	} else {
		err = q.reduceWrite(ctx, &md, t, id, &e.Value)
	}
	if err != nil {
		return md, fmt.Errorf("reduce %v %d in block %d: %w", t, id, event.blockSeq, err)
	}
	if _, status := statusParents[t]; status {
		return md, nil
	}
	return md, q.bumpEntityID(ctx, t, id)
}

func (q *Queries) reduceWrite(ctx context.Context, md *apigen.WriteMetadata, t apigen.CoreEntityType, id uint64, v *apigen.CoreEntityValueOneof) error {
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		return q.reduceDeployment(ctx, md, id, v.Deployment)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		return q.reduceInstance(ctx, md, id, v.Instance)
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		return q.reduceNode(ctx, md, id, v.Node)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
		return q.reduceInstanceStatus(ctx, md, id, v.InstanceStatus)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS:
		return q.reduceNodeObservedStatus(ctx, md, id, v.NodeObservedStatus)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
		return q.reduceNodeReportedStatus(ctx, md, id, v.NodeReportedStatus)
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		return q.reduceSecret(ctx, md, id, v.Secret)
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		return q.reducePlainValue(ctx, md, id, v.PlainValue)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		return q.reduceAsset(ctx, md, id, v.Asset)
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		return q.reduceVaultDirectory(ctx, md, id, v.VaultDirectory)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		return q.reduceAssetDirectory(ctx, md, id, v.AssetDirectory)
	case apigen.CoreEntityType_CORE_ENTITY_SPACE:
		return q.reduceSpace(ctx, md, id, v.Space)
	case apigen.CoreEntityType_CORE_ENTITY_USER:
		return q.reduceUser(ctx, md, id, v.User)
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		return q.reduceNetworkPolicy(ctx, md, id, v.NetworkPolicy)
	case apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:
		return q.reduceSpaceDomainPolicy(ctx, md, id, v.SpaceDomainPolicy)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		return q.reduceNodeAccessPolicy(ctx, md, id, v.NodeAccessPolicy)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:
		return q.reduceNodeProfile(ctx, md, id, v.NodeProfile)
	case apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT:
		return q.reduceServiceAccount(ctx, md, id, v.ServiceAccount)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION:
		return q.reduceInstanceSession(ctx, md, id, v.InstanceSession)
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:
		return q.reduceAcmeIssuanceAttempt(ctx, md, id, v.AcmeIssuanceAttempt)
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		return q.reduceAuthzGrantTemplate(ctx, md, id, v.AuthzGrantTemplate)
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		return q.reduceAuthzGrant(ctx, md, id, v.AuthzGrant)
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:
		return q.reduceAgentSession(ctx, md, id, v.AgentSession)
	case apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
		return q.reduceUserSession(ctx, md, id, v.UserSession)
	case apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:
		return q.reduceUserInvite(ctx, md, id, v.UserInvite)
	case apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY:
		return q.reduceUserRecovery(ctx, md, id, v.UserRecovery)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE:
		return q.reduceNodeInvite(ctx, md, id, v.NodeInvite)
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:
		return q.reduceAgentSessionInvite(ctx, md, id, v.AgentSessionInvite)
	case apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET:
		return q.reduceNixStoreReset(ctx, md, id, v.NixStoreReset)
	case apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT:
		return q.reduceSecretKeyslot(ctx, md, id, v.SecretKeyslot)
	case apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY:
		return q.reduceRootKey(ctx, md, id, v.RootKey)
	case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
		return q.reduceSystemConfig(ctx, md, id, v.SystemConfig)
	case apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK:
		return q.reduceChunk(ctx, md, id, v)
	}
	return fmt.Errorf("unknown entity type")
}

func (q *Queries) reduceDelete(ctx context.Context, md *apigen.WriteMetadata, t apigen.CoreEntityType, id uint64) error {
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		return q.deleteDeploymentRow(ctx, md, id)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		return q.deleteInstanceRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		return q.deleteNodeRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
		return q.deleteInstanceStatusRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS:
		return q.deleteNodeObservedStatusRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
		return q.deleteNodeReportedStatusRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		return q.deleteSecretRows(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		return q.deletePlainValueRows(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		return q.deleteAssetRows(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		return q.deleteVaultDirectoryRows(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		return q.deleteAssetDirectoryRows(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_SPACE:
		return q.deleteSpaceRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_USER:
		return q.deleteUserRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		return q.deleteNetworkPolicyRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:
		return q.deleteSpaceDomainPolicyRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		return q.deleteNodeAccessPolicyRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:
		return q.deleteNodeProfileRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT:
		return q.deleteServiceAccountRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:
		return q.deleteAcmeIssuanceAttemptRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		return q.deleteAuthzGrantTemplateRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		return q.deleteAuthzGrantRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:
		return q.deleteAgentSessionRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
		return q.deleteUserSessionRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:
		return q.deleteUserInviteRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY:
		return q.deleteUserRecoveryRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE:
		return q.deleteNodeInviteRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:
		return q.deleteAgentSessionInviteRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET:
		return q.deleteNixStoreResetRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT:
		return q.deleteSecretKeyslotRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY:
		return q.deleteRootKeyRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
		return q.deleteSystemConfigRow(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK:
		return q.deleteChunkRow(ctx, t, id)
	}
	return fmt.Errorf("unknown entity type")
}

// replayBlock folds one stored block into the tables: the events of the
// core stream, then the events of the reported stream, each closed as the
// writer closed it. Within a block the streams have no order between them,
// and core reads nothing of reported.
func (q *Queries) replayBlock(ctx context.Context, b *storedBlock) error {
	fold := reduction{q: q}
	for _, s := range Streams {
		for _, e := range b.events[s] {
			for i := range e.mutations {
				m, err := decodeStoredMutation(&e.mutations[i])
				if err != nil {
					return fmt.Errorf("block %d: %w", b.seq, err)
				}
				if _, err := fold.reduce(ctx, e, &m); err != nil {
					return err
				}
			}
			if err := fold.close(ctx); err != nil {
				return err
			}
		}
	}
	return nil
}

// RebuildFromLog empties every table the reducer owns and replays the write
// log into them. The caller runs it inside a transaction.
func (q *Queries) RebuildFromLog(ctx context.Context) error {
	for _, table := range materialisedTables {
		if _, err := q.db.ExecContext(ctx, `DELETE FROM `+table); err != nil {
			return err
		}
	}
	for _, t := range reducedTypes {
		if _, err := q.db.ExecContext(ctx, `DELETE FROM entity_ids WHERE entity_type = ?`, int64(t)); err != nil {
			return err
		}
	}
	if _, err := q.db.ExecContext(ctx, `DELETE FROM pruned_counts`); err != nil {
		return err
	}
	last, err := q.LastBlockSeq(ctx)
	if err != nil {
		return err
	}
	for after := int64(0); after < last; {
		upTo := min(after+logPageBlocks, last)
		blocks, err := q.storedBlocks(ctx, after, upTo)
		if err != nil {
			return err
		}
		for _, b := range blocks {
			if err := q.replayBlock(ctx, b); err != nil {
				return err
			}
		}
		after = upTo
	}
	return nil
}

func (q *Queries) setValueKey(ctx context.Context, space, parent uint64, key string, kind apigen.CoreEntityType, id uint64) error {
	if _, err := q.db.ExecContext(ctx, `DELETE FROM value_keys WHERE kind = ? AND id = ?`, int64(kind), id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `INSERT INTO value_keys (space_id, parent_id, key, kind, id) VALUES (?, ?, ?, ?, ?)`, space, parent, key, int64(kind), id)
	return err
}

func (q *Queries) setAssetKey(ctx context.Context, space, parent uint64, key string, kind apigen.CoreEntityType, id uint64) error {
	if _, err := q.db.ExecContext(ctx, `DELETE FROM asset_keys WHERE kind = ? AND id = ?`, int64(kind), id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `INSERT INTO asset_keys (space_id, parent_id, key, kind, id) VALUES (?, ?, ?, ?, ?)`, space, parent, key, int64(kind), id)
	return err
}

// nextValueVersion numbers the value a mutation carries: the identity's
// current version when the value equals that version's row, the next one
// otherwise. A value the table has never seen is version 1.
func (q *Queries) nextValueVersion(ctx context.Context, table string, id uint64, unchanged func(version uint32) (bool, error)) (uint32, error) {
	var current uint32
	err := q.db.QueryRowContext(ctx, `SELECT value_version FROM `+table+` WHERE id = ?`, id).Scan(&current)
	if errors.Is(err, sql.ErrNoRows) {
		return 1, nil
	}
	if err != nil {
		return 0, err
	}
	same, err := unchanged(current)
	if err != nil {
		return 0, err
	}
	if same {
		return current, nil
	}
	return current + 1, nil
}

func (q *Queries) reduceSecret(ctx context.Context, md *apigen.WriteMetadata, id uint64, s *apigen.Secret) error {
	if s == nil {
		return fmt.Errorf("payload has no identity")
	}
	if !s.Sealed.Present {
		return fmt.Errorf("payload has no sealed value")
	}
	sealed := s.Sealed.Value
	version, err := q.nextValueVersion(ctx, "secrets", id, func(current uint32) (bool, error) {
		v, err := q.GetSecretVersion(ctx, apigen.ValueRef{ID: id, Version: current})
		return err == nil && v.SmkVersion == sealed.SmkVersion && bytes.Equal(v.Ciphertext, sealed.Ciphertext) && bytes.Equal(v.Nonce, sealed.Nonce), err
	})
	if err != nil {
		return err
	}
	if err := q.exec(ctx, `INSERT INTO secrets (id, space_id, directory_id, key, value_version, metadata)
VALUES (?, ?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET space_id = excluded.space_id, directory_id = excluded.directory_id, key = excluded.key,
  value_version = excluded.value_version, metadata = excluded.metadata`,
		id, s.SpaceID, s.Fs.DirectoryID.Value, s.Fs.Key, version, metadataBlob(md)); err != nil {
		return err
	}
	if _, err := q.db.ExecContext(ctx, `INSERT INTO secret_versions (secret_id, value_version, metadata, smk_version, ciphertext, nonce)
VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT (secret_id, value_version) DO NOTHING`,
		id, version, metadataBlob(md), sealed.SmkVersion, sealed.Ciphertext, sealed.Nonce); err != nil {
		return err
	}
	return q.setValueKey(ctx, s.SpaceID, s.Fs.DirectoryID.Value, s.Fs.Key, apigen.CoreEntityType_CORE_ENTITY_SECRET, id)
}

func (q *Queries) deleteSecretRows(ctx context.Context, id uint64) error {
	if _, err := q.db.ExecContext(ctx, `DELETE FROM value_keys WHERE kind = ? AND id = ?`, int64(apigen.CoreEntityType_CORE_ENTITY_SECRET), id); err != nil {
		return err
	}
	if _, err := q.db.ExecContext(ctx, `DELETE FROM secret_versions WHERE secret_id = ?`, id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `DELETE FROM secrets WHERE id = ?`, id)
	return err
}

func (q *Queries) reducePlainValue(ctx context.Context, md *apigen.WriteMetadata, id uint64, c *apigen.PlainValue) error {
	if c == nil {
		return fmt.Errorf("payload has no identity")
	}
	version, err := q.nextValueVersion(ctx, "configs", id, func(current uint32) (bool, error) {
		v, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: id, Version: current})
		return err == nil && v.Value == c.Value, err
	})
	if err != nil {
		return err
	}
	if err := q.exec(ctx, `INSERT INTO configs (id, space_id, directory_id, key, value_version, metadata)
VALUES (?, ?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET space_id = excluded.space_id, directory_id = excluded.directory_id, key = excluded.key,
  value_version = excluded.value_version, metadata = excluded.metadata`,
		id, c.SpaceID, c.Fs.DirectoryID.Value, c.Fs.Key, version, metadataBlob(md)); err != nil {
		return err
	}
	if _, err := q.db.ExecContext(ctx, `INSERT INTO config_versions (config_id, value_version, metadata, value)
VALUES (?, ?, ?, ?) ON CONFLICT (config_id, value_version) DO NOTHING`,
		id, version, metadataBlob(md), c.Value); err != nil {
		return err
	}
	return q.setValueKey(ctx, c.SpaceID, c.Fs.DirectoryID.Value, c.Fs.Key, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, id)
}

func (q *Queries) deletePlainValueRows(ctx context.Context, id uint64) error {
	if _, err := q.db.ExecContext(ctx, `DELETE FROM value_keys WHERE kind = ? AND id = ?`, int64(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE), id); err != nil {
		return err
	}
	if _, err := q.db.ExecContext(ctx, `DELETE FROM config_versions WHERE config_id = ?`, id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `DELETE FROM configs WHERE id = ?`, id)
	return err
}

func (q *Queries) reduceAsset(ctx context.Context, md *apigen.WriteMetadata, id uint64, a *apigen.Asset) error {
	if a == nil {
		return fmt.Errorf("payload has no identity")
	}
	sha := hex.EncodeToString(a.Sha256)
	version, err := q.nextValueVersion(ctx, "assets", id, func(current uint32) (bool, error) {
		v, err := q.GetAssetVersion(ctx, apigen.ValueRef{ID: id, Version: current})
		return err == nil && v.Sha256 == sha && v.SizeBytes == int64(a.SizeBytes) && v.StorageKey == a.StorageKey, err
	})
	if err != nil {
		return err
	}
	if err := q.exec(ctx, `INSERT INTO assets (id, space_id, directory_id, key, value_version, metadata)
VALUES (?, ?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET space_id = excluded.space_id, directory_id = excluded.directory_id, key = excluded.key,
  value_version = excluded.value_version, metadata = excluded.metadata`,
		id, a.SpaceID, a.Fs.DirectoryID.Value, a.Fs.Key, version, metadataBlob(md)); err != nil {
		return err
	}
	if _, err := q.db.ExecContext(ctx, `INSERT INTO asset_versions (asset_id, value_version, metadata, sha256, size_bytes, storage_key)
VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT (asset_id, value_version) DO NOTHING`,
		id, version, metadataBlob(md), sha, int64(a.SizeBytes), a.StorageKey); err != nil {
		return err
	}
	return q.setAssetKey(ctx, a.SpaceID, a.Fs.DirectoryID.Value, a.Fs.Key, apigen.CoreEntityType_CORE_ENTITY_ASSET, id)
}

func (q *Queries) deleteAssetRows(ctx context.Context, id uint64) error {
	if _, err := q.db.ExecContext(ctx, `DELETE FROM asset_keys WHERE kind = ? AND id = ?`, int64(apigen.CoreEntityType_CORE_ENTITY_ASSET), id); err != nil {
		return err
	}
	if _, err := q.db.ExecContext(ctx, `DELETE FROM asset_versions WHERE asset_id = ?`, id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `DELETE FROM assets WHERE id = ?`, id)
	return err
}

func (q *Queries) reduceVaultDirectory(ctx context.Context, md *apigen.WriteMetadata, id uint64, d *apigen.VaultDirectory) error {
	if d == nil {
		return fmt.Errorf("payload has no directory")
	}
	if err := q.exec(ctx, `INSERT INTO value_directories (id, space_id, parent_id, key, metadata)
VALUES (?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET space_id = excluded.space_id, parent_id = excluded.parent_id, key = excluded.key, metadata = excluded.metadata`,
		id, d.SpaceID, d.ParentID.Value, d.Key, metadataBlob(md)); err != nil {
		return err
	}
	return q.setValueKey(ctx, d.SpaceID, d.ParentID.Value, d.Key, apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, id)
}

func (q *Queries) deleteVaultDirectoryRows(ctx context.Context, id uint64) error {
	if _, err := q.db.ExecContext(ctx, `DELETE FROM value_keys WHERE kind = ? AND id = ?`, int64(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY), id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `DELETE FROM value_directories WHERE id = ?`, id)
	return err
}

func (q *Queries) reduceAssetDirectory(ctx context.Context, md *apigen.WriteMetadata, id uint64, d *apigen.AssetDirectory) error {
	if d == nil {
		return fmt.Errorf("payload has no directory")
	}
	if err := q.exec(ctx, `INSERT INTO asset_directories (id, space_id, parent_id, key, metadata)
VALUES (?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET space_id = excluded.space_id, parent_id = excluded.parent_id, key = excluded.key, metadata = excluded.metadata`,
		id, d.SpaceID, d.ParentID.Value, d.Key, metadataBlob(md)); err != nil {
		return err
	}
	return q.setAssetKey(ctx, d.SpaceID, d.ParentID.Value, d.Key, apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, id)
}

func (q *Queries) deleteAssetDirectoryRows(ctx context.Context, id uint64) error {
	if _, err := q.db.ExecContext(ctx, `DELETE FROM asset_keys WHERE kind = ? AND id = ?`, int64(apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY), id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `DELETE FROM asset_directories WHERE id = ?`, id)
	return err
}

package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// Snapshot is the state the tables hold: every entity with its metadata, in
// type then id order. A deployment or value appears once per version, in
// version order, each entry carrying that version's document with the
// identity's current key, directory, and space. The version that deletes a
// deployment is an entry with deleted set and no document. A status appears
// once, as the latest one. Chunk records are left out.
func (q *Queries) Snapshot(ctx context.Context) ([]*apigen.EntityRow, error) {
	return q.snapshot(ctx, false, false)
}

func (q *Queries) SnapshotAll(ctx context.Context) ([]*apigen.EntityRow, error) {
	return q.snapshot(ctx, true, false)
}

// ViewSnapshot is the part of the state that is the view state: of the
// deployments, the versions the reducer marks and the instances that are
// not final, with the latest status of each such instance, and every other
// entity whole. Chunk records are included.
func (q *Queries) ViewSnapshot(ctx context.Context) ([]*apigen.EntityRow, error) {
	return q.snapshot(ctx, true, true)
}

func (q *Queries) snapshot(ctx context.Context, chunks, view bool) ([]*apigen.EntityRow, error) {
	var out []*apigen.EntityRow
	for _, t := range reducedTypes {
		if IsChunkKind(t) && !chunks {
			continue
		}
		entries, err := q.snapshotOf(ctx, t, view)
		if err != nil {
			return nil, err
		}
		out = append(out, entries...)
	}
	return out, nil
}

func entry(t apigen.CoreEntityType, id uint64, e apigen.CoreEntity, md apigen.WriteMetadata) *apigen.EntityRow {
	return &apigen.EntityRow{Type: t, ID: id, Entity: e, Metadata: md}
}

// valueEntry is one version of a value: the metadata of the write that made
// the version, or of the identity's last write for the newest version, which
// a rename or a move may have followed.
func valueEntry(t apigen.CoreEntityType, id uint64, e apigen.CoreEntity, identity, written apigen.WriteMetadata, version uint32, newest bool) *apigen.EntityRow {
	md := written
	if newest {
		md = identity
	}
	return &apigen.EntityRow{Type: t, ID: id, Entity: e, Metadata: md, ValueVersion: version}
}

func deploymentEntries(versions []*apigen.DeploymentRecord) []*apigen.EntityRow {
	out := make([]*apigen.EntityRow, 0, len(versions))
	for _, r := range versions {
		value := r.Deployment
		out = append(out, &apigen.EntityRow{
			Type: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, ID: r.Deployment.ID,
			Entity: entityOf(apigen.CoreEntityValueOneof{Deployment: &value}), Metadata: r.Metadata, Deleted: r.Deleted,
		})
	}
	return out
}

func instanceEntries(rows []*InstanceEvent) []*apigen.EntityRow {
	t := apigen.CoreEntityType_CORE_ENTITY_INSTANCE
	out := make([]*apigen.EntityRow, 0, len(rows))
	for _, e := range rows {
		out = append(out, entry(t, e.InstanceID, InstanceMutation(Create, &e.Value).Entity, e.Meta))
	}
	return out
}

func secretEntries(s SecretRow, vs []SecretVersionRow) []*apigen.EntityRow {
	t := apigen.CoreEntityType_CORE_ENTITY_SECRET
	out := make([]*apigen.EntityRow, 0, len(vs))
	for i, v := range vs {
		out = append(out, valueEntry(t, s.ID, SecretMutation(Create, s.ID, SecretEntity(s, v)).Entity, s.Meta, v.Meta, v.ValueVersion, i == len(vs)-1))
	}
	return out
}

func plainValueEntries(c PlainValueRow, vs []PlainValueVersionRow) []*apigen.EntityRow {
	t := apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	out := make([]*apigen.EntityRow, 0, len(vs))
	for i, v := range vs {
		out = append(out, valueEntry(t, c.ID, PlainValueMutation(Create, c.ID, PlainValueEntity(c, v)).Entity, c.Meta, v.Meta, v.ValueVersion, i == len(vs)-1))
	}
	return out
}

func assetEntries(a AssetRow, vs []AssetVersionRow) []*apigen.EntityRow {
	t := apigen.CoreEntityType_CORE_ENTITY_ASSET
	out := make([]*apigen.EntityRow, 0, len(vs))
	for i, v := range vs {
		out = append(out, valueEntry(t, a.ID, AssetMutation(Create, a.ID, AssetEntity(a, v)).Entity, a.Meta, v.Meta, v.ValueVersion, i == len(vs)-1))
	}
	return out
}

// ViewDeploymentRows is the part of one deployment that is the view state:
// its versions in version order, its instances in id order, then the latest
// status of each of those instances.
func (q *Queries) ViewDeploymentRows(ctx context.Context, id uint64) ([]*apigen.EntityRow, error) {
	versions, err := q.ListViewVersionsOf(ctx, id)
	if err != nil {
		return nil, err
	}
	instances, err := q.ListNonFinalInstancesForDeployment(ctx, id)
	if err != nil {
		return nil, err
	}
	statuses, err := q.listViewInstanceStatusRowsOf(ctx, id)
	if err != nil {
		return nil, err
	}
	out := append(deploymentEntries(versions), instanceEntries(instances)...)
	for _, s := range statuses {
		out = append(out, entry(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, s.Status.InstanceID, entityOf(apigen.CoreEntityValueOneof{InstanceStatus: s.Status}), s.Meta))
	}
	return out, nil
}

// ValueRows is what the tables hold of one secret, plain value or asset: an
// entry for each version, in version order, and none once it is deleted.
func (q *Queries) ValueRows(ctx context.Context, t apigen.CoreEntityType, id uint64) ([]*apigen.EntityRow, error) {
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		row, err := q.GetSecretRowByID(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, nil
		}
		if err != nil {
			return nil, err
		}
		versions, err := listRows(ctx, q, scanSecretVersionRow, `SELECT `+secretVersionColumns+` FROM secret_versions WHERE secret_id = ? ORDER BY value_version`, id)
		if err != nil {
			return nil, err
		}
		return secretEntries(row, versions), nil
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		row, err := q.GetPlainValueRowByID(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, nil
		}
		if err != nil {
			return nil, err
		}
		versions, err := listRows(ctx, q, scanPlainValueVersionRow, `SELECT `+plainValueVersionColumns+` FROM config_versions WHERE config_id = ? ORDER BY value_version`, id)
		if err != nil {
			return nil, err
		}
		return plainValueEntries(row, versions), nil
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		row, err := q.GetAssetRowByID(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, nil
		}
		if err != nil {
			return nil, err
		}
		versions, err := listRows(ctx, q, scanAssetVersionRow, `SELECT `+assetVersionColumns+` FROM asset_versions WHERE asset_id = ? ORDER BY value_version`, id)
		if err != nil {
			return nil, err
		}
		return assetEntries(row, versions), nil
	}
	return nil, fmt.Errorf("value rows of %v: not a value type", t)
}

// SnapshotOf is the part of a snapshot that holds one entity type.
func (q *Queries) SnapshotOf(ctx context.Context, t apigen.CoreEntityType) ([]*apigen.EntityRow, error) {
	return q.snapshotOf(ctx, t, false)
}

func (q *Queries) snapshotOf(ctx context.Context, t apigen.CoreEntityType, view bool) ([]*apigen.EntityRow, error) {
	var out []*apigen.EntityRow
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		list := q.ListAllDeploymentVersions
		if view {
			list = q.ListViewDeploymentVersions
		}
		versions, err := list(ctx)
		if err != nil {
			return nil, err
		}
		out = deploymentEntries(versions)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		list := q.ListAllInstances
		if view {
			list = q.ListNonFinalInstances
		}
		rows, err := list(ctx)
		if err != nil {
			return nil, err
		}
		out = instanceEntries(rows)
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		rows, err := q.ListNodeRows(ctx, AllNodeStatuses)
		if err != nil {
			return nil, err
		}
		for i := range rows {
			e := &rows[i].Event
			out = append(out, entry(t, e.NodeID, NodeMutation(Create, &e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
		rows, err := q.listInstanceStatusRows(ctx, view)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Status.InstanceID, entityOf(apigen.CoreEntityValueOneof{InstanceStatus: r.Status}), r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS:
		rows, err := q.listNodeObservedStatusRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Status.NodeID, entityOf(apigen.CoreEntityValueOneof{NodeObservedStatus: r.Status}), r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS:
		rows, err := q.listNodeReportedStatusRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Status.NodeID, entityOf(apigen.CoreEntityValueOneof{NodeReportedStatus: r.Status}), r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		rows, err := q.ListSecretRows(ctx)
		if err != nil {
			return nil, err
		}
		versions, err := q.ListSecretVersions(ctx)
		if err != nil {
			return nil, err
		}
		byID := make(map[uint64][]SecretVersionRow, len(rows))
		for _, v := range versions {
			byID[v.SecretID] = append(byID[v.SecretID], v)
		}
		for _, s := range rows {
			out = append(out, secretEntries(s, byID[s.ID])...)
		}
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		rows, err := q.ListPlainValueRows(ctx)
		if err != nil {
			return nil, err
		}
		versions, err := q.ListPlainValueVersions(ctx)
		if err != nil {
			return nil, err
		}
		byID := make(map[uint64][]PlainValueVersionRow, len(rows))
		for _, v := range versions {
			byID[v.PlainValueID] = append(byID[v.PlainValueID], v)
		}
		for _, c := range rows {
			out = append(out, plainValueEntries(c, byID[c.ID])...)
		}
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		rows, err := q.ListAssetRows(ctx)
		if err != nil {
			return nil, err
		}
		versions, err := q.ListAssetVersions(ctx)
		if err != nil {
			return nil, err
		}
		byID := make(map[uint64][]AssetVersionRow, len(rows))
		for _, v := range versions {
			byID[v.AssetID] = append(byID[v.AssetID], v)
		}
		for _, a := range rows {
			out = append(out, assetEntries(a, byID[a.ID])...)
		}
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		rows, err := q.listVaultDirectoryRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Directory.ID, VaultDirectoryMutation(Create, r.Directory).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		rows, err := q.listAssetDirectoryRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Directory.ID, AssetDirectoryMutation(Create, r.Directory).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_SPACE:
		rows, err := q.listSpaceRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Space.ID, SpaceMutation(Create, r.Space).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER:
		rows, err := q.ListUserRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			u, err := UserEntity(r)
			if err != nil {
				return nil, err
			}
			out = append(out, entry(t, r.ID, UserMutation(Create, u).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		rows, err := q.ListNetworkPolicies(ctx)
		if err != nil {
			return nil, err
		}
		for _, e := range rows {
			out = append(out, entry(t, e.NetworkPolicyID, NetworkPolicyMutation(Create, e.NetworkPolicyID, e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:
		rows, err := q.ListSpaceDomainPolicies(ctx)
		if err != nil {
			return nil, err
		}
		for _, e := range rows {
			out = append(out, entry(t, e.SpaceDomainPolicyID, SpaceDomainPolicyMutation(Create, e.SpaceDomainPolicyID, e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		rows, err := q.ListNodeAccessPolicies(ctx)
		if err != nil {
			return nil, err
		}
		for _, e := range rows {
			out = append(out, entry(t, e.NodeAccessPolicyID, NodeAccessPolicyMutation(Create, e.NodeAccessPolicyID, e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE:
		rows, err := q.ListNodeProfiles(ctx)
		if err != nil {
			return nil, err
		}
		for _, e := range rows {
			out = append(out, entry(t, e.NodeProfileID, NodeProfileMutation(Create, e.NodeProfileID, e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT:
		rows, err := q.ListServiceAccounts(ctx)
		if err != nil {
			return nil, err
		}
		for _, e := range rows {
			out = append(out, entry(t, e.ServiceAccountID, ServiceAccountMutation(Create, e.ServiceAccountID, e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION:
		rows, err := q.ListInstanceSessions(ctx)
		if err != nil {
			return nil, err
		}
		for _, e := range rows {
			out = append(out, entry(t, e.SessionID, InstanceSessionMutation(Create, e.SessionID, e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:
		rows, err := q.ListAcmeIssuanceAttempts(ctx)
		if err != nil {
			return nil, err
		}
		for _, e := range rows {
			out = append(out, entry(t, e.AttemptID, AcmeIssuanceAttemptMutation(Create, e.AttemptID, e.Value).Entity, e.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		rows, err := q.ListAuthzGrantTemplates(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			record, err := AuthzGrantTemplateEntity(r)
			if err != nil {
				return nil, err
			}
			out = append(out, entry(t, r.ID, AuthzGrantTemplateMutation(Create, record).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		rows, err := q.ListAuthzGrants(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			value, err := AuthzGrantEntity(r)
			if err != nil {
				return nil, err
			}
			out = append(out, entry(t, r.ID, AuthzGrantMutation(Create, r.ID, value).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:
		rows, err := q.ListAllAgentSessions(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.ID, entityOf(apigen.CoreEntityValueOneof{AgentSession: r.Entity()}), r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
		rows, err := q.ListAllUserSessions(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.ID, entityOf(apigen.CoreEntityValueOneof{UserSession: r.Entity()}), r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:
		rows, err := q.ListUserInvites(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Invite.ID, UserInviteMutation(Create, r.Invite.ID, r.Invite).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY:
		rows, err := q.ListUserRecoveries(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Recovery.ID, UserRecoveryMutation(Create, r.Recovery.ID, r.Recovery).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE:
		rows, err := q.ListNodeInvites(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Invite.ID, NodeInviteMutation(Create, r.Invite.ID, r.Invite).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:
		rows, err := q.ListAgentSessionInvites(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Invite.ID, AgentSessionInviteMutation(Create, r.Invite.ID, r.Invite).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET:
		rows, err := q.ListNixStoreResetRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.ID, entityOf(apigen.CoreEntityValueOneof{NixStoreReset: r.Entity()}), r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT:
		rows, err := q.listSecretKeyslotRows(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			k := r.Keyslot
			out = append(out, entry(t, k.ID, entityOf(apigen.CoreEntityValueOneof{SecretKeyslot: &k}), r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY:
		rows, err := q.ListRootKeys(ctx)
		if err != nil {
			return nil, err
		}
		for _, r := range rows {
			out = append(out, entry(t, r.Key.ID, RootKeyMutation(Create, r.Key.ID, r.Key).Entity, r.Meta))
		}
	case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:
		r, err := q.GetSystemConfig(ctx)
		if err == sql.ErrNoRows {
			return nil, nil
		}
		if err != nil {
			return nil, err
		}
		cfg, err := apigen.DecodeSystemConfig(r.ConfigBlob)
		if err != nil {
			return nil, err
		}
		cfg.ID = uint32(SystemConfigEntityID)
		apigen.FillClusterSettingDefaults(&cfg.Settings)
		out = append(out, entry(t, SystemConfigEntityID, entityOf(apigen.CoreEntityValueOneof{SystemConfig: cfg}), r.Meta))
	case apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK:
		rows, err := q.ListChunks(ctx, t)
		if err != nil {
			return nil, err
		}
		for i := range rows {
			r := &rows[i]
			out = append(out, entry(t, r.ID, r.Entity(), r.Meta))
		}
	}
	return out, nil
}

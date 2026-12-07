package pq

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// Mutation is one write to one entity as its producer states it: the kind
// of the change, the entity and its document. The event it is written in
// states who wrote it and when; the reducer states the version it makes.
type Mutation struct {
	Kind   apigen.MutationKind
	Type   apigen.CoreEntityType
	ID     uint64
	Entity apigen.CoreEntity
	// Source is the entity a clone is made from.
	Source uint64
	// Version is the version the write states: that of a replayed write,
	// and that of a status, whose author numbers it. Any other new write
	// leaves it 0 and the reducer counts it.
	Version uint32
}

const (
	Create = apigen.MutationKind_MUTATION_KIND_CREATE
	Update = apigen.MutationKind_MUTATION_KIND_UPDATE
	Delete = apigen.MutationKind_MUTATION_KIND_DELETE
	Clone  = apigen.MutationKind_MUTATION_KIND_CLONE
)

func (m Mutation) Wire() apigen.Mutation {
	out := apigen.Mutation{Header: apigen.MutationHeader{EntityType: m.Type, Kind: m.Kind, EntityID: m.ID, Version: m.Version}}
	switch m.Kind {
	case Delete:
		return out
	case Clone:
		out.Header.SourceID = m.Source
	}
	out.Body.Payload = apigen.Some(m.Entity)
	return out
}

// CloneMutation is create as a clone of source.
func CloneMutation(create Mutation, source uint64) Mutation {
	create.Kind, create.Source = Clone, source
	return create
}

func entityOf(v apigen.CoreEntityValueOneof) apigen.CoreEntity {
	return apigen.CoreEntity{Value: v}
}

// DeploymentMutation carries the deployment document. A delete carries no
// payload.
func DeploymentMutation(kind apigen.MutationKind, d *apigen.Deployment) Mutation {
	m := Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, ID: d.ID}
	if kind != Delete {
		value := *d
		m.Entity = entityOf(apigen.CoreEntityValueOneof{Deployment: &value})
	}
	return m
}

func InstanceMutation(kind apigen.MutationKind, inst *apigen.Instance) Mutation {
	value := *inst
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_INSTANCE, ID: inst.ID, Entity: entityOf(apigen.CoreEntityValueOneof{Instance: &value})}
}

func NodeMutation(kind apigen.MutationKind, n *apigen.Node) Mutation {
	value := *n
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_NODE, ID: n.ID, Entity: entityOf(apigen.CoreEntityValueOneof{Node: &value})}
}

func SecretMutation(kind apigen.MutationKind, id uint64, s apigen.Secret) Mutation {
	s.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_SECRET, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{Secret: &s})}
}

func PlainValueMutation(kind apigen.MutationKind, id uint64, c apigen.PlainValue) Mutation {
	c.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{PlainValue: &c})}
}

func AssetMutation(kind apigen.MutationKind, id uint64, a apigen.Asset) Mutation {
	a.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_ASSET, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{Asset: &a})}
}

func NetworkPolicyMutation(kind apigen.MutationKind, id uint64, p apigen.NetworkPolicy) Mutation {
	p.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NetworkPolicy: &p})}
}

func SpaceDomainPolicyMutation(kind apigen.MutationKind, id uint64, p apigen.SpaceDomainPolicy) Mutation {
	p.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{SpaceDomainPolicy: &p})}
}

func NodeProfileMutation(kind apigen.MutationKind, id uint64, p apigen.NodeProfile) Mutation {
	p.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NodeProfile: &p})}
}

func ServiceAccountMutation(kind apigen.MutationKind, id uint64, a apigen.ServiceAccount) Mutation {
	a.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{ServiceAccount: &a})}
}

func InstanceSessionMutation(kind apigen.MutationKind, id uint64, s apigen.InstanceSession) Mutation {
	s.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{InstanceSession: &s})}
}

func NodeAccessPolicyMutation(kind apigen.MutationKind, id uint64, p apigen.NodeAccessPolicy) Mutation {
	p.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NodeAccessPolicy: &p})}
}

func AcmeIssuanceAttemptMutation(kind apigen.MutationKind, id uint64, a apigen.AcmeIssuanceAttempt) Mutation {
	a.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{AcmeIssuanceAttempt: &a})}
}

func SpaceMutation(kind apigen.MutationKind, space apigen.Space) Mutation {
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_SPACE, ID: space.ID, Entity: entityOf(apigen.CoreEntityValueOneof{Space: &space})}
}

// UserMutation carries the account with its authentication material.
func UserMutation(kind apigen.MutationKind, u apigen.User) Mutation {
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_USER, ID: u.ID, Entity: entityOf(apigen.CoreEntityValueOneof{User: &u})}
}

func VaultDirectoryMutation(kind apigen.MutationKind, d *apigen.VaultDirectory) Mutation {
	value := *d
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, ID: d.ID, Entity: entityOf(apigen.CoreEntityValueOneof{VaultDirectory: &value})}
}

func AssetDirectoryMutation(kind apigen.MutationKind, d apigen.AssetDirectory) Mutation {
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, ID: d.ID, Entity: entityOf(apigen.CoreEntityValueOneof{AssetDirectory: &d})}
}

func AuthzGrantTemplateMutation(kind apigen.MutationKind, t apigen.AuthzGrantTemplate) Mutation {
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, ID: t.ID, Entity: entityOf(apigen.CoreEntityValueOneof{AuthzGrantTemplate: &t})}
}

func AuthzGrantMutation(kind apigen.MutationKind, id uint64, g apigen.AuthzGrant) Mutation {
	g.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{AuthzGrant: &g})}
}

const SystemConfigEntityID uint64 = 1

func SystemConfigMutation(kind apigen.MutationKind, cfg *apigen.SystemConfig) Mutation {
	value := *cfg
	value.ID = uint32(SystemConfigEntityID)
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, ID: SystemConfigEntityID, Entity: entityOf(apigen.CoreEntityValueOneof{SystemConfig: &value})}
}

// statusKind is the kind of the write that makes a version of a status: the
// first status of an instance or a node creates the entity.
func statusKind(version uint32) apigen.MutationKind {
	if version == 1 {
		return Create
	}
	return Update
}

// InstanceStatusMutation is the write of a status as a version of the
// statuses of its instance.
func InstanceStatusMutation(version uint32, st *apigen.InstanceStatus) Mutation {
	value := *st
	return Mutation{Kind: statusKind(version), Version: version, Type: apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, ID: st.InstanceID, Entity: entityOf(apigen.CoreEntityValueOneof{InstanceStatus: &value})}
}

// NodeObservedStatusMutation is the write of a status as a version of the
// statuses the primary observed of its node.
func NodeObservedStatusMutation(version uint32, st *apigen.NodeObservedStatus) Mutation {
	value := *st
	return Mutation{Kind: statusKind(version), Version: version, Type: apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, ID: st.NodeID, Entity: entityOf(apigen.CoreEntityValueOneof{NodeObservedStatus: &value})}
}

// NodeReportedStatusMutation is the write of a status as a version of the
// statuses its node stated of its reconciliation.
func NodeReportedStatusMutation(version uint32, st *apigen.NodeReportedStatus) Mutation {
	value := *st
	return Mutation{Kind: statusKind(version), Version: version, Type: apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS, ID: st.NodeID, Entity: entityOf(apigen.CoreEntityValueOneof{NodeReportedStatus: &value})}
}

// NextInstanceStatus is the write that makes st the next status of its
// instance: the version after the latest.
func (q *Queries) NextInstanceStatus(ctx context.Context, st *apigen.InstanceStatus) (Mutation, error) {
	version, err := q.StatusVersion(ctx, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, st.InstanceID)
	return InstanceStatusMutation(version+1, st), err
}

// NextNodeObservedStatus is the write that makes st the next status the
// primary observed of its node.
func (q *Queries) NextNodeObservedStatus(ctx context.Context, st *apigen.NodeObservedStatus) (Mutation, error) {
	version, err := q.StatusVersion(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, st.NodeID)
	return NodeObservedStatusMutation(version+1, st), err
}

// AgentSessionMutation and UserSessionMutation carry the session document
// with its token hash; id is the stream entity id, not the token's.
func AgentSessionMutation(kind apigen.MutationKind, id uint64, s *apigen.AgentSession) Mutation {
	value := *s
	value.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{AgentSession: &value})}
}

func UserSessionMutation(kind apigen.MutationKind, id uint64, s *apigen.UserSession) Mutation {
	value := *s
	value.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{UserSession: &value})}
}

// UserInviteMutation and UserRecoveryMutation carry the entity with its
// token hash.
func UserInviteMutation(kind apigen.MutationKind, id uint64, invite apigen.UserInvite) Mutation {
	invite.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_USER_INVITE, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{UserInvite: &invite})}
}

func UserRecoveryMutation(kind apigen.MutationKind, id uint64, recovery apigen.UserRecovery) Mutation {
	recovery.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{UserRecovery: &recovery})}
}

// NodeInviteMutation carries the invite with its token hash.
func NodeInviteMutation(kind apigen.MutationKind, id uint64, invite apigen.NodeInvite) Mutation {
	invite.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NodeInvite: &invite})}
}

// AgentSessionInviteMutation carries the invite with its token hash.
func AgentSessionInviteMutation(kind apigen.MutationKind, id uint64, invite apigen.AgentSessionInvite) Mutation {
	invite.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{AgentSessionInvite: &invite})}
}

func NixStoreResetMutation(kind apigen.MutationKind, id uint64, r *apigen.NixStoreReset) Mutation {
	value := *r
	value.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NixStoreReset: &value})}
}

func SecretKeyslotMutation(kind apigen.MutationKind, k apigen.SecretKeyslot) Mutation {
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, ID: k.ID, Entity: entityOf(apigen.CoreEntityValueOneof{SecretKeyslot: &k})}
}

func RootKeyMutation(kind apigen.MutationKind, id uint64, k apigen.RootKey) Mutation {
	k.ID = id
	return Mutation{Kind: kind, Type: apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{RootKey: &k})}
}

// DeleteMutation is the delete of one entity; the payload stays empty.
func DeleteMutation(t apigen.CoreEntityType, id uint64) Mutation {
	return Mutation{Kind: Delete, Type: t, ID: id}
}

func StampEntityID(e *apigen.CoreEntity, id uint64) {
	if e == nil {
		return
	}
	v := &e.Value
	switch {
	case v.Deployment != nil:
		v.Deployment.ID = id
	case v.Instance != nil:
		v.Instance.ID = id
	case v.Node != nil:
		v.Node.ID = id
	case v.Secret != nil:
		v.Secret.ID = id
	case v.PlainValue != nil:
		v.PlainValue.ID = id
	case v.Asset != nil:
		v.Asset.ID = id
	case v.NetworkPolicy != nil:
		v.NetworkPolicy.ID = id
	case v.Space != nil:
		v.Space.ID = id
	case v.User != nil:
		v.User.ID = id
	case v.VaultDirectory != nil:
		v.VaultDirectory.ID = id
	case v.AssetDirectory != nil:
		v.AssetDirectory.ID = id
	case v.AuthzGrantTemplate != nil:
		v.AuthzGrantTemplate.ID = id
	case v.AuthzGrant != nil:
		v.AuthzGrant.ID = id
	case v.SystemConfig != nil:
		v.SystemConfig.ID = uint32(id)
	case v.InstanceStatus != nil:
		v.InstanceStatus.InstanceID = id
	case v.NodeObservedStatus != nil:
		v.NodeObservedStatus.NodeID = id
	case v.NodeReportedStatus != nil:
		v.NodeReportedStatus.NodeID = id
	case v.AgentSession != nil:
		v.AgentSession.ID = id
	case v.UserSession != nil:
		v.UserSession.ID = id
	case v.NixStoreReset != nil:
		v.NixStoreReset.ID = id
	case v.SecretKeyslot != nil:
		v.SecretKeyslot.ID = id
	case v.RootKey != nil:
		v.RootKey.ID = id
	case v.SpaceDomainPolicy != nil:
		v.SpaceDomainPolicy.ID = id
	case v.NodeAccessPolicy != nil:
		v.NodeAccessPolicy.ID = id
	case v.NodeProfile != nil:
		v.NodeProfile.ID = id
	case v.ServiceAccount != nil:
		v.ServiceAccount.ID = id
	case v.InstanceSession != nil:
		v.InstanceSession.ID = id
	case v.LogChunk != nil:
		v.LogChunk.ID = id
	case v.DeploymentMetricsChunk != nil:
		v.DeploymentMetricsChunk.ID = id
	case v.NodeMetricsChunk != nil:
		v.NodeMetricsChunk.ID = id
	case v.AcmeIssuanceAttempt != nil:
		v.AcmeIssuanceAttempt.ID = id
	case v.UserInvite != nil:
		v.UserInvite.ID = id
	case v.UserRecovery != nil:
		v.UserRecovery.ID = id
	case v.NodeInvite != nil:
		v.NodeInvite.ID = id
	case v.AgentSessionInvite != nil:
		v.AgentSessionInvite.ID = id
	}
}

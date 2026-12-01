package pq

import (
	"github.com/jptrs93/opsagent/backend/apigen"
)

// Mutation is one entity write expressed as the event stream carries it: the
// envelope, the entity it belongs to, and the entity payload. Producers build
// it for the write they made; openings build it from the materialised rows.
// RowID only orders mutations that share a seq. The meta the stream carries
// is stamped by the reducer inside Apply, or by StampMeta on a receipt.
type Mutation struct {
	EventMeta
	RowID  int64
	Type   apigen.CoreEntityType
	ID     uint64
	Entity apigen.CoreEntity
	source apigen.Maybe[uint64]
}

func (m Mutation) Wire() apigen.CoreMutation {
	if m.source.Present {
		return apigen.CloneMutationOf(m.Type, m.ID, m.source.Value, m.Entity)
	}
	switch m.EventType {
	case apigen.AuthzVerb_AUTHZ_VERB_DELETE:
		return apigen.DeleteMutationOf(m.Type, m.ID)
	case apigen.AuthzVerb_AUTHZ_VERB_CREATE:
		return apigen.CreateMutationOf(m.Type, m.ID, m.Entity)
	default:
		return apigen.UpdateMutationOf(m.Type, m.ID, m.Entity)
	}
}

func CloneMutation(create Mutation, source uint64) Mutation {
	create.EventType = apigen.AuthzVerb_AUTHZ_VERB_CREATE
	create.source = apigen.Some(source)
	return create
}

func (m Mutation) SourceID() (id uint64, ok bool) {
	return m.source.Value, m.source.Present
}

// NewUpdate builds an event from mutations without materialising them. The
// event's clock and actor are the first mutation's.
func NewUpdate(ms ...Mutation) *apigen.CoreWriteUpdate {
	u := &apigen.CoreWriteUpdate{}
	appendMutations(u, ms...)
	return u
}

func appendMutations(u *apigen.CoreWriteUpdate, ms ...Mutation) {
	for _, m := range ms {
		if len(u.Mutations) == 0 {
			u.Time, u.Actor = m.EventTime, m.Author
		}
		u.Mutations = append(u.Mutations, m.Wire())
	}
}

func entityOf(v apigen.CoreEntityValueOneof) apigen.CoreEntity {
	return apigen.CoreEntity{Value: v}
}

// DeploymentMutation carries the deployment document under the verb its meta
// implies: a delete when the record is deleted, a create at version 1, an
// update otherwise. A delete carries no payload.
func DeploymentMutation(r *apigen.DeploymentRecord) Mutation {
	verb := apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	switch {
	case r.Meta.Deleted:
		verb = apigen.AuthzVerb_AUTHZ_VERB_DELETE
	case r.Meta.Version == 1:
		verb = apigen.AuthzVerb_AUTHZ_VERB_CREATE
	}
	return DeploymentMutationOf(verb, r)
}

func DeploymentMutationOf(verb apigen.AuthzVerb, r *apigen.DeploymentRecord) Mutation {
	m := Mutation{
		EventMeta: EventMeta{GlobalSeq: r.Meta.UpdatedSeq, EventTime: r.Meta.UpdatedTime, Author: r.Meta.UpdatedActor, EventType: verb},
		RowID:     int64(r.Meta.Version), Type: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, ID: r.Deployment.ID,
	}
	if verb != apigen.AuthzVerb_AUTHZ_VERB_DELETE {
		value := r.Deployment
		m.Entity = entityOf(apigen.CoreEntityValueOneof{Deployment: &value})
	}
	return m
}

func InstanceMutation(verb apigen.AuthzVerb, e *InstanceEvent) Mutation {
	value := e.Value
	value.ID = e.InstanceID
	return Mutation{
		EventMeta: EventMeta{GlobalSeq: e.Seq, EventTime: e.EventTime, EventType: verb},
		RowID:     int64(e.InstanceID), Type: apigen.CoreEntityType_CORE_ENTITY_INSTANCE, ID: e.InstanceID,
		Entity: entityOf(apigen.CoreEntityValueOneof{Instance: &value}),
	}
}

func NodeMutation(verb apigen.AuthzVerb, e *NodeEvent) Mutation {
	value := e.Value
	value.ID = e.NodeID
	return Mutation{
		EventMeta: EventMeta{GlobalSeq: e.Seq, EventTime: e.EventTime, Author: e.Author, EventType: verb},
		RowID:     int64(e.NodeID), Type: apigen.CoreEntityType_CORE_ENTITY_NODE, ID: e.NodeID,
		Entity: entityOf(apigen.CoreEntityValueOneof{Node: &value}),
	}
}

func SecretMutation(meta EventMeta, id uint64, s apigen.Secret) Mutation {
	s.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_SECRET, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{Secret: &s})}
}

func PlainValueMutation(meta EventMeta, id uint64, c apigen.PlainValue) Mutation {
	c.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{PlainValue: &c})}
}

func AssetMutation(meta EventMeta, id uint64, a apigen.Asset) Mutation {
	a.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_ASSET, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{Asset: &a})}
}

func NetworkPolicyMutation(meta EventMeta, id uint64, p apigen.NetworkPolicy) Mutation {
	p.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NetworkPolicy: &p})}
}

func SpaceDomainPolicyMutation(meta EventMeta, id uint64, p apigen.SpaceDomainPolicy) Mutation {
	p.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{SpaceDomainPolicy: &p})}
}

func NodeAccessPolicyMutation(meta EventMeta, id uint64, p apigen.NodeAccessPolicy) Mutation {
	p.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NodeAccessPolicy: &p})}
}

func AcmeIssuanceAttemptMutation(meta EventMeta, id uint64, a apigen.AcmeIssuanceAttempt) Mutation {
	a.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{AcmeIssuanceAttempt: &a})}
}

func SpaceMutation(meta EventMeta, space apigen.Space) Mutation {
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_SPACE, ID: space.ID, Entity: entityOf(apigen.CoreEntityValueOneof{Space: &space})}
}

// UserMutation carries the account with its authentication material.
func UserMutation(meta EventMeta, u apigen.User) Mutation {
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_USER, ID: u.ID, Entity: entityOf(apigen.CoreEntityValueOneof{User: &u})}
}

func VaultDirectoryMutation(meta EventMeta, d *apigen.VaultDirectory) Mutation {
	value := *d
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, ID: d.ID, Entity: entityOf(apigen.CoreEntityValueOneof{VaultDirectory: &value})}
}

func AssetDirectoryMutation(meta EventMeta, d apigen.AssetDirectory) Mutation {
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, ID: d.ID, Entity: entityOf(apigen.CoreEntityValueOneof{AssetDirectory: &d})}
}

func AuthzGrantTemplateMutation(meta EventMeta, t apigen.AuthzGrantTemplate) Mutation {
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, ID: t.ID, Entity: entityOf(apigen.CoreEntityValueOneof{AuthzGrantTemplate: &t})}
}

func AuthzGrantMutation(meta EventMeta, id uint64, g apigen.AuthzGrant) Mutation {
	g.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{AuthzGrant: &g})}
}

const SystemConfigEntityID uint64 = 1

func SystemConfigMutation(meta EventMeta, cfg *apigen.SystemConfig) Mutation {
	value := *cfg
	value.ID = uint32(SystemConfigEntityID)
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, ID: SystemConfigEntityID, Entity: entityOf(apigen.CoreEntityValueOneof{SystemConfig: &value})}
}

func InstanceStatusMutation(seq, eventTime int64, st *apigen.InstanceStatus) Mutation {
	value := *st
	return Mutation{
		EventMeta: EventMeta{GlobalSeq: seq, EventTime: eventTime, EventType: apigen.AuthzVerb_AUTHZ_VERB_UPDATE},
		Type:      apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, ID: st.InstanceID,
		Entity: entityOf(apigen.CoreEntityValueOneof{InstanceStatus: &value}),
	}
}

func NodeStatusMutation(seq, eventTime int64, st *apigen.NodeStatus) Mutation {
	value := *st
	return Mutation{
		EventMeta: EventMeta{GlobalSeq: seq, EventTime: eventTime, EventType: apigen.AuthzVerb_AUTHZ_VERB_UPDATE},
		Type:      apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS, ID: st.NodeID,
		Entity: entityOf(apigen.CoreEntityValueOneof{NodeStatus: &value}),
	}
}

// AgentSessionMutation and UserSessionMutation carry the session document
// with its token hash; id is the stream entity id, not the token's.
func AgentSessionMutation(meta EventMeta, id uint64, s *apigen.AgentSession) Mutation {
	value := *s
	value.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{AgentSession: &value})}
}

func UserSessionMutation(meta EventMeta, id uint64, s *apigen.UserSession) Mutation {
	value := *s
	value.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{UserSession: &value})}
}

func NixStoreResetMutation(meta EventMeta, id uint64, r *apigen.NixStoreReset) Mutation {
	value := *r
	value.ID = id
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET, ID: id, Entity: entityOf(apigen.CoreEntityValueOneof{NixStoreReset: &value})}
}

func SecretKeyslotMutation(meta EventMeta, k apigen.SecretKeyslot) Mutation {
	return Mutation{EventMeta: meta, Type: apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, ID: k.ID, Entity: entityOf(apigen.CoreEntityValueOneof{SecretKeyslot: &k})}
}

// DeleteMutation is the delete of one entity; the payload stays empty.
func DeleteMutation(meta EventMeta, t apigen.CoreEntityType, id uint64) Mutation {
	meta.EventType = apigen.AuthzVerb_AUTHZ_VERB_DELETE
	return Mutation{EventMeta: meta, Type: t, ID: id}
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
	case v.NodeStatus != nil:
		v.NodeStatus.NodeID = id
	case v.AgentSession != nil:
		v.AgentSession.ID = id
	case v.UserSession != nil:
		v.UserSession.ID = id
	case v.NixStoreReset != nil:
		v.NixStoreReset.ID = id
	case v.SecretKeyslot != nil:
		v.SecretKeyslot.ID = id
	case v.SpaceDomainPolicy != nil:
		v.SpaceDomainPolicy.ID = id
	case v.NodeAccessPolicy != nil:
		v.NodeAccessPolicy.ID = id
	case v.LogChunk != nil:
		v.LogChunk.ID = id
	case v.DeploymentMetricsChunk != nil:
		v.DeploymentMetricsChunk.ID = id
	case v.NodeMetricsChunk != nil:
		v.NodeMetricsChunk.ID = id
	case v.AcmeIssuanceAttempt != nil:
		v.AcmeIssuanceAttempt.ID = id
	}
}

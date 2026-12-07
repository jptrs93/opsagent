package pq

import "github.com/jptrs93/opsagent/backend/apigen"

type NodeEvent struct {
	NodeID uint64
	Meta   apigen.WriteMetadata
	Value  apigen.Node
}

type SecretEvent struct {
	SecretID     uint64
	Meta         apigen.WriteMetadata
	ValueVersion uint32
	Value        apigen.Secret
}

type PlainValueEvent struct {
	PlainValueID uint64
	Meta         apigen.WriteMetadata
	ValueVersion uint32
	Value        apigen.PlainValue
}

type AssetEvent struct {
	AssetID      uint64
	Meta         apigen.WriteMetadata
	ValueVersion uint32
	Value        apigen.Asset
}

type NetworkPolicyEvent struct {
	NetworkPolicyID uint64
	Meta            apigen.WriteMetadata
	Value           apigen.NetworkPolicy
}

type SpaceDomainPolicyEvent struct {
	SpaceDomainPolicyID uint64
	Meta                apigen.WriteMetadata
	Value               apigen.SpaceDomainPolicy
}

type AcmeIssuanceAttemptEvent struct {
	AttemptID uint64
	Meta      apigen.WriteMetadata
	Value     apigen.AcmeIssuanceAttempt
}

type NodeAccessPolicyEvent struct {
	NodeAccessPolicyID uint64
	Meta               apigen.WriteMetadata
	Value              apigen.NodeAccessPolicy
}

type NodeProfileEvent struct {
	NodeProfileID uint64
	Meta          apigen.WriteMetadata
	Value         apigen.NodeProfile
}

type ServiceAccountEvent struct {
	ServiceAccountID uint64
	Meta             apigen.WriteMetadata
	Value            apigen.ServiceAccount
}

type InstanceSessionEvent struct {
	SessionID uint64
	Meta      apigen.WriteMetadata
	Value     apigen.InstanceSession
}

type InstanceEvent struct {
	InstanceID uint64
	Meta       apigen.WriteMetadata
	Value      apigen.Instance
}

func (v *SecretEvent) SpaceID() uint64 {
	if v == nil {
		return 0
	}
	return v.Value.SpaceID
}

func (v *PlainValueEvent) SpaceID() uint64 {
	if v == nil {
		return 0
	}
	return v.Value.SpaceID
}

func (v *AssetEvent) SpaceID() uint64 {
	if v == nil {
		return 0
	}
	return v.Value.SpaceID
}

func (v *SecretEvent) Mutation(kind apigen.MutationKind) Mutation {
	return SecretMutation(kind, v.SecretID, v.Value)
}

func (v *PlainValueEvent) Mutation(kind apigen.MutationKind) Mutation {
	return PlainValueMutation(kind, v.PlainValueID, v.Value)
}

func (v *AssetEvent) Mutation(kind apigen.MutationKind) Mutation {
	return AssetMutation(kind, v.AssetID, v.Value)
}

func (v *NetworkPolicyEvent) Mutation(kind apigen.MutationKind) Mutation {
	return NetworkPolicyMutation(kind, v.NetworkPolicyID, v.Value)
}

func (v *SpaceDomainPolicyEvent) Mutation(kind apigen.MutationKind) Mutation {
	return SpaceDomainPolicyMutation(kind, v.SpaceDomainPolicyID, v.Value)
}

func (v *NodeAccessPolicyEvent) Mutation(kind apigen.MutationKind) Mutation {
	return NodeAccessPolicyMutation(kind, v.NodeAccessPolicyID, v.Value)
}

func (v *NodeProfileEvent) Mutation(kind apigen.MutationKind) Mutation {
	return NodeProfileMutation(kind, v.NodeProfileID, v.Value)
}

func (v *AcmeIssuanceAttemptEvent) Mutation(kind apigen.MutationKind) Mutation {
	return AcmeIssuanceAttemptMutation(kind, v.AttemptID, v.Value)
}

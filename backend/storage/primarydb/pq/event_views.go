package pq

import "github.com/jptrs93/opsagent/backend/apigen"

type NodeEvent struct {
	NodeID      uint64
	Seq         int64
	Author      int64
	CreatedTime int64
	EventTime   int64
	Value       apigen.Node
}

type SecretEvent struct {
	SecretID     uint64
	Seq          int64
	Author       int64
	CreatedTime  int64
	EventTime    int64
	ValueVersion uint32
	Value        apigen.Secret
}

type PlainValueEvent struct {
	PlainValueID uint64
	Seq          int64
	Author       int64
	CreatedTime  int64
	EventTime    int64
	ValueVersion uint32
	Value        apigen.PlainValue
}

type AssetEvent struct {
	AssetID      uint64
	Seq          int64
	Author       int64
	CreatedTime  int64
	EventTime    int64
	ValueVersion uint32
	Value        apigen.Asset
}

type NetworkPolicyEvent struct {
	NetworkPolicyID uint64
	Seq             int64
	Author          int64
	CreatedTime     int64
	EventTime       int64
	Value           apigen.NetworkPolicy
}

type SpaceDomainPolicyEvent struct {
	SpaceDomainPolicyID uint64
	Seq                 int64
	Author              int64
	CreatedTime         int64
	EventTime           int64
	Value               apigen.SpaceDomainPolicy
}

type AcmeIssuanceAttemptEvent struct {
	AttemptID   uint64
	Seq         int64
	Author      int64
	CreatedTime int64
	EventTime   int64
	Value       apigen.AcmeIssuanceAttempt
}

type NodeAccessPolicyEvent struct {
	NodeAccessPolicyID uint64
	Seq                int64
	Author             int64
	CreatedTime        int64
	EventTime          int64
	Value              apigen.NodeAccessPolicy
}

type InstanceEvent struct {
	InstanceID  uint64
	Seq         int64
	Author      int64
	CreatedTime int64
	EventTime   int64
	Value       apigen.Instance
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

func viewMeta(seq, eventTime, author int64, verb apigen.AuthzVerb) EventMeta {
	return EventMeta{GlobalSeq: seq, EventTime: eventTime, Author: author, EventType: verb}
}

func (v *SecretEvent) Mutation(verb apigen.AuthzVerb) Mutation {
	return SecretMutation(viewMeta(v.Seq, v.EventTime, v.Author, verb), v.SecretID, v.Value)
}

func (v *PlainValueEvent) Mutation(verb apigen.AuthzVerb) Mutation {
	return PlainValueMutation(viewMeta(v.Seq, v.EventTime, v.Author, verb), v.PlainValueID, v.Value)
}

func (v *AssetEvent) Mutation(verb apigen.AuthzVerb) Mutation {
	return AssetMutation(viewMeta(v.Seq, v.EventTime, v.Author, verb), v.AssetID, v.Value)
}

func (v *NetworkPolicyEvent) Mutation(verb apigen.AuthzVerb) Mutation {
	return NetworkPolicyMutation(viewMeta(v.Seq, v.EventTime, v.Author, verb), v.NetworkPolicyID, v.Value)
}

func (v *SpaceDomainPolicyEvent) Mutation(verb apigen.AuthzVerb) Mutation {
	return SpaceDomainPolicyMutation(viewMeta(v.Seq, v.EventTime, v.Author, verb), v.SpaceDomainPolicyID, v.Value)
}

func (v *NodeAccessPolicyEvent) Mutation(verb apigen.AuthzVerb) Mutation {
	return NodeAccessPolicyMutation(viewMeta(v.Seq, v.EventTime, v.Author, verb), v.NodeAccessPolicyID, v.Value)
}

func (v *AcmeIssuanceAttemptEvent) Mutation(verb apigen.AuthzVerb) Mutation {
	return AcmeIssuanceAttemptMutation(viewMeta(v.Seq, v.EventTime, v.Author, verb), v.AttemptID, v.Value)
}

func Written(m Mutation) *apigen.CoreWriteUpdate {
	u := NewUpdate(m)
	u.Seq = m.GlobalSeq
	return u
}

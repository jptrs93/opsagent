package statetree

import (
	"github.com/jptrs93/opsagent/backend/apigen"
)

func encode(v apigen.StateLeafValueOneof) []byte {
	return (&apigen.StateLeaf{Value: v}).EncodeUnchecked()
}

func IDLeaf(id uint64) []byte { return encode(apigen.StateLeafValueOneof{ID: &id}) }

func HostnameLeaf(hostname string) []byte {
	return encode(apigen.StateLeafValueOneof{Hostname: &hostname})
}

// ListLeaf is the descriptor of a list the tree does not hold whole: the
// number of elements the list has in the tables.
func ListLeaf(count uint64) []byte {
	return encode(apigen.StateLeafValueOneof{List: &apigen.ListDescriptor{Count: count}})
}

// DeploymentWrapperOf is one version of a deployment in its wrapper. The
// version that deletes a deployment holds no deployment.
func DeploymentWrapperOf(r *apigen.DeploymentRecord) apigen.DeploymentWrapper {
	w := apigen.DeploymentWrapper{Metadata: r.Metadata}
	if !r.Deleted {
		w.Deployment = apigen.Some(r.Deployment)
	}
	return w
}

// LeafOf is the leaf of an entity as the tables hold it. A status and a
// chunk record have no wrapper.
func LeafOf(e *apigen.EntityRow) (apigen.StateLeafValueOneof, bool) {
	md := e.Metadata
	v := &e.Entity.Value
	switch {
	case v.Deployment != nil:
		w := apigen.DeploymentWrapper{Metadata: md}
		if !e.Deleted {
			w.Deployment = apigen.Some(*v.Deployment)
		}
		return apigen.StateLeafValueOneof{Deployment: &w}, true
	case v.Instance != nil:
		return apigen.StateLeafValueOneof{Instance: &apigen.InstanceWrapper{Metadata: md, Instance: *v.Instance}}, true
	case v.Node != nil:
		return apigen.StateLeafValueOneof{Node: &apigen.NodeWrapper{Metadata: md, Node: *v.Node}}, true
	case v.Secret != nil:
		return apigen.StateLeafValueOneof{Secret: &apigen.SecretWrapper{Metadata: md, Secret: *v.Secret}}, true
	case v.PlainValue != nil:
		return apigen.StateLeafValueOneof{PlainValue: &apigen.PlainValueWrapper{Metadata: md, PlainValue: *v.PlainValue}}, true
	case v.Asset != nil:
		return apigen.StateLeafValueOneof{Asset: &apigen.AssetWrapper{Metadata: md, Asset: *v.Asset}}, true
	case v.NetworkPolicy != nil:
		return apigen.StateLeafValueOneof{NetworkPolicy: &apigen.NetworkPolicyWrapper{Metadata: md, NetworkPolicy: *v.NetworkPolicy}}, true
	case v.Space != nil:
		return apigen.StateLeafValueOneof{Space: &apigen.SpaceWrapper{Metadata: md, Space: *v.Space}}, true
	case v.User != nil:
		return apigen.StateLeafValueOneof{User: &apigen.UserWrapper{Metadata: md, User: *v.User}}, true
	case v.VaultDirectory != nil:
		return apigen.StateLeafValueOneof{VaultDirectory: &apigen.VaultDirectoryWrapper{Metadata: md, VaultDirectory: *v.VaultDirectory}}, true
	case v.AssetDirectory != nil:
		return apigen.StateLeafValueOneof{AssetDirectory: &apigen.AssetDirectoryWrapper{Metadata: md, AssetDirectory: *v.AssetDirectory}}, true
	case v.AuthzGrantTemplate != nil:
		return apigen.StateLeafValueOneof{GrantTemplate: &apigen.AuthzGrantTemplateWrapper{Metadata: md, GrantTemplate: *v.AuthzGrantTemplate}}, true
	case v.AuthzGrant != nil:
		return apigen.StateLeafValueOneof{Grant: &apigen.AuthzGrantWrapper{Metadata: md, Grant: *v.AuthzGrant}}, true
	case v.SpaceDomainPolicy != nil:
		return apigen.StateLeafValueOneof{SpaceDomainPolicy: &apigen.SpaceDomainPolicyWrapper{Metadata: md, SpaceDomainPolicy: *v.SpaceDomainPolicy}}, true
	case v.NodeAccessPolicy != nil:
		return apigen.StateLeafValueOneof{NodeAccessPolicy: &apigen.NodeAccessPolicyWrapper{Metadata: md, NodeAccessPolicy: *v.NodeAccessPolicy}}, true
	case v.AcmeIssuanceAttempt != nil:
		return apigen.StateLeafValueOneof{AcmeAttempt: &apigen.AcmeIssuanceAttemptWrapper{Metadata: md, Attempt: *v.AcmeIssuanceAttempt}}, true
	case v.SystemConfig != nil:
		return apigen.StateLeafValueOneof{SystemConfig: &apigen.SystemConfigWrapper{Metadata: md, SystemConfig: *v.SystemConfig}}, true
	case v.NixStoreReset != nil:
		return apigen.StateLeafValueOneof{NixStoreReset: &apigen.NixStoreResetWrapper{Metadata: md, NixStoreReset: *v.NixStoreReset}}, true
	case v.SecretKeyslot != nil:
		return apigen.StateLeafValueOneof{Keyslot: &apigen.SecretKeyslotWrapper{Metadata: md, Keyslot: *v.SecretKeyslot}}, true
	case v.RootKey != nil:
		return apigen.StateLeafValueOneof{RootKey: &apigen.RootKeyWrapper{Metadata: md, RootKey: *v.RootKey}}, true
	case v.AgentSession != nil:
		return apigen.StateLeafValueOneof{AgentSession: &apigen.AgentSessionWrapper{Metadata: md, Session: *v.AgentSession}}, true
	case v.UserSession != nil:
		return apigen.StateLeafValueOneof{UserSession: &apigen.UserSessionWrapper{Metadata: md, Session: *v.UserSession}}, true
	case v.UserInvite != nil:
		return apigen.StateLeafValueOneof{UserInvite: &apigen.UserInviteWrapper{Metadata: md, Invite: *v.UserInvite}}, true
	case v.UserRecovery != nil:
		return apigen.StateLeafValueOneof{UserRecovery: &apigen.UserRecoveryWrapper{Metadata: md, Recovery: *v.UserRecovery}}, true
	case v.NodeInvite != nil:
		return apigen.StateLeafValueOneof{NodeInvite: &apigen.NodeInviteWrapper{Metadata: md, Invite: *v.NodeInvite}}, true
	case v.AgentSessionInvite != nil:
		return apigen.StateLeafValueOneof{AgentSessionInvite: &apigen.AgentSessionInviteWrapper{Metadata: md, Invite: *v.AgentSessionInvite}}, true
	case v.NodeProfile != nil:
		return apigen.StateLeafValueOneof{NodeProfile: &apigen.NodeProfileWrapper{Metadata: md, NodeProfile: *v.NodeProfile}}, true
	case v.ServiceAccount != nil:
		return apigen.StateLeafValueOneof{ServiceAccount: &apigen.ServiceAccountWrapper{Metadata: md, ServiceAccount: *v.ServiceAccount}}, true
	case v.InstanceSession != nil:
		return apigen.StateLeafValueOneof{InstanceSession: &apigen.InstanceSessionWrapper{Metadata: md, Session: *v.InstanceSession}}, true
	case v.InstanceStatus != nil:
		return apigen.StateLeafValueOneof{InstanceStatus: v.InstanceStatus}, true
	case v.NodeObservedStatus != nil:
		return apigen.StateLeafValueOneof{NodeObservedStatus: v.NodeObservedStatus}, true
	case v.NodeReportedStatus != nil:
		return apigen.StateLeafValueOneof{NodeReportedStatus: v.NodeReportedStatus}, true
	case v.LogChunk != nil:
		return apigen.StateLeafValueOneof{LogChunk: v.LogChunk}, true
	case v.DeploymentMetricsChunk != nil:
		return apigen.StateLeafValueOneof{DeploymentMetricsChunk: v.DeploymentMetricsChunk}, true
	case v.NodeMetricsChunk != nil:
		return apigen.StateLeafValueOneof{NodeMetricsChunk: v.NodeMetricsChunk}, true
	}
	return apigen.StateLeafValueOneof{}, false
}

func Encode(v apigen.StateLeafValueOneof) []byte { return encode(v) }

// Public clears what no viewer receives: sealed secret bytes, credentials
// and token hashes. It returns v changed in place.
func Public(v *apigen.StateLeafValueOneof) bool {
	var e apigen.CoreEntity
	switch {
	case v.Secret != nil:
		e.Value.Secret = &v.Secret.Secret
	case v.User != nil:
		e.Value.User = &v.User.User
	case v.AgentSession != nil:
		e.Value.AgentSession = &v.AgentSession.Session
	case v.UserSession != nil:
		e.Value.UserSession = &v.UserSession.Session
	case v.UserInvite != nil:
		e.Value.UserInvite = &v.UserInvite.Invite
	case v.UserRecovery != nil:
		e.Value.UserRecovery = &v.UserRecovery.Recovery
	case v.NodeInvite != nil:
		e.Value.NodeInvite = &v.NodeInvite.Invite
	case v.AgentSessionInvite != nil:
		e.Value.AgentSessionInvite = &v.AgentSessionInvite.Invite
	}
	return e.ClearHidden()
}

const (
	armSecret             = 15
	armUser               = 20
	armAgentSession       = 21
	armUserSession        = 22
	armUserInvite         = 31
	armUserRecovery       = 32
	armNodeInvite         = 42
	armAgentSessionInvite = 47
)

// Arm is the field number of the kind a leaf states.
func Arm(leaf []byte) uint64 {
	var tag uint64
	for i, b := range leaf {
		tag |= uint64(b&0x7f) << (7 * i)
		if b < 0x80 {
			return tag >> 3
		}
		if i == 9 {
			break
		}
	}
	return 0
}

// PublicLeaf is a leaf as a viewer receives it. A leaf with nothing to
// clear is returned as it is.
func PublicLeaf(leaf []byte) []byte {
	switch Arm(leaf) {
	case armSecret, armUser, armAgentSession, armUserSession, armUserInvite, armUserRecovery, armNodeInvite, armAgentSessionInvite:
	default:
		return leaf
	}
	decoded, err := apigen.DecodeStateLeaf(leaf)
	if err != nil {
		panic("state tree holds a leaf that does not decode: " + err.Error())
	}
	Public(&decoded.Value)
	return decoded.EncodeUnchecked()
}

// EntityOf is the entity a leaf holds with its write metadata: the inverse
// of LeafOf. A key leaf holds no entity, and the version that deletes a
// deployment holds an entity with no deployment.
func EntityOf(v *apigen.StateLeafValueOneof) (apigen.CoreEntity, apigen.WriteMetadata, bool) {
	of := func(e apigen.CoreEntityValueOneof, md apigen.WriteMetadata) (apigen.CoreEntity, apigen.WriteMetadata, bool) {
		return apigen.CoreEntity{Value: e}, md, true
	}
	switch {
	case v.Deployment != nil:
		if !v.Deployment.Deployment.Present {
			return of(apigen.CoreEntityValueOneof{}, v.Deployment.Metadata)
		}
		return of(apigen.CoreEntityValueOneof{Deployment: &v.Deployment.Deployment.Value}, v.Deployment.Metadata)
	case v.Instance != nil:
		return of(apigen.CoreEntityValueOneof{Instance: &v.Instance.Instance}, v.Instance.Metadata)
	case v.Node != nil:
		return of(apigen.CoreEntityValueOneof{Node: &v.Node.Node}, v.Node.Metadata)
	case v.Secret != nil:
		return of(apigen.CoreEntityValueOneof{Secret: &v.Secret.Secret}, v.Secret.Metadata)
	case v.PlainValue != nil:
		return of(apigen.CoreEntityValueOneof{PlainValue: &v.PlainValue.PlainValue}, v.PlainValue.Metadata)
	case v.Asset != nil:
		return of(apigen.CoreEntityValueOneof{Asset: &v.Asset.Asset}, v.Asset.Metadata)
	case v.NetworkPolicy != nil:
		return of(apigen.CoreEntityValueOneof{NetworkPolicy: &v.NetworkPolicy.NetworkPolicy}, v.NetworkPolicy.Metadata)
	case v.Space != nil:
		return of(apigen.CoreEntityValueOneof{Space: &v.Space.Space}, v.Space.Metadata)
	case v.User != nil:
		return of(apigen.CoreEntityValueOneof{User: &v.User.User}, v.User.Metadata)
	case v.VaultDirectory != nil:
		return of(apigen.CoreEntityValueOneof{VaultDirectory: &v.VaultDirectory.VaultDirectory}, v.VaultDirectory.Metadata)
	case v.AssetDirectory != nil:
		return of(apigen.CoreEntityValueOneof{AssetDirectory: &v.AssetDirectory.AssetDirectory}, v.AssetDirectory.Metadata)
	case v.GrantTemplate != nil:
		return of(apigen.CoreEntityValueOneof{AuthzGrantTemplate: &v.GrantTemplate.GrantTemplate}, v.GrantTemplate.Metadata)
	case v.Grant != nil:
		return of(apigen.CoreEntityValueOneof{AuthzGrant: &v.Grant.Grant}, v.Grant.Metadata)
	case v.SpaceDomainPolicy != nil:
		return of(apigen.CoreEntityValueOneof{SpaceDomainPolicy: &v.SpaceDomainPolicy.SpaceDomainPolicy}, v.SpaceDomainPolicy.Metadata)
	case v.NodeAccessPolicy != nil:
		return of(apigen.CoreEntityValueOneof{NodeAccessPolicy: &v.NodeAccessPolicy.NodeAccessPolicy}, v.NodeAccessPolicy.Metadata)
	case v.AcmeAttempt != nil:
		return of(apigen.CoreEntityValueOneof{AcmeIssuanceAttempt: &v.AcmeAttempt.Attempt}, v.AcmeAttempt.Metadata)
	case v.SystemConfig != nil:
		return of(apigen.CoreEntityValueOneof{SystemConfig: &v.SystemConfig.SystemConfig}, v.SystemConfig.Metadata)
	case v.NixStoreReset != nil:
		return of(apigen.CoreEntityValueOneof{NixStoreReset: &v.NixStoreReset.NixStoreReset}, v.NixStoreReset.Metadata)
	case v.Keyslot != nil:
		return of(apigen.CoreEntityValueOneof{SecretKeyslot: &v.Keyslot.Keyslot}, v.Keyslot.Metadata)
	case v.RootKey != nil:
		return of(apigen.CoreEntityValueOneof{RootKey: &v.RootKey.RootKey}, v.RootKey.Metadata)
	case v.AgentSession != nil:
		return of(apigen.CoreEntityValueOneof{AgentSession: &v.AgentSession.Session}, v.AgentSession.Metadata)
	case v.UserSession != nil:
		return of(apigen.CoreEntityValueOneof{UserSession: &v.UserSession.Session}, v.UserSession.Metadata)
	case v.UserInvite != nil:
		return of(apigen.CoreEntityValueOneof{UserInvite: &v.UserInvite.Invite}, v.UserInvite.Metadata)
	case v.UserRecovery != nil:
		return of(apigen.CoreEntityValueOneof{UserRecovery: &v.UserRecovery.Recovery}, v.UserRecovery.Metadata)
	case v.NodeInvite != nil:
		return of(apigen.CoreEntityValueOneof{NodeInvite: &v.NodeInvite.Invite}, v.NodeInvite.Metadata)
	case v.AgentSessionInvite != nil:
		return of(apigen.CoreEntityValueOneof{AgentSessionInvite: &v.AgentSessionInvite.Invite}, v.AgentSessionInvite.Metadata)
	case v.NodeProfile != nil:
		return of(apigen.CoreEntityValueOneof{NodeProfile: &v.NodeProfile.NodeProfile}, v.NodeProfile.Metadata)
	case v.ServiceAccount != nil:
		return of(apigen.CoreEntityValueOneof{ServiceAccount: &v.ServiceAccount.ServiceAccount}, v.ServiceAccount.Metadata)
	case v.InstanceSession != nil:
		return of(apigen.CoreEntityValueOneof{InstanceSession: &v.InstanceSession.Session}, v.InstanceSession.Metadata)
	case v.InstanceStatus != nil:
		return of(apigen.CoreEntityValueOneof{InstanceStatus: v.InstanceStatus}, apigen.WriteMetadata{})
	case v.NodeObservedStatus != nil:
		return of(apigen.CoreEntityValueOneof{NodeObservedStatus: v.NodeObservedStatus}, apigen.WriteMetadata{})
	case v.NodeReportedStatus != nil:
		return of(apigen.CoreEntityValueOneof{NodeReportedStatus: v.NodeReportedStatus}, apigen.WriteMetadata{})
	case v.LogChunk != nil:
		return of(apigen.CoreEntityValueOneof{LogChunk: v.LogChunk}, apigen.WriteMetadata{})
	case v.DeploymentMetricsChunk != nil:
		return of(apigen.CoreEntityValueOneof{DeploymentMetricsChunk: v.DeploymentMetricsChunk}, apigen.WriteMetadata{})
	case v.NodeMetricsChunk != nil:
		return of(apigen.CoreEntityValueOneof{NodeMetricsChunk: v.NodeMetricsChunk}, apigen.WriteMetadata{})
	}
	return apigen.CoreEntity{}, apigen.WriteMetadata{}, false
}

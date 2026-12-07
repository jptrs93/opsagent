package laws

import (
	"bytes"
	"errors"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
)

// The rules of this file read one entity and nothing else of the state: its
// body alone (Shape), or its body with the version before it (Change). The
// rules that read other entities are the engine's.

var (
	// ErrFixed refuses a change of a field that is fixed after the create.
	ErrFixed = errors.New("a field that is fixed after the create was changed")
	// ErrSpaceInvalid refuses a space whose name is empty or has surrounding
	// space, and a write to a space every cluster starts with.
	ErrSpaceInvalid  = errors.New("invalid space")
	ErrSpaceNotFound = errors.New("space not found")
	// ErrNodeInvalid refuses a node whose name is empty or has surrounding
	// space.
	ErrNodeInvalid = errors.New("invalid node")
)

func trimmed(s string) bool { return s == strings.TrimSpace(s) }

// MaxLinkUses is the most uses a new invite allows.
const MaxLinkUses = 1000

// LinkKeyForm reports whether the key of a new link is 32 to 128 characters
// of the URL-safe base64 alphabet. The token of the link is the kind, the
// id of the entity, a dot and the key.
func LinkKeyForm(key string) bool {
	if len(key) < 32 || len(key) > 128 {
		return false
	}
	for _, c := range key {
		if !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '-' || c == '_') {
			return false
		}
	}
	return true
}

// LinkUsesForm reports whether a new invite states a limit of 1 to
// MaxLinkUses uses.
func LinkUsesForm(max apigen.Maybe[uint32]) bool {
	return max.Present && max.Value >= 1 && max.Value <= MaxLinkUses
}

// Shape is the rules of an entity that read its body alone.
func Shape(e *apigen.CoreEntity) error {
	switch v := e.Value; {
	case v.Space != nil:
		if v.Space.Name == "" || !trimmed(v.Space.Name) {
			return ErrSpaceInvalid
		}
	case v.VaultDirectory != nil:
		if d := v.VaultDirectory; !ValidValueName(d.Key) || !trimmed(d.Key) || d.SpaceID == 0 {
			return ErrValueNameInvalid
		}
	case v.AssetDirectory != nil:
		if d := v.AssetDirectory; !ValidAssetKey(d.Key) || !trimmed(d.Key) || d.SpaceID == 0 {
			return ErrAssetKeyInvalid
		}
	case v.NetworkPolicy != nil:
		return netpolicy.ValidateShape(v.NetworkPolicy)
	case v.SpaceDomainPolicy != nil:
		return RequireNormalSpaceDomainPolicy(v.SpaceDomainPolicy)
	case v.NodeAccessPolicy != nil:
		return RequireNormalNodeAccessPolicy(v.NodeAccessPolicy)
	case v.AuthzGrant != nil:
		return authz.ValidateGrant(v.AuthzGrant)
	case v.AuthzGrantTemplate != nil:
		return authz.ValidateTemplate(v.AuthzGrantTemplate)
	case v.Deployment != nil:
		return deployrules.CheckShape(v.Deployment)
	case v.PlainValue != nil:
		if p := v.PlainValue; !ValidValueName(p.Fs.Key) || !trimmed(p.Fs.Key) {
			return ErrValueNameInvalid
		} else if p.SpaceID == 0 {
			return ErrSpaceNotFound
		}
	case v.Asset != nil:
		if a := v.Asset; !ValidAssetKey(a.Fs.Key) || !trimmed(a.Fs.Key) {
			return ErrAssetKeyInvalid
		}
	case v.Node != nil:
		if name := v.Node.Operator.Name; name == "" || !trimmed(name) {
			return ErrNodeInvalid
		}
	}
	return nil
}

func same(a, b *apigen.CoreEntity) bool {
	return bytes.Equal(a.EncodeUnchecked(), b.EncodeUnchecked())
}

// Change is the rules of a mutation that read the entity before it and
// after it: the fields fixed after the create, and the rules on the change.
// before is nil in a create, and after in a delete.
func Change(before, after *apigen.CoreEntity) error {
	create, deleted := before == nil, after == nil
	update := !create && !deleted
	one := after
	if deleted {
		one = before
	}
	switch v := one.Value; {
	case v.Space != nil:
		if !create && (v.Space.ID == SystemSpaceID || v.Space.ID == DefaultSpaceID) {
			if deleted {
				return apigen.Breaks(apigen.LawSpaceBuiltinSpaceUndeletable, ErrSpaceInvalid)
			}
			return apigen.Breaks(apigen.LawSpaceBuiltinSpaceNotUpdated, ErrSpaceInvalid)
		}
	case v.VaultDirectory != nil:
		if update && after.Value.VaultDirectory.SpaceID != before.Value.VaultDirectory.SpaceID {
			return apigen.Breaks(apigen.LawVaultDirectoryFixedAfterCreation, ErrValueSpaceMoveUnsupported, apigen.At{}.F(2))
		}
	case v.AssetDirectory != nil:
		if update && after.Value.AssetDirectory.SpaceID != before.Value.AssetDirectory.SpaceID {
			return apigen.Breaks(apigen.LawAssetDirectoryFixedAfterCreation, ErrAssetSpaceMoveUnsupported, apigen.At{}.F(2))
		}
	case v.AuthzGrant != nil:
		return authz.ValidateGrantChange(grantOf(before), grantOf(after))
	case v.AuthzGrantTemplate != nil:
		return authz.ValidateTemplateChange(templateOf(before), templateOf(after))
	case v.NodeAccessPolicy != nil:
		return nodeAccessPolicyChange(before, after)
	case v.Deployment != nil:
		if create {
			return deployrules.CheckChange(nil, &apigen.DeploymentRecord{Deployment: *after.Value.Deployment})
		}
		if update {
			return deployrules.CheckChange(&apigen.DeploymentRecord{Deployment: *before.Value.Deployment}, &apigen.DeploymentRecord{Deployment: *after.Value.Deployment})
		}
	case v.Secret != nil:
		if update && after.Value.Secret.SpaceID != before.Value.Secret.SpaceID {
			return apigen.Breaks(apigen.LawSecretFixedAfterCreation, ErrValueSpaceMoveUnsupported, apigen.At{}.F(3))
		}
	case v.PlainValue != nil:
		if update && after.Value.PlainValue.SpaceID != before.Value.PlainValue.SpaceID {
			return apigen.Breaks(apigen.LawPlainValueFixedAfterCreation, ErrValueSpaceMoveUnsupported, apigen.At{}.F(3))
		}
	case v.Asset != nil:
		if !update {
			return nil
		}
		if after.Value.Asset.SpaceID != before.Value.Asset.SpaceID {
			return apigen.Breaks(apigen.LawAssetFixedAfterCreation, ErrAssetSpaceMoveUnsupported, apigen.At{}.F(3))
		}
	case v.SystemConfig != nil:
		if update && !bytes.Equal(before.Value.SystemConfig.NetworkUlaPrefix, after.Value.SystemConfig.NetworkUlaPrefix) {
			return apigen.Breaks(apigen.LawSystemConfigFixedAfterCreation, ErrFixed, apigen.At{}.F(4))
		}
	case v.NodeInvite != nil:
		if n := v.NodeInvite; create && (!LinkKeyForm(n.LinkKey) || n.Uses != 0 || n.RevokedAt.Present ||
			!LinkUsesForm(n.MaxUses) || !trimmed(n.Label)) {
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_INVITE_FORM, ErrNodeInviteForm)
		}
	case v.AgentSessionInvite != nil:
		if i := v.AgentSessionInvite; create && (!LinkKeyForm(i.LinkKey) || i.Uses != 0 || i.RevokedAt.Present ||
			!LinkUsesForm(i.MaxUses) || !trimmed(i.Label)) {
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_AGENT_SESSION_INVITE_FORM, ErrAgentSessionInviteForm)
		}
	case v.Node != nil:
		if update {
			return nodeChange(before.Value.Node, after)
		}
	}
	return nil
}

func grantOf(e *apigen.CoreEntity) *apigen.AuthzGrant {
	if e == nil {
		return nil
	}
	return e.Value.AuthzGrant
}

func templateOf(e *apigen.CoreEntity) *apigen.AuthzGrantTemplate {
	if e == nil {
		return nil
	}
	return e.Value.AuthzGrantTemplate
}

// A built-in node access policy is made by the primary. A write enables or
// disables it, and never the one that lets every node run the system space.
func nodeAccessPolicyChange(before, after *apigen.CoreEntity) error {
	none := apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_NONE
	switch {
	case before == nil:
		if after.Value.NodeAccessPolicy.Builtin != none {
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_BUILTIN_STATED, NodeAccessPolicyBuiltinErr)
		}
	case after == nil:
		if before.Value.NodeAccessPolicy.Builtin != none {
			return apigen.Breaks(apigen.LawNodeAccessPolicyBuiltinUndeletable, NodeAccessPolicyBuiltinErr)
		}
	default:
		was, is := before.Value.NodeAccessPolicy, after.Value.NodeAccessPolicy
		if was.Builtin == none && is.Builtin == none {
			return nil
		}
		if was.Builtin != is.Builtin {
			return apigen.Breaks(apigen.LawNodeAccessPolicyFixedAfterCreation, NodeAccessPolicyBuiltinErr, apigen.At{}.F(4))
		}
		if !nodeaccess.SameDefinition(*was, *is) {
			return apigen.Breaks(apigen.LawNodeAccessPolicyBuiltinReadOnly, NodeAccessPolicyBuiltinErr)
		}
	}
	return nil
}

// nodeSoftware is rule 11: a member that is not evicted states its
// software, a node that waits for an accept or was rejected states none, and
// a release of another version than the node held states its hash.
func nodeSoftware(before, after *apigen.Node) error {
	evicted := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED
	switch {
	case NodeIsMember(after) && !after.Software.Present:
		return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_SOFTWARE, ErrNodeSoftwareMissing)
	case !NodeIsMember(after) && after.Status != evicted && after.Software.Present:
		return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_SOFTWARE, ErrNodeSoftwareNotMember)
	case !after.Software.Present:
		return nil
	}
	is, was := after.Software.Value, before.Software
	for i, r := range []apigen.SoftwareRelease{is.Agent, is.Net} {
		held := ""
		if was.Present {
			held = [2]string{was.Value.Agent.Version, was.Value.Net.Version}[i]
		}
		if r.Version != held && !r.Sha256.Present {
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_SOFTWARE, ErrNodeSoftwareHash)
		}
	}
	return nil
}

// A node is made by an enrolment and written by the node and the primary. A
// write of a user changes its name, answers its request for enrolment, moves
// a member between normal and draining, and evicts a member. An accept makes
// the node a member and states the time it was enrolled, and a reject closes
// the request. Every other field is fixed for it.
func nodeChange(before *apigen.Node, written *apigen.CoreEntity) error {
	normal, draining := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING
	evicted := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED
	requested, cancelled := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
	after := written.Value.Node
	accepted := before.Status == requested && after.Status == normal
	if after.Status != before.Status {
		switch {
		case accepted && !after.Operator.EnrolledTime.Present:
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_STATUS_CHANGE, ErrNodeEnrolledTime)
		case accepted, before.Status == requested && after.Status == cancelled:
		case !NodeIsMember(before) || after.Status != normal && after.Status != draining && after.Status != evicted:
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_STATUS_CHANGE, ErrNodeNotMember)
		case NodeIsPrimary(before):
			return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_STATUS_CHANGE, ErrNodeIsPrimary)
		}
	}
	if err := nodeSoftware(before, after); err != nil {
		return err
	}
	fixed := *before
	fixed.Status = after.Status
	fixed.Operator.Name = after.Operator.Name
	if accepted {
		fixed.Operator.EnrolledTime = after.Operator.EnrolledTime
	}
	if accepted || NodeIsMember(before) {
		fixed.Software, fixed.Profile = after.Software, after.Profile
	}
	if !same(&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &fixed}}, written) {
		return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_FIELDS_FIXED, ErrFixed)
	}
	return nil
}

package laws

import (
	"bytes"
	"errors"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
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
		if !create && (v.Space.ID == internaldeploy.SpaceID || v.Space.ID == DefaultSpaceID) {
			return ErrSpaceInvalid
		}
	case v.VaultDirectory != nil:
		if update && after.Value.VaultDirectory.SpaceID != before.Value.VaultDirectory.SpaceID {
			return ErrValueSpaceMoveUnsupported
		}
	case v.AssetDirectory != nil:
		if update && after.Value.AssetDirectory.SpaceID != before.Value.AssetDirectory.SpaceID {
			return ErrAssetSpaceMoveUnsupported
		}
	case v.AuthzGrant != nil:
		return authz.ValidateGrantChange(grantOf(before), grantOf(after))
	case v.AuthzGrantTemplate != nil:
		return authz.ValidateTemplateChange(templateOf(before), templateOf(after))
	case v.NodeAccessPolicy != nil:
		return nodeAccessPolicyChange(before, after)
	case v.Deployment != nil:
		if update {
			return deployrules.CheckChange(&apigen.DeploymentRecord{Deployment: *before.Value.Deployment}, &apigen.DeploymentRecord{Deployment: *after.Value.Deployment})
		}
	case v.PlainValue != nil:
		if update && after.Value.PlainValue.SpaceID != before.Value.PlainValue.SpaceID {
			return ErrValueSpaceMoveUnsupported
		}
	case v.Asset != nil:
		if !update {
			return nil
		}
		if after.Value.Asset.SpaceID != before.Value.Asset.SpaceID {
			return ErrAssetSpaceMoveUnsupported
		}
		content := *before.Value.Asset
		content.Fs = after.Value.Asset.Fs
		if !same(&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Asset: &content}}, after) {
			return ErrFixed
		}
	case v.SystemConfig != nil:
		if update && !bytes.Equal(before.Value.SystemConfig.NetworkUlaPrefix, after.Value.SystemConfig.NetworkUlaPrefix) {
			return ErrFixed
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
			return NodeAccessPolicyBuiltinErr
		}
	case after == nil:
		if before.Value.NodeAccessPolicy.Builtin != none {
			return NodeAccessPolicyBuiltinErr
		}
	default:
		was, is := before.Value.NodeAccessPolicy, after.Value.NodeAccessPolicy
		if was.Builtin == none && is.Builtin == none {
			return nil
		}
		if !nodeaccess.SameDefinition(*was, *is) {
			return NodeAccessPolicyBuiltinErr
		}
		if is.Disabled && is.Builtin == apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_SYSTEM {
			return NodeAccessPolicyAlwaysEnabledErr
		}
	}
	return nil
}

// A node is made by an enrolment and written by the node and the primary. A
// write of a user changes its name, and moves a member between normal and
// draining. Every other field is fixed for it.
func nodeChange(before *apigen.Node, written *apigen.CoreEntity) error {
	normal, draining := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING
	after := written.Value.Node
	fixed := *before
	fixed.Status = after.Status
	fixed.Operator.Name = after.Operator.Name
	if !same(&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &fixed}}, written) {
		return ErrFixed
	}
	if after.Status == before.Status {
		return nil
	}
	if !NodeIsMember(before) || after.Status != normal && after.Status != draining {
		return ErrNodeNotMember
	}
	if NodeIsPrimary(before) {
		return ErrNodeIsPrimary
	}
	return nil
}

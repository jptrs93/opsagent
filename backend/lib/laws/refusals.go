package laws

import (
	"errors"
	"slices"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// The refusals of the rules of a secret, a plain value and a vault
// directory.
var (
	ErrValueNotFound             = errors.New("value not found")
	ErrValueAlreadyExists        = errors.New("value key already exists")
	ErrValueNameInvalid          = errors.New("value key is not a valid file name")
	ErrVaultDirectoryNotFound    = errors.New("vault directory not found")
	ErrVaultDirectoryNotEmpty    = errors.New("vault directory is not empty")
	ErrVaultDirectoryCycle       = errors.New("vault directory cannot be moved inside itself")
	ErrValueSpaceMoveUnsupported = errors.New("moving between spaces is not supported")
)

// ValidValueName reports whether name is the key of a value or the name of
// a directory: one path element.
func ValidValueName(name string) bool {
	if name == "" || name == "." || name == ".." || len(name) > 255 {
		return false
	}
	return !strings.ContainsAny(name, "/\\\x00")
}

// The refusals of the rules of an asset and an asset directory.
var (
	ErrAssetNotFound             = errors.New("asset not found")
	ErrAssetAlreadyExists        = errors.New("asset already exists")
	ErrAssetKeyInvalid           = errors.New("asset key is not a valid file name")
	ErrAssetDirectoryNotFound    = errors.New("asset directory not found")
	ErrAssetDirectoryNotEmpty    = errors.New("asset directory is not empty")
	ErrAssetDirectoryCycle       = errors.New("asset directory cannot be moved inside itself")
	ErrAssetSpaceMoveUnsupported = errors.New("moving between spaces is not supported")
	ErrAssetContentMissing       = errors.New("asset content is not in the store")
)

// ValidAssetKey reports whether key is the key of an asset or the name of
// an asset directory: one path element.
func ValidAssetKey(key string) bool { return ValidValueName(key) }

// The refusals of the rules of a secret.
var (
	ErrSecretNotFound     = errors.New("secret not found")
	ErrSecretReservedName = errors.New("secret name is reserved for internal use")
)

// SystemSpaceID is the space of the cluster admin, which holds the secrets
// of the primary and no deployment.
const SystemSpaceID uint64 = 0

// InternalSecretPrefix is reserved in the system space for the secrets the
// primary writes.
const InternalSecretPrefix = "internal."

// AcmeCertificateSecretName names the internal secret that holds the
// certificate of a hostname and the key of its leaf.
func AcmeCertificateSecretName(hostname string) string {
	return InternalSecretPrefix + "acme.cert." + hostname
}

// SecretIsInternal reports whether a secret is one of the primary's own: a
// secret of the system space whose name is under the reserved prefix. No
// user writes or reveals one. Every other secret of that space is a cluster
// admin's.
func SecretIsInternal(spaceID uint64, name string) bool {
	return spaceID == SystemSpaceID && strings.HasPrefix(name, InternalSecretPrefix)
}

// The refusals of the rules of a node.
var (
	ErrDuplicateNodeName = errors.New("node name already exists")
	ErrUserNameTaken     = errors.New("username already in use")
	// ErrNodeInviteForm refuses the create of a node invite that is not in
	// the form of a new invite.
	ErrNodeInviteForm = errors.New("the node invite is not a new invite with a key and a limit of 1 to 1000 uses")
	// ErrAgentSessionInviteForm refuses the create of an agent session
	// invite that is not in the form of a new invite.
	ErrAgentSessionInviteForm = errors.New("the agent session invite is not a new invite with a key, a limit of 1 to 1000 uses and an expiry within a year")
	ErrNodeNotMember          = errors.New("node is not a cluster member")
	ErrNodeIsPrimary          = errors.New("the primary node cannot be drained or evicted")
	// ErrNodeEnrolledTime refuses an accept that states no time of the
	// enrolment.
	ErrNodeEnrolledTime = errors.New("an accept states the time the node was enrolled")
	// The refusals of rule 11, the software of a node.
	ErrNodeSoftwareMissing   = errors.New("a member states the software it runs")
	ErrNodeSoftwareNotMember = errors.New("a node that is not a member states no software")
	ErrNodeSoftwareHash      = errors.New("a release of another version than the node runs states the hash of its binary")
)

// NodeStatusIsMember reports whether a node of the status is a member of
// the cluster.
func NodeStatusIsMember(status apigen.NodeLifecycleStatus) bool {
	switch status {
	case apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_UNHEALTHY,
		apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_MISSING:
		return true
	}
	return false
}

// NodeIsMember reports whether the node is a member of the cluster.
func NodeIsMember(node *apigen.Node) bool { return NodeStatusIsMember(node.Status) }

// NodeIsPrimary reports whether the node is the primary.
func NodeIsPrimary(node *apigen.Node) bool {
	return slices.Contains(node.Operator.Roles, apigen.NodeRole_NODE_ROLE_PRIMARY)
}

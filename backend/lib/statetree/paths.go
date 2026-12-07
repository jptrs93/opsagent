// Package statetree holds the core and reported state trees of a
// cluster and what a viewer takes of them, described in
// docs/engineering/api.md.
package statetree

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

type Path = projection.Path

const (
	Core     = apigen.StateTree_STATE_TREE_CORE
	Reported = apigen.StateTree_STATE_TREE_REPORTED
)

var Trees = []apigen.StateTree{Core, Reported}

const (
	coreCluster = uint64(apigen.CoreTreeTag_CORE_TREE_TAG_CLUSTER)
	coreSpaces  = uint64(apigen.CoreTreeTag_CORE_TREE_TAG_SPACES)
	coreUsers   = uint64(apigen.CoreTreeTag_CORE_TREE_TAG_USERS)

	clusterSystemConfig        = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_SYSTEM_CONFIG)
	clusterNodes               = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_NODES)
	clusterNetworkPolicies     = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_NETWORK_POLICIES)
	clusterSpaceDomainPolicies = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_SPACE_DOMAIN_POLICIES)
	clusterNodeAccessPolicies  = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_NODE_ACCESS_POLICIES)
	clusterGrantTemplates      = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_GRANT_TEMPLATES)
	clusterGrants              = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_GRANTS)
	clusterNixStoreResets      = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_NIX_STORE_RESETS)
	clusterKeyslots            = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_KEYSLOTS)
	clusterRootKeys            = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_ROOT_KEYS)
	clusterAcme                = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_ACME)
	clusterUserInvites         = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_USER_INVITES)
	clusterUserRecoveries      = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_USER_RECOVERIES)
	clusterNodeInvites         = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_NODE_INVITES)
	clusterNodeProfiles        = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_NODE_PROFILES)
	clusterServiceAccounts     = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_SERVICE_ACCOUNTS)
	clusterInstanceSessions    = uint64(apigen.CoreClusterTag_CORE_CLUSTER_TAG_INSTANCE_SESSIONS)

	spaceSpace            = uint64(apigen.CoreSpaceTag_CORE_SPACE_TAG_SPACE)
	spaceDeployments      = uint64(apigen.CoreSpaceTag_CORE_SPACE_TAG_DEPLOYMENTS)
	spaceSecrets          = uint64(apigen.CoreSpaceTag_CORE_SPACE_TAG_SECRETS)
	spacePlainValues      = uint64(apigen.CoreSpaceTag_CORE_SPACE_TAG_PLAIN_VALUES)
	spaceVaultDirectories = uint64(apigen.CoreSpaceTag_CORE_SPACE_TAG_VAULT_DIRECTORIES)
	spaceAssets           = uint64(apigen.CoreSpaceTag_CORE_SPACE_TAG_ASSETS)
	spaceAssetDirectories = uint64(apigen.CoreSpaceTag_CORE_SPACE_TAG_ASSET_DIRECTORIES)

	deploymentID                  = uint64(apigen.CoreDeploymentTag_CORE_DEPLOYMENT_TAG_ID)
	deploymentVersionsDescriptor  = uint64(apigen.CoreDeploymentTag_CORE_DEPLOYMENT_TAG_VERSIONS_DESCRIPTOR)
	deploymentVersions            = uint64(apigen.CoreDeploymentTag_CORE_DEPLOYMENT_TAG_VERSIONS)
	deploymentInstances           = uint64(apigen.CoreDeploymentTag_CORE_DEPLOYMENT_TAG_INSTANCES)
	deploymentInstancesDescriptor = uint64(apigen.CoreDeploymentTag_CORE_DEPLOYMENT_TAG_INSTANCES_DESCRIPTOR)

	valueID       = uint64(apigen.CoreValueTag_CORE_VALUE_TAG_ID)
	valueVersions = uint64(apigen.CoreValueTag_CORE_VALUE_TAG_VERSIONS)

	acmeHostname = uint64(apigen.CoreAcmeTag_CORE_ACME_TAG_HOSTNAME)
	acmeAttempts = uint64(apigen.CoreAcmeTag_CORE_ACME_TAG_ATTEMPTS)

	reportedSpaces                 = uint64(apigen.ReportedTreeTag_REPORTED_TREE_TAG_SPACES)
	reportedNodeObservedStatuses   = uint64(apigen.ReportedTreeTag_REPORTED_TREE_TAG_NODE_OBSERVED_STATUSES)
	reportedNodeReportedStatuses   = uint64(apigen.ReportedTreeTag_REPORTED_TREE_TAG_NODE_REPORTED_STATUSES)
	reportedLogChunks              = uint64(apigen.ReportedTreeTag_REPORTED_TREE_TAG_LOG_CHUNKS)
	reportedDeploymentMetricsChunk = uint64(apigen.ReportedTreeTag_REPORTED_TREE_TAG_DEPLOYMENT_METRICS_CHUNKS)
	reportedNodeMetricsChunks      = uint64(apigen.ReportedTreeTag_REPORTED_TREE_TAG_NODE_METRICS_CHUNKS)

	reportedSpaceID          = uint64(apigen.ReportedSpaceTag_REPORTED_SPACE_TAG_SPACE_ID)
	reportedSpaceDeployments = uint64(apigen.ReportedSpaceTag_REPORTED_SPACE_TAG_DEPLOYMENTS)

	reportedDeploymentID       = uint64(apigen.ReportedDeploymentTag_REPORTED_DEPLOYMENT_TAG_DEPLOYMENT_ID)
	reportedDeploymentStatuses = uint64(apigen.ReportedDeploymentTag_REPORTED_DEPLOYMENT_TAG_INSTANCE_STATUSES)

	statusID                 = uint64(apigen.ReportedStatusTag_REPORTED_STATUS_TAG_ID)
	statusVersionsDescriptor = uint64(apigen.ReportedStatusTag_REPORTED_STATUS_TAG_VERSIONS_DESCRIPTOR)
	statusVersions           = uint64(apigen.ReportedStatusTag_REPORTED_STATUS_TAG_VERSIONS)

	coreSessions = uint64(apigen.CoreTreeTag_CORE_TREE_TAG_SESSIONS)

	coreCounts     = uint64(apigen.CoreTreeTag_CORE_TREE_TAG_COUNTS)
	reportedCounts = uint64(apigen.ReportedTreeTag_REPORTED_TREE_TAG_COUNTS)

	sessionUserID        = uint64(apigen.CoreSessionsTag_CORE_SESSIONS_TAG_USER_ID)
	sessionAgentSessions = uint64(apigen.CoreSessionsTag_CORE_SESSIONS_TAG_AGENT_SESSIONS)
	sessionUserSessions  = uint64(apigen.CoreSessionsTag_CORE_SESSIONS_TAG_USER_SESSIONS)
	sessionAgentInvites  = uint64(apigen.CoreSessionsTag_CORE_SESSIONS_TAG_AGENT_SESSION_INVITES)
)

// Ref is a path of one tree: a leaf, an element or a list.
type Ref struct {
	Tree apigen.StateTree
	Path Path
}

func at(tree apigen.StateTree, keys ...uint64) Ref { return Ref{Tree: tree, Path: keys} }

func (r Ref) Then(keys ...uint64) Ref {
	p := make(Path, 0, len(r.Path)+len(keys))
	return Ref{Tree: r.Tree, Path: append(append(p, r.Path...), keys...)}
}

func (r Ref) key() string { return string([]byte{byte(r.Tree)}) + r.Path.Key() }

func refOf(key string) Ref {
	return Ref{Tree: apigen.StateTree(key[0]), Path: projection.PathOf(key[1:])}
}

func compareRefs(a, b Ref) int {
	if a.Tree != b.Tree {
		return int(a.Tree) - int(b.Tree)
	}
	return projection.ComparePaths(a.Path, b.Path)
}

func SystemConfig() Ref               { return at(Core, coreCluster, clusterSystemConfig) }
func Nodes() Ref                      { return at(Core, coreCluster, clusterNodes) }
func Node(id uint64) Ref              { return Nodes().Then(id) }
func NetworkPolicies() Ref            { return at(Core, coreCluster, clusterNetworkPolicies) }
func NetworkPolicy(id uint64) Ref     { return NetworkPolicies().Then(id) }
func SpaceDomainPolicies() Ref        { return at(Core, coreCluster, clusterSpaceDomainPolicies) }
func SpaceDomainPolicy(id uint64) Ref { return SpaceDomainPolicies().Then(id) }
func NodeAccessPolicies() Ref         { return at(Core, coreCluster, clusterNodeAccessPolicies) }
func NodeAccessPolicy(id uint64) Ref  { return NodeAccessPolicies().Then(id) }
func GrantTemplates() Ref             { return at(Core, coreCluster, clusterGrantTemplates) }
func GrantTemplate(id uint64) Ref     { return GrantTemplates().Then(id) }
func Grants() Ref                     { return at(Core, coreCluster, clusterGrants) }
func Grant(id uint64) Ref             { return Grants().Then(id) }
func NixStoreResets() Ref             { return at(Core, coreCluster, clusterNixStoreResets) }
func NixStoreReset(id uint64) Ref     { return NixStoreResets().Then(id) }
func Keyslots() Ref                   { return at(Core, coreCluster, clusterKeyslots) }
func Keyslot(id uint64) Ref           { return Keyslots().Then(id) }
func RootKeys() Ref                   { return at(Core, coreCluster, clusterRootKeys) }
func RootKey(id uint64) Ref           { return RootKeys().Then(id) }
func UserInvites() Ref                { return at(Core, coreCluster, clusterUserInvites) }
func UserInvite(id uint64) Ref        { return UserInvites().Then(id) }
func UserRecoveries() Ref             { return at(Core, coreCluster, clusterUserRecoveries) }
func UserRecovery(id uint64) Ref      { return UserRecoveries().Then(id) }
func NodeInvites() Ref                { return at(Core, coreCluster, clusterNodeInvites) }
func NodeInvite(id uint64) Ref        { return NodeInvites().Then(id) }
func NodeProfiles() Ref               { return at(Core, coreCluster, clusterNodeProfiles) }
func NodeProfile(id uint64) Ref       { return NodeProfiles().Then(id) }
func ServiceAccounts() Ref            { return at(Core, coreCluster, clusterServiceAccounts) }
func ServiceAccount(id uint64) Ref    { return ServiceAccounts().Then(id) }
func InstanceSessions() Ref           { return at(Core, coreCluster, clusterInstanceSessions) }
func InstanceSession(id uint64) Ref   { return InstanceSessions().Then(id) }

// AcmeGroupKey is the path element of a hostname: the first 53 bits of the
// SHA-256 of the name. A browser reads a path element as a number, and its
// decoder refuses one above 2^53, so the 64-bit key of the node projection
// tree cannot be used here.
func AcmeGroupKey(hostname string) uint64 {
	return projection.AcmeHostnameKey(hostname) >> 11
}

// AcmeGroup is the element of one hostname.
func AcmeGroup(hostname string) Ref {
	return at(Core, coreCluster, clusterAcme, AcmeGroupKey(hostname))
}
func AcmeHostname(hostname string) Ref { return AcmeGroup(hostname).Then(acmeHostname) }
func AcmeAttempts(hostname string) Ref { return AcmeGroup(hostname).Then(acmeAttempts) }
func AcmeAttempt(hostname string, id uint64) Ref {
	return AcmeAttempts(hostname).Then(id)
}

func Spaces() Ref                   { return at(Core, coreSpaces) }
func SpaceElement(space uint64) Ref { return at(Core, coreSpaces, space) }

// SpaceOf is the space a path of the core tree is under.
func SpaceOf(r Ref) (uint64, bool) {
	if r.Tree != Core || len(r.Path) < 2 || r.Path[0] != coreSpaces {
		return 0, false
	}
	return r.Path[1], true
}
func Space(space uint64) Ref       { return SpaceElement(space).Then(spaceSpace) }
func Deployments(space uint64) Ref { return SpaceElement(space).Then(spaceDeployments) }
func Deployment(space, id uint64) Ref {
	return Deployments(space).Then(id)
}
func DeploymentID(space, id uint64) Ref { return Deployment(space, id).Then(deploymentID) }

// DeploymentVersionsDescriptor is the descriptor of every version of a
// deployment, of which the tree holds those of the view state.
func DeploymentVersionsDescriptor(space, id uint64) Ref {
	return Deployment(space, id).Then(deploymentVersionsDescriptor)
}

// DeploymentInstancesDescriptor is the descriptor of every instance a
// deployment had, of which the tree holds those of the view state.
func DeploymentInstancesDescriptor(space, id uint64) Ref {
	return Deployment(space, id).Then(deploymentInstancesDescriptor)
}
func DeploymentVersions(space, id uint64) Ref {
	return Deployment(space, id).Then(deploymentVersions)
}
func DeploymentVersion(space, id uint64, version uint32) Ref {
	return DeploymentVersions(space, id).Then(uint64(version))
}
func Instance(space, deployment, id uint64) Ref {
	return Deployment(space, deployment).Then(deploymentInstances, id)
}

// ValueKind is one of the three versioned values of a space.
type ValueKind uint64

const (
	Secrets     = ValueKind(spaceSecrets)
	PlainValues = ValueKind(spacePlainValues)
	Assets      = ValueKind(spaceAssets)
)

func Values(kind ValueKind, space uint64) Ref { return SpaceElement(space).Then(uint64(kind)) }
func Value(kind ValueKind, space, id uint64) Ref {
	return Values(kind, space).Then(id)
}
func ValueID(kind ValueKind, space, id uint64) Ref { return Value(kind, space, id).Then(valueID) }
func ValueVersions(kind ValueKind, space, id uint64) Ref {
	return Value(kind, space, id).Then(valueVersions)
}
func ValueVersion(kind ValueKind, space, id uint64, version uint32) Ref {
	return ValueVersions(kind, space, id).Then(uint64(version))
}

// VersionOfValue is one version of a value, from the element of the value.
func VersionOfValue(element Ref, version uint32) Ref {
	return element.Then(valueVersions, uint64(version))
}

func VaultDirectories(space uint64) Ref { return SpaceElement(space).Then(spaceVaultDirectories) }
func VaultDirectory(space, id uint64) Ref {
	return VaultDirectories(space).Then(id)
}
func AssetDirectories(space uint64) Ref { return SpaceElement(space).Then(spaceAssetDirectories) }
func AssetDirectory(space, id uint64) Ref {
	return AssetDirectories(space).Then(id)
}

func Users() Ref         { return at(Core, coreUsers) }
func User(id uint64) Ref { return Users().Then(id) }

func ReportedSpace(space uint64) Ref   { return at(Reported, reportedSpaces, space) }
func ReportedSpaceID(space uint64) Ref { return ReportedSpace(space).Then(reportedSpaceID) }
func ReportedDeployments(space uint64) Ref {
	return ReportedSpace(space).Then(reportedSpaceDeployments)
}
func ReportedDeployment(space, id uint64) Ref {
	return ReportedDeployments(space).Then(id)
}
func ReportedDeploymentID(space, id uint64) Ref {
	return ReportedDeployment(space, id).Then(reportedDeploymentID)
}
func InstanceStatuses(space, deployment uint64) Ref {
	return ReportedDeployment(space, deployment).Then(reportedDeploymentStatuses)
}

// InstanceStatus is the element of the statuses of an instance: its id, the
// descriptor of its versions and the versions of the view state.
func InstanceStatus(space, deployment, id uint64) Ref {
	return InstanceStatuses(space, deployment).Then(id)
}

// StatusID is the leaf that states the instance or the node of an element
// of statuses.
func StatusID(element Ref) Ref { return element.Then(statusID) }

// StatusVersionsDescriptor is the descriptor of every status the instance
// or the node of an element had.
func StatusVersionsDescriptor(element Ref) Ref { return element.Then(statusVersionsDescriptor) }

// StatusVersion is one status of an element: a version of them.
func StatusVersion(element Ref, version uint32) Ref {
	return element.Then(statusVersions, uint64(version))
}

func NodeObservedStatuses() Ref { return at(Reported, reportedNodeObservedStatuses) }

// NodeObservedStatus is the element of the statuses the primary observed of
// a node.
func NodeObservedStatus(id uint64) Ref { return NodeObservedStatuses().Then(id) }

func NodeReportedStatuses() Ref { return at(Reported, reportedNodeReportedStatuses) }

// NodeReportedStatus is the element of the statuses a node stated of its
// reconciliation.
func NodeReportedStatus(id uint64) Ref { return NodeReportedStatuses().Then(id) }

func LogChunk(id uint64) Ref               { return at(Reported, reportedLogChunks, id) }
func DeploymentMetricsChunk(id uint64) Ref { return at(Reported, reportedDeploymentMetricsChunk, id) }
func NodeMetricsChunk(id uint64) Ref       { return at(Reported, reportedNodeMetricsChunks, id) }

// AllCounts is the count leaves of a tree: one for each entity type of its
// stream.
func AllCounts(tree apigen.StateTree) Ref {
	if tree == Reported {
		return at(Reported, reportedCounts)
	}
	return at(Core, coreCounts)
}

// Counts is the count leaf of an entity type.
func Counts(tree apigen.StateTree, typ apigen.CoreEntityType) Ref {
	return AllCounts(tree).Then(uint64(typ))
}

func SessionUser(user uint64) Ref   { return at(Core, coreSessions, user) }
func SessionUserID(user uint64) Ref { return SessionUser(user).Then(sessionUserID) }
func AgentSessions(user uint64) Ref { return SessionUser(user).Then(sessionAgentSessions) }
func AgentSession(user, id uint64) Ref {
	return AgentSessions(user).Then(id)
}
func UserSessions(user uint64) Ref { return SessionUser(user).Then(sessionUserSessions) }
func UserSession(user, id uint64) Ref {
	return UserSessions(user).Then(id)
}
func AgentSessionInvites(user uint64) Ref { return SessionUser(user).Then(sessionAgentInvites) }
func AgentSessionInvite(user, id uint64) Ref {
	return AgentSessionInvites(user).Then(id)
}

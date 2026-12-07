package apigen

import "encoding/json"

// EncodeUnchecked encodes a leaf without validating the entity in it. A
// tree holds what the tables hold, and an entity is validated where it is
// written.
func (m *StateLeaf) EncodeUnchecked() []byte { return m.encodeUnchecked() }

// EncodeUnchecked encodes an entity of history without validating it: a
// release before this one wrote bodies its validation would refuse.
func (m *CoreEntity) EncodeUnchecked() []byte { return m.encodeUnchecked() }

// EncodeUnchecked encodes the settings of history without validating them.
func (m *SystemConfig) EncodeUnchecked() []byte { return m.encodeUnchecked() }

// EncodeUnchecked encodes the leaf of a node's own entity in its projection
// without validating the node, as a leaf of a state tree.
func (m *NodeEntityLeaf) EncodeUnchecked() []byte { return m.encodeUnchecked() }

type stateChangeJSON struct {
	Path       []uint64             `json:"path"`
	EntityType CoreEntityType       `json:"entity_type,omitempty"`
	EntityID   uint64               `json:"entity_id,omitempty"`
	Version    uint32               `json:"version,omitempty"`
	Removed    bool                 `json:"removed,omitempty"`
	Leaf       *StateLeafValueOneof `json:"leaf,omitempty"`
}

// stateFrameJSON states each change of a frame as the entity it names and
// the entity its leaf holds, where the binary form carries a path and an
// encoded leaf.
func stateFrameJSON(tree StateTree, changes []StateChange) ([]byte, error) {
	out := make([]stateChangeJSON, len(changes))
	for i := range changes {
		c := &changes[i]
		place := PlaceOf(tree, c.Path)
		out[i] = stateChangeJSON{Path: c.Path, EntityType: place.EntityType, EntityID: place.EntityID, Version: place.Version, Removed: c.Removed}
		if !c.Removed {
			leaf, err := DecodeStateLeaf(c.Leaf)
			if err != nil {
				return nil, err
			}
			out[i].Leaf = &leaf.Value
		}
	}
	return json.Marshal(struct {
		Changes []stateChangeJSON `json:"changes"`
	}{out})
}

func (f CoreFrame) MarshalJSON() ([]byte, error) {
	return stateFrameJSON(StateTree_STATE_TREE_CORE, f.Changes)
}

func (f ReportedFrame) MarshalJSON() ([]byte, error) {
	return stateFrameJSON(StateTree_STATE_TREE_REPORTED, f.Changes)
}

// StatePlaceKind is what a path of a state tree is.
type StatePlaceKind int

const (
	// A list or a group, which is not one entity.
	StatePlaceBranch StatePlaceKind = iota
	// Every leaf of one deployment, of one secret, plain value or asset, or
	// of the statuses of one instance or one node.
	StatePlaceElement
	// The leaf of an entity, or of one version of it. A status is a version
	// of the statuses of its instance or its node.
	StatePlaceEntity
	// A leaf that states the key of its element, the descriptor of a list, or
	// the count of an entity type.
	StatePlaceKey
)

// StatePlace is the entity a path of a state tree names. A path decides it
// alone, so a removed path names what was removed.
type StatePlace struct {
	Kind       StatePlaceKind
	EntityType CoreEntityType
	EntityID   uint64
	Version    uint32
}

var statePlaceCluster = map[uint64]CoreEntityType{
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_NODES):                 CoreEntityType_CORE_ENTITY_NODE,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_NETWORK_POLICIES):      CoreEntityType_CORE_ENTITY_NETWORK_POLICY,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_SPACE_DOMAIN_POLICIES): CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_NODE_ACCESS_POLICIES):  CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_GRANT_TEMPLATES):       CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_GRANTS):                CoreEntityType_CORE_ENTITY_AUTHZ_GRANT,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_NIX_STORE_RESETS):      CoreEntityType_CORE_ENTITY_NIX_STORE_RESET,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_KEYSLOTS):              CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_ROOT_KEYS):             CoreEntityType_CORE_ENTITY_ROOT_KEY,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_USER_INVITES):          CoreEntityType_CORE_ENTITY_USER_INVITE,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_USER_RECOVERIES):       CoreEntityType_CORE_ENTITY_USER_RECOVERY,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_NODE_INVITES):          CoreEntityType_CORE_ENTITY_NODE_INVITE,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_NODE_PROFILES):         CoreEntityType_CORE_ENTITY_NODE_PROFILE,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_SERVICE_ACCOUNTS):      CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT,
	uint64(CoreClusterTag_CORE_CLUSTER_TAG_INSTANCE_SESSIONS):     CoreEntityType_CORE_ENTITY_INSTANCE_SESSION,
}

var statePlaceValues = map[uint64]CoreEntityType{
	uint64(CoreSpaceTag_CORE_SPACE_TAG_SECRETS):      CoreEntityType_CORE_ENTITY_SECRET,
	uint64(CoreSpaceTag_CORE_SPACE_TAG_PLAIN_VALUES): CoreEntityType_CORE_ENTITY_PLAIN_VALUE,
	uint64(CoreSpaceTag_CORE_SPACE_TAG_ASSETS):       CoreEntityType_CORE_ENTITY_ASSET,
}

var statePlaceDirectories = map[uint64]CoreEntityType{
	uint64(CoreSpaceTag_CORE_SPACE_TAG_VAULT_DIRECTORIES): CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY,
	uint64(CoreSpaceTag_CORE_SPACE_TAG_ASSET_DIRECTORIES): CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY,
}

var statePlaceReported = map[uint64]CoreEntityType{
	uint64(ReportedTreeTag_REPORTED_TREE_TAG_LOG_CHUNKS):                CoreEntityType_CORE_ENTITY_LOG_CHUNK,
	uint64(ReportedTreeTag_REPORTED_TREE_TAG_DEPLOYMENT_METRICS_CHUNKS): CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK,
	uint64(ReportedTreeTag_REPORTED_TREE_TAG_NODE_METRICS_CHUNKS):       CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK,
}

func statePlaceEntity(t CoreEntityType, id uint64) StatePlace {
	return StatePlace{Kind: StatePlaceEntity, EntityType: t, EntityID: id}
}

func statePlaceCore(p []uint64) StatePlace {
	switch p[0] {
	case uint64(CoreTreeTag_CORE_TREE_TAG_CLUSTER):
		switch {
		case len(p) == 2 && p[1] == uint64(CoreClusterTag_CORE_CLUSTER_TAG_SYSTEM_CONFIG):
			return statePlaceEntity(CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, 1)
		case len(p) == 3:
			if t, ok := statePlaceCluster[p[1]]; ok {
				return statePlaceEntity(t, p[2])
			}
		case len(p) == 4 && p[1] == uint64(CoreClusterTag_CORE_CLUSTER_TAG_ACME) && p[3] == uint64(CoreAcmeTag_CORE_ACME_TAG_HOSTNAME):
			return StatePlace{Kind: StatePlaceKey}
		case len(p) == 5 && p[1] == uint64(CoreClusterTag_CORE_CLUSTER_TAG_ACME) && p[3] == uint64(CoreAcmeTag_CORE_ACME_TAG_ATTEMPTS):
			return statePlaceEntity(CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, p[4])
		}
	case uint64(CoreTreeTag_CORE_TREE_TAG_COUNTS):
		if len(p) == 2 {
			return StatePlace{Kind: StatePlaceKey, EntityType: CoreEntityType(p[1])}
		}
	case uint64(CoreTreeTag_CORE_TREE_TAG_USERS):
		if len(p) == 2 {
			return statePlaceEntity(CoreEntityType_CORE_ENTITY_USER, p[1])
		}
	case uint64(CoreTreeTag_CORE_TREE_TAG_SESSIONS):
		switch {
		case len(p) == 3 && p[2] == uint64(CoreSessionsTag_CORE_SESSIONS_TAG_USER_ID):
			return StatePlace{Kind: StatePlaceKey}
		case len(p) == 4 && p[2] == uint64(CoreSessionsTag_CORE_SESSIONS_TAG_AGENT_SESSIONS):
			return statePlaceEntity(CoreEntityType_CORE_ENTITY_AGENT_SESSION, p[3])
		case len(p) == 4 && p[2] == uint64(CoreSessionsTag_CORE_SESSIONS_TAG_USER_SESSIONS):
			return statePlaceEntity(CoreEntityType_CORE_ENTITY_USER_SESSION, p[3])
		case len(p) == 4 && p[2] == uint64(CoreSessionsTag_CORE_SESSIONS_TAG_AGENT_SESSION_INVITES):
			return statePlaceEntity(CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE, p[3])
		}
	case uint64(CoreTreeTag_CORE_TREE_TAG_SPACES):
		if len(p) < 3 {
			break
		}
		if len(p) == 3 && p[2] == uint64(CoreSpaceTag_CORE_SPACE_TAG_SPACE) {
			return statePlaceEntity(CoreEntityType_CORE_ENTITY_SPACE, p[1])
		}
		if t, ok := statePlaceDirectories[p[2]]; ok && len(p) == 4 {
			return statePlaceEntity(t, p[3])
		}
		if p[2] == uint64(CoreSpaceTag_CORE_SPACE_TAG_DEPLOYMENTS) && len(p) >= 4 {
			t := CoreEntityType_CORE_ENTITY_DEPLOYMENT
			switch {
			case len(p) == 4:
				return StatePlace{Kind: StatePlaceElement, EntityType: t, EntityID: p[3]}
			case len(p) == 5 && (p[4] == uint64(CoreDeploymentTag_CORE_DEPLOYMENT_TAG_ID) || p[4] == uint64(CoreDeploymentTag_CORE_DEPLOYMENT_TAG_VERSIONS_DESCRIPTOR) || p[4] == uint64(CoreDeploymentTag_CORE_DEPLOYMENT_TAG_INSTANCES_DESCRIPTOR)):
				return StatePlace{Kind: StatePlaceKey, EntityType: t, EntityID: p[3]}
			case len(p) == 6 && p[4] == uint64(CoreDeploymentTag_CORE_DEPLOYMENT_TAG_VERSIONS):
				return StatePlace{Kind: StatePlaceEntity, EntityType: t, EntityID: p[3], Version: uint32(p[5])}
			case len(p) == 6 && p[4] == uint64(CoreDeploymentTag_CORE_DEPLOYMENT_TAG_INSTANCES):
				return statePlaceEntity(CoreEntityType_CORE_ENTITY_INSTANCE, p[5])
			}
		}
		if t, ok := statePlaceValues[p[2]]; ok && len(p) >= 4 {
			switch {
			case len(p) == 4:
				return StatePlace{Kind: StatePlaceElement, EntityType: t, EntityID: p[3]}
			case len(p) == 5 && p[4] == uint64(CoreValueTag_CORE_VALUE_TAG_ID):
				return StatePlace{Kind: StatePlaceKey, EntityType: t, EntityID: p[3]}
			case len(p) == 6 && p[4] == uint64(CoreValueTag_CORE_VALUE_TAG_VERSIONS):
				return StatePlace{Kind: StatePlaceEntity, EntityType: t, EntityID: p[3], Version: uint32(p[5])}
			}
		}
	}
	return StatePlace{}
}

// statePlaceStatuses is a path at or under the element of the statuses of an
// instance or a node, where p starts at the id of the element.
func statePlaceStatuses(t CoreEntityType, p []uint64) StatePlace {
	switch {
	case len(p) == 1:
		return StatePlace{Kind: StatePlaceElement, EntityType: t, EntityID: p[0]}
	case len(p) == 2 && (p[1] == uint64(ReportedStatusTag_REPORTED_STATUS_TAG_ID) || p[1] == uint64(ReportedStatusTag_REPORTED_STATUS_TAG_VERSIONS_DESCRIPTOR)):
		return StatePlace{Kind: StatePlaceKey, EntityType: t, EntityID: p[0]}
	case len(p) == 3 && p[1] == uint64(ReportedStatusTag_REPORTED_STATUS_TAG_VERSIONS):
		return StatePlace{Kind: StatePlaceEntity, EntityType: t, EntityID: p[0], Version: uint32(p[2])}
	}
	return StatePlace{}
}

func statePlaceReportedTree(p []uint64) StatePlace {
	if p[0] == uint64(ReportedTreeTag_REPORTED_TREE_TAG_COUNTS) && len(p) == 2 {
		return StatePlace{Kind: StatePlaceKey, EntityType: CoreEntityType(p[1])}
	}
	if p[0] == uint64(ReportedTreeTag_REPORTED_TREE_TAG_NODE_OBSERVED_STATUSES) && len(p) >= 2 {
		return statePlaceStatuses(CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, p[1:])
	}
	if p[0] == uint64(ReportedTreeTag_REPORTED_TREE_TAG_NODE_REPORTED_STATUSES) && len(p) >= 2 {
		return statePlaceStatuses(CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS, p[1:])
	}
	if t, ok := statePlaceReported[p[0]]; ok {
		if len(p) == 2 {
			return statePlaceEntity(t, p[1])
		}
		return StatePlace{}
	}
	if p[0] != uint64(ReportedTreeTag_REPORTED_TREE_TAG_SPACES) {
		return StatePlace{}
	}
	switch {
	case len(p) == 3 && p[2] == uint64(ReportedSpaceTag_REPORTED_SPACE_TAG_SPACE_ID):
		return StatePlace{Kind: StatePlaceKey}
	case len(p) == 5 && p[2] == uint64(ReportedSpaceTag_REPORTED_SPACE_TAG_DEPLOYMENTS) && p[4] == uint64(ReportedDeploymentTag_REPORTED_DEPLOYMENT_TAG_DEPLOYMENT_ID):
		return StatePlace{Kind: StatePlaceKey}
	case len(p) >= 6 && p[2] == uint64(ReportedSpaceTag_REPORTED_SPACE_TAG_DEPLOYMENTS) && p[4] == uint64(ReportedDeploymentTag_REPORTED_DEPLOYMENT_TAG_INSTANCE_STATUSES):
		return statePlaceStatuses(CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, p[5:])
	}
	return StatePlace{}
}

// PlaceOf is the entity a path names.
func PlaceOf(tree StateTree, path []uint64) StatePlace {
	if len(path) == 0 {
		return StatePlace{}
	}
	switch tree {
	case StateTree_STATE_TREE_CORE:
		return statePlaceCore(path)
	case StateTree_STATE_TREE_REPORTED:
		return statePlaceReportedTree(path)
	}
	return StatePlace{}
}

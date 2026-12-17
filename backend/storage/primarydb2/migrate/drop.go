package migrate

import (
	"fmt"

	old "github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// The new history leaves out what the source deleted before the cut and what
// belonged to a deleted entity alone. An entity that survives keeps every
// version. docs/engineering/go-storage-migration.md states the policy.
type source struct {
	t  old.CoreEntityType
	id uint64
}

type pin struct {
	deployment uint64
	version    uint32
}

type history struct {
	gone    map[source]bool
	owners  map[source][]source
	final   map[source]uint32
	running map[source]pin
	pinned  map[pin]bool
	dropped map[source]bool
}

func newHistory() history {
	return history{
		gone:    map[source]bool{},
		owners:  map[source][]source{},
		final:   map[source]uint32{},
		running: map[source]pin{},
		pinned:  map[pin]bool{},
		dropped: map[source]bool{},
	}
}

const (
	deploymentType = old.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	instanceType   = old.CoreEntityType_CORE_ENTITY_INSTANCE
	nodeType       = old.CoreEntityType_CORE_ENTITY_NODE
	userType       = old.CoreEntityType_CORE_ENTITY_USER
)

func (h *history) note(m *old.Mutation) {
	key := source{m.Type(), m.EntityID()}
	h.final[key] = m.Header.Version
	if m.Kind() == pq.Delete {
		h.gone[key] = true
		delete(h.running, key)
		return
	}
	v := m.Entity().Value
	var owners []source
	switch {
	case v.Instance != nil:
		owners = []source{{deploymentType, v.Instance.Deployment.DeploymentID}}
		// An instance that ended before the ending was recorded holds the
		// finalized target alone.
		if v.Instance.Ending == old.InstanceEnding_INSTANCE_ENDING_UNSPECIFIED && v.Instance.State != old.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			h.running[key] = pin{v.Instance.Deployment.DeploymentID, v.Instance.Deployment.Version}
		} else {
			delete(h.running, key)
		}
	case v.InstanceStatus != nil:
		owners = []source{{instanceType, v.InstanceStatus.InstanceID}}
	case v.InstanceSession != nil:
		owners = []source{{instanceType, v.InstanceSession.InstanceID}}
	case v.LogChunk != nil:
		owners = []source{{nodeType, v.LogChunk.NodeID}}
		if v.LogChunk.DeploymentID != 0 {
			owners = append(owners, source{deploymentType, v.LogChunk.DeploymentID})
		}
	case v.DeploymentMetricsChunk != nil:
		owners = []source{{nodeType, v.DeploymentMetricsChunk.NodeID}, {deploymentType, v.DeploymentMetricsChunk.DeploymentID}}
	case v.NodeMetricsChunk != nil:
		owners = []source{{nodeType, v.NodeMetricsChunk.NodeID}}
	case v.NodeObservedStatus != nil:
		owners = []source{{nodeType, v.NodeObservedStatus.NodeID}}
	case v.NodeReportedStatus != nil:
		owners = []source{{nodeType, v.NodeReportedStatus.NodeID}}
	case v.UserSession != nil:
		owners = []source{{userType, v.UserSession.UserID}}
	case v.AgentSession != nil:
		owners = []source{{userType, v.AgentSession.UserID}}
	case v.AgentSessionInvite != nil:
		owners = []source{{userType, v.AgentSessionInvite.UserID}}
	case v.UserRecovery != nil:
		owners = []source{{userType, v.UserRecovery.UserID}}
	case v.Node != nil:
		s := v.Node.Status
		h.gone[key] = s == old.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED || s == old.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
	}
	if owners != nil {
		h.owners[key] = owners
	}
}

func (h *history) settle() {
	for key := range h.final {
		if h.lost(key) {
			h.dropped[key] = true
		}
	}
	for instance, ref := range h.running {
		if !h.dropped[instance] {
			h.pinned[ref] = true
		}
	}
}

func (h *history) lost(key source) bool {
	if h.gone[key] {
		return true
	}
	for _, owner := range h.owners[key] {
		if h.lost(owner) {
			return true
		}
	}
	return false
}

func (c *converter) names(t old.CoreEntityType, id uint64) bool {
	if !c.history.dropped[source{t, id}] {
		return true
	}
	c.StrippedReferences++
	c.lastStripped = source{t, id}
	return false
}

// strict refuses a deployment version that lost a reference while it is the
// version in view at the cut, the version of an instance that has not ended,
// or a version written after the cut.
func (c *converter) strict(id uint64, version uint32) error {
	if c.stripped == c.StrippedReferences {
		return nil
	}
	c.stripped = c.StrippedReferences
	h := &c.history
	if !c.live && version != h.final[source{deploymentType, id}] && !h.pinned[pin{id, version}] {
		return nil
	}
	return fmt.Errorf("deployment %d version %d is in use (final version %d, pinned %t) and names type %d id %d, which the source deleted", id, version, h.final[source{deploymentType, id}], h.pinned[pin{id, version}], c.lastStripped.t, c.lastStripped.id)
}

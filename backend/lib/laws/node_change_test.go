package laws

import (
	"errors"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestTheChangesOfANodeAWriteMakes(t *testing.T) {
	const (
		requested = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED
		cancelled = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
		normal    = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL
		draining  = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING
		evicted   = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED
	)
	enrolled := apigen.Some(time.UnixMilli(1_700_000_000_000))
	node := func(status apigen.NodeLifecycleStatus, change func(*apigen.Node)) *apigen.CoreEntity {
		n := &apigen.Node{ID: 4, Status: status, Operator: apigen.NodeOperator{Name: "machine-id", Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}},
			Reported: apigen.NodeReported{Identifier: "machine-id", WgPublicKey: "key"}}
		if change != nil {
			change(n)
		}
		return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: n}}
	}
	software := func(version string, hash bool) apigen.Maybe[apigen.NodeSoftware] {
		release := apigen.SoftwareRelease{Version: version}
		if hash {
			release.Sha256 = apigen.Some(make([]byte, 32))
		}
		return apigen.Some(apigen.NodeSoftware{Agent: release, Net: release})
	}
	member := func(n *apigen.Node) { n.Operator.EnrolledTime, n.Software = enrolled, software("v1", true) }
	accept := func(n *apigen.Node) { member(n); n.Operator.Name = "worker-1" }
	upgrade := func(version string, hash bool) func(*apigen.Node) {
		return func(n *apigen.Node) { member(n); n.Software = software(version, hash) }
	}
	primary := func(n *apigen.Node) {
		member(n)
		n.Operator.Roles = []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_PRIMARY}
	}
	for _, tc := range []struct {
		name          string
		before, after *apigen.CoreEntity
		want          error
	}{
		{"an accept", node(requested, nil), node(normal, accept), nil},
		{"a reject", node(requested, nil), node(cancelled, nil), nil},
		{"an accept with no time of the enrolment", node(requested, nil), node(normal, func(n *apigen.Node) { n.Operator.Name = "worker-1" }), ErrNodeEnrolledTime},
		{"an accept that changes the roles", node(requested, nil), node(normal, func(n *apigen.Node) { accept(n); n.Operator.Roles = nil }), ErrFixed},
		{"a request moved to draining", node(requested, nil), node(draining, nil), ErrNodeNotMember},
		{"the accept of a rejected request", node(cancelled, nil), node(normal, accept), ErrNodeNotMember},
		{"a reject of a member", node(normal, member), node(cancelled, member), ErrNodeNotMember},
		{"a change of the time of the enrolment", node(normal, member), node(normal, func(n *apigen.Node) { member(n); n.Operator.EnrolledTime = apigen.Some(time.UnixMilli(1)) }), ErrFixed},
		{"an accept with no software", node(requested, nil), node(normal, func(n *apigen.Node) { accept(n); n.Software = apigen.Maybe[apigen.NodeSoftware]{} }), ErrNodeSoftwareMissing},
		{"an accept with no hash", node(requested, nil), node(normal, func(n *apigen.Node) { accept(n); n.Software = software("v1", false) }), ErrNodeSoftwareHash},
		{"an upgrade with its hash", node(normal, member), node(normal, upgrade("v2", true)), nil},
		{"an upgrade with no hash", node(normal, member), node(normal, upgrade("v2", false)), ErrNodeSoftwareHash},
		{"the same release with no hash", node(normal, member), node(normal, upgrade("v1", false)), nil},
		{"a member that drops its software", node(normal, member), node(normal, func(n *apigen.Node) { member(n); n.Software = apigen.Maybe[apigen.NodeSoftware]{} }), ErrNodeSoftwareMissing},
		{"a request that states software", node(requested, nil), node(requested, func(n *apigen.Node) { n.Software = software("v1", true) }), ErrNodeSoftwareNotMember},
		{"a profile on a member", node(normal, member), node(normal, func(n *apigen.Node) { member(n); n.Profile = apigen.Some[uint64](2) }), nil},
		{"a profile on a request", node(requested, nil), node(requested, func(n *apigen.Node) { n.Profile = apigen.Some[uint64](2) }), ErrFixed},
		{"an evicted node keeps its software", node(draining, member), node(evicted, member), nil},
		{"an upgrade of an evicted node", node(evicted, member), node(evicted, upgrade("v2", true)), ErrFixed},
		{"a drain", node(normal, member), node(draining, member), nil},
		{"a rename of a request", node(requested, nil), node(requested, func(n *apigen.Node) { n.Operator.Name = "other" }), nil},
		{"a drain of the primary", node(normal, primary), node(draining, primary), ErrNodeIsPrimary},
		{"a move of an evicted node", node(evicted, member), node(normal, member), ErrNodeNotMember},
		{"an eviction", node(draining, member), node(evicted, member), nil},
		{"an eviction of a request", node(requested, nil), node(evicted, nil), ErrNodeNotMember},
		{"an eviction of the primary", node(normal, primary), node(evicted, primary), ErrNodeIsPrimary},
	} {
		err := Change(tc.before, tc.after)
		if tc.want == nil && err != nil || tc.want != nil && !errors.Is(err, tc.want) {
			t.Errorf("%s: %v, want %v", tc.name, err, tc.want)
		}
	}
}

package nodes

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeattempts"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var ErrEnrollmentRequestChanged = errors.New("enrollment request changed")
var ErrEnrollmentIdentifierEnrolled = errors.New("identifier is already enrolled")

func UpsertEnrollmentRequest(store *state.Engine, remoteAddress, opendeployVersion string, reported apigen.NodeReported) (*apigen.EnrollmentRequestStatus, int64, error) {
	ctx := context.Background()
	requestingMachineID := reported.Identifier
	var row pq.CurrentNode
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		now := b.Now().UnixMilli()
		current, err := q.GetNodeRowByIdentifier(ctx, requestingMachineID)
		isNew := errors.Is(err, sql.ErrNoRows)
		if err != nil && !isNew {
			return err
		}
		if !isNew && isMemberStatus(current.Event.Value.Status) {
			return ErrEnrollmentIdentifierEnrolled
		}
		if !isNew && current.Event.Value.Status == apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED {
			return ErrEnrollmentIdentifierEvicted
		}
		underlay := reported.UnderlayAddress.Addr()
		if !underlay.IsValid() {
			return ErrUnderlayAddressRequired
		}
		spec := nodeEventSpecOf(current)
		spec.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED
		if !reported.HostAddressesUnknown {
			spec.HostAddressesJSON = nodeAddressesJSON(canonicalHostAddresses(reported.HostAddresses))
		}
		spec.UnderlayAddress = underlay
		spec.WGPublicKey = reported.WgPublicKey
		changed := isNew || !current.Event.Value.EnrollmentRequestedAt.Present || spec != nodeEventSpecOf(current)
		row = current
		kind := pq.Update
		if changed {
			if isNew {
				kind = pq.Create
				row, err = q.NewNode(ctx, apigen.Node{
					EnrollmentRequestedAt:     millisToMaybe(now),
					LastEnrollmentRequestedAt: millisToMaybe(now),
					Status:                    apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED,
					Operator:                  apigen.NodeOperator{Name: requestingMachineID, Roles: []apigen.NodeRole{NodeRoleSecondary}},
					Reported: apigen.NodeReported{Identifier: requestingMachineID, UnderlayAddress: apigen.AddrOf(underlay), WgPublicKey: reported.WgPublicKey,
						HostAddresses: canonicalHostAddresses(reported.HostAddresses)},
				})
				if err != nil {
					return err
				}
			} else {
				if spec.EnrollmentRequestedAt == 0 {
					spec.EnrollmentRequestedAt = nextEnrollmentRequestedAt(current, now)
				}
				row, _ = appendNodeVersion(current, func(next *nodeEventSpec) { *next = spec })
			}
		}
		status, err := q.NodeObservedMetaStatus(ctx, row.Event.NodeID, time.UnixMilli(now), opendeployVersion, remoteAddress)
		if err != nil {
			return err
		}
		row.Status = *status
		statusWrite, err := q.NextNodeStatus(ctx, status)
		if err != nil {
			return err
		}
		if changed {
			applyNode(ctx, b, kind, &row, statusWrite)
		} else {
			b.Apply(ctx, statusWrite)
		}
		return nil
	})
	if err != nil {
		return nil, 0, err
	}
	return enrollmentRequestFromRow(row), row.Event.Meta.BlockSeq(), nil
}

func MarkEnrollmentDisconnected(store *state.Engine, id uint64, requestingMachineID string) {
	ctx := context.Background()
	var row pq.CurrentNode
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		var err error
		row, err = q.GetNodeRowByID(ctx, id)
		if err != nil {
			return err
		}
		if row.Event.Value.Reported.Identifier != requestingMachineID {
			return sql.ErrNoRows
		}
		status, err := q.NodeConnectionStatus(ctx, requestingMachineID, false, time.Time{})
		if err != nil {
			return err
		}
		statusWrite, err := q.NextNodeStatus(ctx, status)
		if err != nil {
			return err
		}
		b.Apply(ctx, statusWrite)
		acmeattempts.NodeDisconnected(ctx, q, b, b.Now(), status.NodeID)
		return nil
	})
	if errors.Is(err, sql.ErrNoRows) {
		return
	}
	if err != nil {
		panic(fmt.Sprintf("mark enrollment disconnected: %v", err))
	}

}

func ListEnrollmentRequests(q *pq.Queries) ([]*apigen.EnrollmentRequestStatus, error) {
	rows, err := q.ListEnrollmentNodeRows(context.Background(), pq.EnrollmentNodeStatuses)
	if err != nil {
		return nil, err
	}
	var items []*apigen.EnrollmentRequestStatus
	for _, row := range rows {
		items = append(items, enrollmentRequestFromRow(row))
	}
	return items, nil
}

// AcceptEnrollmentRequest accepts the request as long as the node has no
// event newer than expectedBlockSeq; zero skips the check.
func AcceptEnrollmentRequest(store *state.Engine, author apigen.Author, id uint64, nodeName, requestingMachineID string, expectedBlockSeq int64) (*apigen.EnrollmentRequestStatus, error) {
	ctx := context.Background()
	var row pq.CurrentNode
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		now := b.Now().UnixMilli()
		current, err := q.GetNodeRowByID(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return ErrEnrollmentRequestChanged
		}
		if err != nil {
			return err
		}
		if (expectedBlockSeq != 0 && current.Event.Meta.BlockSeq() > expectedBlockSeq) ||
			current.Event.Value.Reported.Identifier != requestingMachineID ||
			!current.Event.Value.EnrollmentRequestedAt.Present {
			return ErrEnrollmentRequestChanged
		}
		taken, err := q.CountNodesWithName(ctx, nodeName, id)
		if err != nil {
			return err
		}
		if taken > 0 {
			return laws.ErrDuplicateNodeName
		}
		row, _ = appendNodeVersion(current, func(spec *nodeEventSpec) {
			spec.Name = nodeName
			if spec.EnrolledTime == 0 {
				spec.EnrolledTime = now
			}
			spec.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL
			spec.RolesJSON = nodeRolesJSON([]apigen.NodeRole{NodeRoleSecondary})
			spec.EnrollmentRequestedAt = 0
		})
		applyNode(ctx, b, pq.Update, &row)
		return nil
	})
	if err != nil {
		return nil, err
	}
	return enrollmentRequestFromRow(row), nil
}

// EndEnrollmentRequest ends a request that is still the one made at
// requestedAt: a user cancels it, or the primary expires it.
func EndEnrollmentRequest(store *state.Engine, author apigen.Author, id uint64, requestedAt int64, expired bool) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		current, err := q.GetNodeRowByID(ctx, id)
		if err != nil {
			return err
		}
		if !current.Event.Value.EnrollmentRequestedAt.Present ||
			current.Event.Value.EnrollmentRequestedAt.Value.UnixMilli() != requestedAt {
			return nil
		}
		row, _ := appendNodeVersion(current, func(spec *nodeEventSpec) {
			spec.EnrollmentRequestedAt = 0
			if spec.EnrolledTime == 0 {
				spec.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
				if expired {
					spec.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUEST_EXPIRED
				}
			}
		})
		applyNode(ctx, b, pq.Update, &row)
		return nil
	})
}

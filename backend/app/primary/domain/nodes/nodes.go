package nodes

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"slices"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeattempts"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	NodeRolePrimary   = apigen.NodeRole_NODE_ROLE_PRIMARY
	NodeRoleSecondary = apigen.NodeRole_NODE_ROLE_SECONDARY
)

var ErrDuplicateNodeName = errors.New("node name already exists")
var ErrUnderlayAddressRequired = errors.New("underlay address is required")

type Node struct {
	Meta                  apigen.WriteMetadata
	EnrollmentRequestedAt int64
	ID                    uint64
	Name                  string
	Identifier            string
	Status                apigen.NodeLifecycleStatus
	Roles                 []apigen.NodeRole
	UnderlayAddress       apigen.IpAddress
	WGPublicKey           string
	CreatedAt             time.Time
	EnrolledAt            time.Time
	HostAddresses         []apigen.IpAddress
}

func isMemberStatus(status apigen.NodeLifecycleStatus) bool {
	for _, s := range pq.MemberNodeStatuses {
		if int64(status) == s {
			return true
		}
	}
	return false
}

type nodeEventSpec struct {
	HostAddressesJSON     string
	EnrollmentRequestedAt int64
	Name                  string
	EnrolledTime          int64
	Status                apigen.NodeLifecycleStatus
	RolesJSON             string
	UnderlayAddress       netip.Addr
	WGPublicKey           string
}

func nodeEventSpecOf(row pq.CurrentNode) nodeEventSpec {
	return nodeEventSpec{
		HostAddressesJSON:     nodeAddressesJSON(row.Event.Value.Reported.HostAddresses),
		EnrollmentRequestedAt: maybeToMillis(row.Event.Value.EnrollmentRequestedAt),
		Name:                  row.Event.Value.Operator.Name,
		EnrolledTime:          maybeToMillis(row.Event.Value.Operator.EnrolledTime),
		Status:                row.Event.Value.Status,
		RolesJSON:             nodeRolesJSON(row.Event.Value.Operator.Roles),
		UnderlayAddress:       row.Event.Value.Reported.UnderlayAddress.Addr(),
		WGPublicKey:           row.Event.Value.Reported.WgPublicKey,
	}
}

func parseAddressList(s string) []apigen.IpAddress {
	var raw []string
	_ = json.Unmarshal([]byte(s), &raw)
	out := make([]apigen.IpAddress, 0, len(raw))
	for _, item := range raw {
		if addr, err := apigen.ParseAddr(item); err == nil {
			out = append(out, addr)
		}
	}
	return out
}

func parseRoles(s string) []apigen.NodeRole {
	var out []apigen.NodeRole
	_ = json.Unmarshal([]byte(s), &out)
	if out == nil {
		out = []apigen.NodeRole{}
	}
	return out
}

// lastEnrollmentRequestedAt is the time of the newest enrolment request the
// node holds, open or ended, in epoch ms.
func lastEnrollmentRequestedAt(row pq.CurrentNode) int64 {
	return max(maybeToMillis(row.Event.Value.LastEnrollmentRequestedAt), maybeToMillis(row.Event.Value.EnrollmentRequestedAt))
}

// nextEnrollmentRequestedAt preserves request identity even when two requests
// start in one millisecond or the primary's wall clock moves backwards: it is
// above the time of the node's newest request, which the node keeps once the
// request ends. Times are epoch ms.
func nextEnrollmentRequestedAt(current pq.CurrentNode, now int64) int64 {
	return max(now, lastEnrollmentRequestedAt(current)+1)
}

// applyNode writes the node of row, with any other mutations of the same
// write after it, and gives the row the metadata of the write.
func applyNode(ctx context.Context, b *state.Block, kind apigen.MutationKind, row *pq.CurrentNode, more ...pq.Mutation) {
	applied := b.Apply(ctx, append([]pq.Mutation{pq.NodeMutation(kind, &row.Event.Value)}, more...)...)
	row.Event.Meta = applied[0].Metadata
}

// appendNodeVersion is the node after mutate. Nothing is written: the caller
// applies the node's mutation, and reads inside the same write keep seeing
// the row as it was.
func appendNodeVersion(current pq.CurrentNode, mutate func(*nodeEventSpec)) (pq.CurrentNode, bool) {
	spec := nodeEventSpecOf(current)
	mutate(&spec)
	if spec == nodeEventSpecOf(current) {
		return current, false
	}
	next := current
	e := &next.Event
	e.Value.EnrollmentRequestedAt = millisToMaybe(spec.EnrollmentRequestedAt)
	e.Value.LastEnrollmentRequestedAt = millisToMaybe(max(lastEnrollmentRequestedAt(current), spec.EnrollmentRequestedAt))
	e.Value.Status = spec.Status
	e.Value.Operator = apigen.NodeOperator{Name: spec.Name, EnrolledTime: millisToMaybe(spec.EnrolledTime), Roles: parseRoles(spec.RolesJSON)}
	e.Value.Reported = apigen.NodeReported{Identifier: current.Event.Value.Reported.Identifier, UnderlayAddress: apigen.AddrOf(spec.UnderlayAddress), WgPublicKey: spec.WGPublicKey, HostAddresses: parseAddressList(spec.HostAddressesJSON)}
	return next, true
}
func mustAppendNodeVersion(store *state.Engine, author apigen.Author, id uint64, what string, mutate func(*nodeEventSpec)) *Node {
	ctx := context.Background()
	var row pq.CurrentNode
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		current, err := q.GetNodeRowByID(ctx, id)
		if err != nil {
			return err
		}
		var applied bool
		row, applied = appendNodeVersion(current, mutate)
		if !applied {
			return nil
		}
		applyNode(ctx, b, pq.Update, &row)
		return nil
	})
	if err != nil {
		panic(fmt.Sprintf("%s: %v", what, err))
	}
	return nodeRowToNode(row)
}

// ReportNode records what the node says about itself, as a write of the
// node. A report without a valid underlay address keeps the stored one: the
// row cannot carry none.
func ReportNode(store *state.Engine, identifier string, reported apigen.NodeReported) *Node {
	if reported.Identifier != "" && reported.Identifier != identifier {
		panic("node report identifier mismatch")
	}
	id, err := NodeIDByIdentifier(store.Queries(), identifier)
	if err != nil {
		panic(fmt.Sprintf("report node %q: %v", identifier, err))
	}
	return mustAppendNodeVersion(store, apigen.NodeAuthor(id), id, "report node", func(spec *nodeEventSpec) {
		if underlay := reported.UnderlayAddress.Addr(); underlay.IsValid() {
			spec.UnderlayAddress = underlay
		}
		spec.WGPublicKey = reported.WgPublicKey
		if !reported.HostAddressesUnknown {
			spec.HostAddressesJSON = nodeAddressesJSON(canonicalHostAddresses(reported.HostAddresses))
		}
	})
}
func NormalizeNodeUnderlay(q *pq.Queries, identifier, raw string) (apigen.IpAddress, error) {
	value := strings.TrimSpace(raw)
	if value == "" {
		return apigen.IpAddress{}, ErrUnderlayAddressRequired
	}
	addr, err := netip.ParseAddr(value)
	if err != nil || addr.Zone() != "" {
		return apigen.IpAddress{}, fmt.Errorf("invalid underlay address %q", value)
	}
	addr = addr.Unmap()
	for _, node := range ListNodes(q) {
		if node == nil || node.Identifier == identifier {
			continue
		}
		existing := node.UnderlayAddress.Addr()
		if !existing.IsValid() {
			continue
		}
		if existing.Unmap().BitLen() != addr.BitLen() {
			return apigen.IpAddress{}, fmt.Errorf("underlay address family differs from cluster")
		}
	}
	return apigen.AddrOf(addr), nil
}

func ListNodes(q *pq.Queries) []*Node {
	rows := erru.Must(q.ListNodeRows(context.Background(), pq.MemberNodeStatuses))
	out := make([]*Node, 0, len(rows))
	for _, row := range rows {
		out = append(out, nodeRowToNode(row))
	}
	return out
}

func SetNodeStatusByIdentifier(store *state.Engine, identifier string, connected bool, connectedAt time.Time) {
	ctx := context.Background()
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		status, err := q.NodeConnectionStatus(ctx, identifier, connected, time.UnixMilli(connectedAt.UnixMilli()))
		if err != nil {
			return err
		}
		write, err := q.NextNodeStatus(ctx, status)
		if err != nil {
			return err
		}
		b.Apply(ctx, write)
		if !connected {
			acmeattempts.NodeDisconnected(ctx, q, b, b.Now(), status.NodeID)
		}
		return nil
	})
	if err == nil {
		return
	}
	if !errors.Is(err, sql.ErrNoRows) {
		panic(fmt.Sprintf("set node status %q: %v", identifier, err))
	}
}

func canonicalHostAddresses(addresses []apigen.IpAddress) []apigen.IpAddress {
	addrs := make([]netip.Addr, 0, len(addresses))
	seen := make(map[netip.Addr]struct{}, len(addresses))
	for _, raw := range addresses {
		addr := raw.Addr()
		if !addr.IsValid() || addr.Zone() != "" {
			continue
		}
		addr = addr.Unmap()
		if _, dup := seen[addr]; dup {
			continue
		}
		seen[addr] = struct{}{}
		addrs = append(addrs, addr)
	}
	slices.SortFunc(addrs, func(a, b netip.Addr) int { return strings.Compare(a.String(), b.String()) })
	out := make([]apigen.IpAddress, 0, len(addrs))
	for _, addr := range addrs {
		out = append(out, apigen.AddrOf(addr))
	}
	return out
}

func NodeIDByIdentifier(q *pq.Queries, identifier string) (uint64, error) {
	return q.GetNodeIDByIdentifier(context.Background(), identifier)
}

func UpdateNodeObservedMeta(store *state.Engine, identifier, remoteAddress, opendeployVersion, runtimeVersions string) {
	ctx := context.Background()
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		id, err := q.GetNodeIDByIdentifier(ctx, identifier)
		if err != nil {
			return err
		}
		previous, err := q.GetLatestNodeStatus(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			previous = &apigen.NodeStatus{NodeID: id}
		} else if err != nil {
			return err
		}
		status := *previous
		if remoteAddress != "" {
			status.RemoteAddress = remoteAddress
		}
		if opendeployVersion != "" {
			status.OpendeployVersion = opendeployVersion
		}
		if runtimeVersions != "" {
			status.RuntimeVersions = runtimeVersions
		}
		if status.RemoteAddress == previous.RemoteAddress && status.OpendeployVersion == previous.OpendeployVersion && status.RuntimeVersions == previous.RuntimeVersions {
			return nil
		}
		status.BumpUpdatedAt()
		write, err := q.NextNodeStatus(ctx, &status)
		if err != nil {
			return err
		}
		b.Apply(ctx, write)
		return nil
	}); err != nil {
		panic(err)
	}
}

func nodeRowToNode(r pq.CurrentNode) *Node {
	e := r.Event
	return &Node{
		Meta:                  e.Meta,
		EnrollmentRequestedAt: maybeToMillis(e.Value.EnrollmentRequestedAt), ID: e.NodeID, Name: e.Value.Operator.Name, Identifier: e.Value.Reported.Identifier,
		Status: e.Value.Status, Roles: e.Value.Operator.Roles, UnderlayAddress: e.Value.Reported.UnderlayAddress, WGPublicKey: e.Value.Reported.WgPublicKey,
		CreatedAt: time.UnixMilli(e.Meta.CreatedTime), EnrolledAt: e.Value.Operator.EnrolledTime.Value,
		HostAddresses: e.Value.Reported.HostAddresses,
	}
}

func nodeRolesJSON(roles []apigen.NodeRole) string {
	b := erru.Must(json.Marshal(roles))
	return string(b)
}

func nodeAddressesJSON(addresses []apigen.IpAddress) string {
	out := make([]string, 0, len(addresses))
	for _, a := range addresses {
		if addr := a.Addr(); addr.IsValid() {
			out = append(out, addr.String())
		}
	}
	b := erru.Must(json.Marshal(out))
	return string(b)
}

func (node *Node) Reported() apigen.NodeReported {
	return apigen.NodeReported{Identifier: node.Identifier, UnderlayAddress: node.UnderlayAddress, WgPublicKey: node.WGPublicKey, HostAddresses: node.HostAddresses}
}

func enrollmentRequestFromRow(r pq.CurrentNode) *apigen.EnrollmentRequestStatus {
	status := r.Event.Value.Status
	if isMemberStatus(status) &&
		r.Event.Value.EnrollmentRequestedAt.Present {
		status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED
	}
	createdAt := r.Event.Meta.CreatedTime

	if r.Event.Value.EnrollmentRequestedAt.Present {
		createdAt = r.Event.Value.EnrollmentRequestedAt.Value.UnixMilli()

	}
	underlay := ""
	if addr := r.Event.Value.Reported.UnderlayAddress.Addr(); addr.IsValid() {
		underlay = addr.String()
	}
	return &apigen.EnrollmentRequestStatus{
		ID:                  r.Event.NodeID,
		CreatedAt:           millisToTime(createdAt),
		RequestingIpAddress: r.Status.RemoteAddress,
		RequestingMachineID: r.Event.Value.Reported.Identifier,
		OpendeployVersion:   r.Status.OpendeployVersion,
		UnderlayAddress:     underlay,
		Status:              status,
		IsConnected:         r.Status.IsConnected,
	}
}

func millisToTime(ms int64) time.Time {
	if ms == 0 {
		return time.Time{}
	}
	return time.UnixMilli(ms)
}

func millisToMaybe(ms int64) apigen.Maybe[time.Time] {
	return apigen.TimeOf(millisToTime(ms))
}

func maybeToMillis(t apigen.Maybe[time.Time]) int64 {
	if !t.Present {
		return 0
	}
	return t.Value.UnixMilli()
}

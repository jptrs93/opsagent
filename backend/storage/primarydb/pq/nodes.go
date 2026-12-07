package pq

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// CurrentNode keeps authored and observed data as separate API objects.
var MemberNodeStatuses = []int64{
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_UNHEALTHY),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_MISSING),
}

var AllNodeStatuses = []int64{
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_UNHEALTHY),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_MISSING),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED),
}

type CurrentNode struct {
	Event  NodeEvent
	Status apigen.NodeObservedStatus
}

const nodeCurrentColumns = `n.id, n.name, n.identifier, n.status, n.roles, n.enrolled_time, n.invite,
	n.underlay_address, n.wg_public_key, n.host_addresses, n.architecture, n.capacity, n.reported_agent, n.software, n.profile, n.metadata,
	COALESCE(ns.updated_at, 0), COALESCE(ns.is_connected, 0), COALESCE(ns.last_connected_at, 0), COALESCE(ns.remote_address, '')`

const nodeCurrentFrom = `FROM nodes n LEFT JOIN node_observed_status ns ON ns.node_id = n.id`

func scanCurrentNode(row scanner) (CurrentNode, error) {
	var r CurrentNode
	e, st := &r.Event, &r.Status
	var roles, hosts, underlay string
	var status, enrolledTime, updatedAt, connected, connectedAt, architecture int64
	var invite, profile uint64
	var capacity, running, software []byte
	if err := row.Scan(&e.NodeID, &e.Value.Operator.Name, &e.Value.Reported.Identifier, &status, &roles, &enrolledTime, &invite,
		&underlay, &e.Value.Reported.WgPublicKey, &hosts, &architecture, &capacity, &running, &software, &profile, metadataInto(&e.Meta),
		&updatedAt, &connected, &connectedAt, &st.RemoteAddress); err != nil {
		return r, err
	}
	if profile != 0 {
		e.Value.Profile = apigen.Some(profile)
	}
	e.Value.ID = e.NodeID
	e.Value.Status = apigen.NodeLifecycleStatus(status)
	e.Value.Operator.EnrolledTime = millisToTime(enrolledTime)
	if invite != 0 {
		e.Value.Invite = apigen.Some(invite)
	}
	e.Value.Reported.UnderlayAddress = addressColumn(underlay)
	decodeNodeLists(e, roles, hosts)
	if architecture != 0 {
		e.Value.Reported.Architecture = apigen.Some(apigen.CpuArchitecture(architecture))
	}
	if capacity != nil {
		decoded, err := apigen.DecodeNodeCapacity(capacity)
		if err != nil {
			return r, fmt.Errorf("decoding the capacity of node %d: %w", e.NodeID, err)
		}
		e.Value.Reported.Capacity = apigen.Some(*decoded)
	}
	if running != nil {
		decoded, err := apigen.DecodeRunningRelease(running)
		if err != nil {
			return r, fmt.Errorf("decoding the running agent of node %d: %w", e.NodeID, err)
		}
		e.Value.Reported.Agent = apigen.Some(*decoded)
	}
	if software != nil {
		decoded, err := apigen.DecodeNodeSoftware(software)
		if err != nil {
			return r, fmt.Errorf("decoding the software of node %d: %w", e.NodeID, err)
		}
		e.Value.Software = apigen.Some(*decoded)
	}
	st.NodeID = e.NodeID
	st.IsConnected = connected != 0
	st.UpdatedAt = nanosToClock(updatedAt)
	st.LastConnectedAt = millisToTime(connectedAt)
	return r, nil
}

func addressColumn(s string) apigen.IpAddress {
	addr, err := apigen.ParseAddr(s)
	if err != nil {
		return apigen.IpAddress{}
	}
	return addr
}

func addressText(a apigen.IpAddress) string {
	if !a.Addr().IsValid() {
		return ""
	}
	return a.String()
}

func decodeNodeLists(e *NodeEvent, roles, hosts string) {
	_ = json.Unmarshal([]byte(roles), &e.Value.Operator.Roles)
	var hostList []string
	_ = json.Unmarshal([]byte(hosts), &hostList)
	e.Value.Reported.HostAddresses = nil
	for _, h := range hostList {
		if addr, err := apigen.ParseAddr(h); err == nil {
			e.Value.Reported.HostAddresses = append(e.Value.Reported.HostAddresses, addr)
		}
	}
}

func jsonList[T any](items []T) string {
	if items == nil {
		items = []T{}
	}
	b, _ := json.Marshal(items)
	return string(b)
}

func hostAddressesJSON(addrs []apigen.IpAddress) string {
	out := make([]string, 0, len(addrs))
	for _, a := range addrs {
		if s := addressText(a); s != "" {
			out = append(out, s)
		}
	}
	return jsonList(out)
}

func statusPlaceholders(statuses []int64) (string, []any) {
	marks := make([]string, len(statuses))
	args := make([]any, len(statuses))
	for i, status := range statuses {
		marks[i] = "?"
		args[i] = status
	}
	return strings.Join(marks, ", "), args
}

func (q *Queries) GetNodeRowByID(ctx context.Context, id uint64) (CurrentNode, error) {
	return scanCurrentNode(q.db.QueryRowContext(ctx, `SELECT `+nodeCurrentColumns+` `+nodeCurrentFrom+` WHERE n.id = ?`, id))
}

func (q *Queries) GetNodeRowByIdentifier(ctx context.Context, identifier string) (CurrentNode, error) {
	return scanCurrentNode(q.db.QueryRowContext(ctx, `SELECT `+nodeCurrentColumns+` `+nodeCurrentFrom+` WHERE n.identifier = ?`, identifier))
}

// NewNode allocates a node id and returns the node a create will write.
// Nothing is written.
func (q *Queries) NewNode(ctx context.Context, node apigen.Node) (CurrentNode, error) {
	id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE)
	if err != nil {
		return CurrentNode{}, err
	}
	node.ID = id
	return CurrentNode{
		Event:  NodeEvent{NodeID: id, Value: node},
		Status: apigen.NodeObservedStatus{NodeID: id},
	}, nil
}

func (q *Queries) CountNodesWithName(ctx context.Context, name string, excludeNodeID uint64) (int64, error) {
	var n int64
	err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM nodes WHERE name = ? AND id != ?`, name, excludeNodeID).Scan(&n)
	return n, err
}

func (q *Queries) queryNodeRows(ctx context.Context, where, order string, args ...any) ([]CurrentNode, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+nodeCurrentColumns+` `+nodeCurrentFrom+` `+where+` ORDER BY `+order, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []CurrentNode
	for rows.Next() {
		r, err := scanCurrentNode(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

func (q *Queries) ListNodeRows(ctx context.Context, statuses []int64) ([]CurrentNode, error) {
	marks, args := statusPlaceholders(statuses)
	return q.queryNodeRows(ctx, `WHERE n.status IN (`+marks+`)`, `n.id`, args...)
}

func (q *Queries) GetNodeIDByIdentifier(ctx context.Context, identifier string) (uint64, error) {
	var nodeID uint64
	err := q.db.QueryRowContext(ctx, `SELECT id FROM nodes WHERE identifier = ?`, identifier).Scan(&nodeID)
	return nodeID, err
}

func (q *Queries) GetNodeIDByIdentifierWithStatus(ctx context.Context, identifier string, statuses []int64) (uint64, error) {
	marks, args := statusPlaceholders(statuses)
	var nodeID uint64
	err := q.db.QueryRowContext(ctx, `SELECT id FROM nodes WHERE identifier = ? AND status IN (`+marks+`)`, append([]any{identifier}, args...)...).Scan(&nodeID)
	return nodeID, err
}

// PrimaryNodeIdentifier is the identifier of the node that has the primary
// role. A host that takes on a database it did not create reads it once, to
// write its machine.id.
func (q *Queries) PrimaryNodeIdentifier(ctx context.Context) (string, error) {
	var identifier string
	err := q.db.QueryRowContext(ctx, `SELECT identifier FROM nodes WHERE EXISTS (SELECT 1 FROM json_each(roles) WHERE value = ?) ORDER BY id LIMIT 1`,
		int64(apigen.NodeRole_NODE_ROLE_PRIMARY)).Scan(&identifier)
	return identifier, err
}

// PrimaryNodeID is the node that has the primary role, or 0 while the log
// has not created it. The conversion from format 4 reads it to state the
// author of an old write.
func (q *Queries) PrimaryNodeID(ctx context.Context) (uint64, error) {
	var nodeID uint64
	err := q.db.QueryRowContext(ctx, `SELECT id FROM nodes WHERE EXISTS (SELECT 1 FROM json_each(roles) WHERE value = ?) ORDER BY id LIMIT 1`,
		int64(apigen.NodeRole_NODE_ROLE_PRIMARY)).Scan(&nodeID)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return nodeID, err
}

func (q *Queries) reduceNode(ctx context.Context, md *apigen.WriteMetadata, id uint64, n *apigen.Node) error {
	if n == nil {
		return fmt.Errorf("payload has no node")
	}
	var capacity, running, software []byte
	if n.Reported.Capacity.Present {
		capacity = n.Reported.Capacity.Value.Encode()
	}
	if n.Reported.Agent.Present {
		running = n.Reported.Agent.Value.Encode()
	}
	if n.Software.Present {
		software = n.Software.Value.Encode()
	}
	return q.exec(ctx, `INSERT INTO nodes (id, name, identifier, status, roles, enrolled_time, invite,
  underlay_address, wg_public_key, host_addresses, architecture, capacity, reported_agent, software, profile, metadata)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET name = excluded.name, identifier = excluded.identifier, status = excluded.status, roles = excluded.roles,
  enrolled_time = excluded.enrolled_time, invite = excluded.invite,
  underlay_address = excluded.underlay_address, wg_public_key = excluded.wg_public_key, host_addresses = excluded.host_addresses,
  architecture = excluded.architecture, capacity = excluded.capacity, reported_agent = excluded.reported_agent,
  software = excluded.software, profile = excluded.profile, metadata = excluded.metadata`,
		id, n.Operator.Name, n.Reported.Identifier, int64(n.Status), jsonList(n.Operator.Roles),
		timeToMillis(n.Operator.EnrolledTime), n.Invite.Value,
		addressText(n.Reported.UnderlayAddress), n.Reported.WgPublicKey, hostAddressesJSON(n.Reported.HostAddresses),
		int64(n.Reported.Architecture.Value), capacity, running, software, n.Profile.Value, metadataBlob(md))
}

func (q *Queries) deleteNodeRow(ctx context.Context, id uint64) error {
	return q.exec(ctx, `DELETE FROM nodes WHERE id = ?`, id)
}

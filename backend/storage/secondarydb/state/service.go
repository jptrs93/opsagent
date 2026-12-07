package state

import (
	"context"
	"database/sql"
	"encoding/binary"
	"errors"
	"fmt"
	"strconv"
	"sync"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/sq"
)

// Service is the database of the core of a node: the projection tree it
// last stored, the statuses of its instances with their versions, the node
// id and the sealed runtime inputs. Its schema is fully independent of the
// primary's; see sq/sql/schema.sql.
type Service struct {
	mu sync.Mutex

	// statuses counts the statuses of each instance.
	statuses map[uint64]statusCount
	// latest is the last status of each instance the node holds one of.
	latest map[uint64]apigen.InstanceStatus

	// q is the SQL layer: every query — sqlc-generated or hand-written —
	// is a method on it.
	q *sq.Queries
}

// statusCount is where the statuses of an instance stand. The next status
// the node writes takes the version after version. With stored, version is
// that of the last status row. Without it the node holds no status of the
// instance, and version is the one the primary stated it holds.
type statusCount struct {
	version uint32
	stored  bool
}

func Open(dbPath string) *Service {
	s := &Service{
		q:        sq.Open(dbPath),
		statuses: make(map[uint64]statusCount),
		latest:   make(map[uint64]apigen.InstanceStatus),
	}
	for _, row := range erru.Must(s.q.ListLatestInstanceStatuses(context.Background())) {
		st := instanceStatusRowToProto(row)
		s.statuses[st.InstanceID] = statusCount{version: uint32(row.Version), stored: true}
		s.latest[st.InstanceID] = *st
	}
	return s
}

func (s *Service) Close() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.q.Close()
}

// WriteStatus durably appends a status as the next version of its instance,
// panicking on failure per the storage error policy.
func (s *Service) WriteStatus(st apigen.InstanceStatus) {
	s.mu.Lock()
	defer s.mu.Unlock()
	version := s.statuses[st.InstanceID].version + 1
	params := instanceStatusProtoToInsertParams(&st)
	params.Version = int64(version)
	if err := s.q.InsertInstanceStatus(context.Background(), params); err != nil {
		panic(fmt.Sprintf("InsertInstanceStatus: %v", err))
	}
	s.statuses[st.InstanceID] = statusCount{version: version, stored: true}
	s.latest[st.InstanceID] = st
}

// LatestStatus is the last status the node holds of an instance.
func (s *Service) LatestStatus(instanceID uint64) (apigen.InstanceStatus, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	st, ok := s.latest[instanceID]
	return st, ok
}

// AdoptStatusVersion takes the version the primary holds of the statuses of
// an instance. When the last status here has a number below the primary's,
// it becomes the version after the primary's: the node lost the count, and
// reports the status it has as the next one. A node with no status of the
// instance counts on from the primary's version.
func (s *Service) AdoptStatusVersion(instanceID uint64, held uint32) {
	s.mu.Lock()
	defer s.mu.Unlock()
	count := s.statuses[instanceID]
	if !count.stored {
		s.statuses[instanceID] = statusCount{version: held}
		return
	}
	if count.version >= held {
		return
	}
	if err := s.q.RenumberInstanceStatus(context.Background(), sq.RenumberInstanceStatusParams{
		InstanceID: int64(instanceID), Version: int64(count.version), Next: int64(held + 1),
	}); err != nil {
		panic(fmt.Sprintf("RenumberInstanceStatus: %v", err))
	}
	s.statuses[instanceID] = statusCount{version: held + 1, stored: true}
}

// StatusesAbove lists the statuses of an instance with a version above the
// given one, in order of version.
func (s *Service) StatusesAbove(instanceID uint64, version uint32) []apigen.StatusVersion {
	s.mu.Lock()
	defer s.mu.Unlock()
	if count := s.statuses[instanceID]; !count.stored || count.version <= version {
		return nil
	}
	rows := erru.Must(s.q.ListInstanceStatusesAbove(context.Background(), sq.ListInstanceStatusesAboveParams{
		InstanceID: int64(instanceID),
		Version:    int64(version),
	}))
	out := make([]apigen.StatusVersion, 0, len(rows))
	for _, r := range rows {
		out = append(out, apigen.StatusVersion{Version: uint32(r.Version), Status: *instanceStatusRowToProto(r)})
	}
	return out
}

// NodeID is the id of the node the core stored at enrolment. ok is false
// when none is stored.
func (s *Service) NodeID() (id uint64, ok bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	raw, err := s.q.GetLocalKV(context.Background(), storage.LocalKVNodeID)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, false
	}
	if err != nil {
		panic(fmt.Sprintf("GetLocalKV %s: %v", storage.LocalKVNodeID, err))
	}
	id, err = strconv.ParseUint(string(raw), 10, 64)
	if err != nil {
		panic(fmt.Sprintf("local_kv %s = %q: %v", storage.LocalKVNodeID, raw, err))
	}
	return id, true
}

// NodeStatusHeld is the status of the node the primary held when the node
// last learnt of it, with its version. ok is false when none is stored.
func (s *Service) NodeStatusHeld() (version uint32, status []byte, ok bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	raw, err := s.q.GetLocalKV(context.Background(), storage.LocalKVNodeStatusHeld)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil, false
	}
	if err != nil {
		panic(fmt.Sprintf("GetLocalKV %s: %v", storage.LocalKVNodeStatusHeld, err))
	}
	if len(raw) < 4 {
		panic(fmt.Sprintf("local_kv %s holds %d bytes", storage.LocalKVNodeStatusHeld, len(raw)))
	}
	return binary.BigEndian.Uint32(raw), raw[4:], true
}

func (s *Service) SetNodeStatusHeld(version uint32, status []byte) {
	s.mu.Lock()
	defer s.mu.Unlock()
	raw := append(binary.BigEndian.AppendUint32(nil, version), status...)
	if err := upsertLocalKV(context.Background(), s.q, storage.LocalKVNodeStatusHeld, raw); err != nil {
		panic(fmt.Sprintf("UpsertLocalKV %s: %v", storage.LocalKVNodeStatusHeld, err))
	}
}

func (s *Service) SetNodeID(id uint64) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := upsertLocalKV(context.Background(), s.q, storage.LocalKVNodeID, []byte(strconv.FormatUint(id, 10))); err != nil {
		panic(fmt.Sprintf("UpsertLocalKV %s: %v", storage.LocalKVNodeID, err))
	}
}

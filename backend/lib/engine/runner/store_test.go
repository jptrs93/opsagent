package runner

import (
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
)

const testInstanceID uint64 = 2

type fakeOperatorStore struct {
	mu       sync.Mutex
	status   apigen.InstanceStatus
	statuses []apigen.RunnerStatus
}

func (s *fakeOperatorStore) MustWriteInstanceStatus(instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.status.InstanceID == 0 {
		s.status.InstanceID = instanceID
	}
	if !f(&s.status) {
		return
	}
	if err := s.status.Validate(); err != nil {
		panic(err)
	}
	s.statuses = append(s.statuses, s.status.Runner.Value)
}

func (s *fakeOperatorStore) MustFetchScheduledSnapshotAndSubscribe(storage.InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func()) {
	return nil, make(chan []apigen.InstanceState), func() {}
}

func (s *fakeOperatorStore) runnerStatuses() []apigen.RunnerStatus {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := make([]apigen.RunnerStatus, len(s.statuses))
	copy(out, s.statuses)
	return out
}

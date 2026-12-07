package core

import (
	"bytes"
	"fmt"
	"log/slog"
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// nodeStatusSender states the status the reconciler reported of its
// reconciliation over a session, as writes of the operation group of the
// status of a node, one write at a time. held is the version the primary
// holds, which the snapshot of the session states, and it moves with each
// write the primary made. A session states the status once after its
// snapshot, and again whenever the reconciler reports another. The primary
// refuses the status it holds as unchanged, which the sender takes as held.
type nodeStatusSender struct {
	out    *outbox
	nodeID uint64
	status func() *apigen.NodeReportedStatus

	mu     sync.Mutex
	synced bool
	held   uint32
	// known is the encoding of the status the primary holds, and flight
	// that of the write that is not answered, with its number.
	known  []byte
	flight []byte
	seq    uint64
}

// snapshot takes the version the primary holds from a snapshot and states
// the status.
func (s *nodeStatusSender) snapshot(version uint32) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.held, s.synced = version, true
	s.state()
}

// changed states the status after the reconciler reported another.
func (s *nodeStatusSender) changed() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.state()
}

func (s *nodeStatusSender) state() {
	if !s.synced || s.flight != nil {
		return
	}
	status := s.status()
	if status == nil {
		return
	}
	stated := *status
	stated.NodeID = s.nodeID
	encoded := stated.Encode()
	if bytes.Equal(encoded, s.known) {
		return
	}
	write := apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_NODE_STATUS, Mutations: []apigen.Mutation{apigen.NodeReportedStatusMutationOf(s.held+1, stated)}}
	slog.InfoContext(s.out.ctx, fmt.Sprintf("stating the status of the node at version %d nodeVersion=%d failures=%d", s.held+1, stated.NodeVersion, len(stated.Failures)))
	seq, sent := s.out.stateWrite(write, nil)
	if sent {
		s.seq, s.flight = seq, encoded
	}
}

// answered takes the reply of the write in flight and reports whether the
// reply is of it. Any refusal but the one of a status the primary holds is
// an error that ends the session: the next session starts from the version
// its snapshot states.
func (s *nodeStatusSender) answered(reply *apigen.NodeWriteReply) (bool, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.flight == nil || reply.Seq != s.seq {
		return false, nil
	}
	flight := s.flight
	s.flight = nil
	if reply.Refused.Present {
		group := reply.Refused.Value.Rejection.Value.Group
		if group == nil || group.Rule != apigen.GroupRule_GROUP_RULE_UNCHANGED {
			return true, fmt.Errorf("the primary refused the status of the node at version %d: %+v", s.held+1, reply.Refused.Value.Rejection.Value)
		}
	} else {
		s.held++
	}
	s.known = flight
	s.state()
	return true, nil
}

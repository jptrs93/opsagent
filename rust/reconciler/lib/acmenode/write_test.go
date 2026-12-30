package acmenode

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

type stalePrimary struct {
	mu     sync.Mutex
	holder *Holder
	next   apigen.NodeAcmeAttempt
	writes []*apigen.WriteRequest
}

func (p *stalePrimary) Write(_ context.Context, write *apigen.WriteRequest) (*apigen.OperationError, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.writes = append(p.writes, write)
	if len(p.writes) > 1 {
		return nil, nil
	}
	p.holder.Set([]apigen.NodeAcmeAttempt{p.next}, true)
	return &apigen.OperationError{Rejection: apigen.OperationRejection{Value: apigen.OperationRejectionValueOneof{Stale: &apigen.Stale{}}}}, nil
}

func TestAFailureStatesItsReasonAndAStaleWriteIsMadeAgainOnTheNextAttempt(t *testing.T) {
	requested := apigen.AcmeIssuanceAttempt{ID: 4, Hostname: "app.example.com", Attempt: 1, Initiator: 1, State: apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED}
	posted := requested
	posted.State = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED
	holder := NewHolder()
	holder.Set([]apigen.NodeAcmeAttempt{{Attempt: requested, Version: 2}}, true)
	primary := &stalePrimary{holder: holder, next: apigen.NodeAcmeAttempt{Attempt: posted, Version: 3}}
	n := &Node{NodeID: 1, Holder: holder, Primary: primary}
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	n.fail(ctx, 4, RateLimited, errors.New("429 urn:ietf:params:acme:error:rateLimited: too many certificates"))
	if len(primary.writes) != 2 {
		t.Fatalf("the node made %d writes, want the stale one and one more", len(primary.writes))
	}
	for i, write := range primary.writes {
		m := write.Mutations[0]
		attempt := m.Body.Payload.Value.Value.AcmeIssuanceAttempt
		failure := attempt.Failure
		if write.OperationGroupID != apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT || m.Header.Version != uint32(i)+3 ||
			attempt.State != apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED || !failure.Present || failure.Value.Reason != 8 {
			t.Fatalf("write %d is %+v at version %d with the failure %+v, want a report of the failure 8 at version %d", i, write.OperationGroupID, m.Header.Version, failure, i+3)
		}
	}
}

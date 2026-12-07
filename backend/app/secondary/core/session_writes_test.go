package core

import (
	"context"
	"errors"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// The writes of a session share one numbering, so a report a node states
// while a write of statuses is unanswered takes the next number, and each
// answer reaches the one that stated its write. A node with no session
// states no write, and a write whose session ends is answered with an error.
func TestTheWritesOfASessionShareOneNumberingAndEachAnswerReachesItsWriter(t *testing.T) {
	f := newSenderFixture(t, filepath.Join(t.TempDir(), "secondary.db"))
	ctx, end := context.WithCancel(context.Background())
	defer end()
	out := &outbox{ch: make(chan *apigen.MsgToPrimary, 16), ctx: ctx}
	writes := &SessionWrites{}
	report := &apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT}
	if _, err := writes.Write(context.Background(), report); err == nil {
		t.Fatal("a node with no session stated a write")
	}
	writes.set(out)

	f.report(41, 1)
	sender := newStatusSender(out, f.store)
	sender.snapshot([]apigen.NodeInstance{held(41, 0)})
	type answer struct {
		refused *apigen.OperationError
		err     error
	}
	answers := make(chan answer, 1)
	state := func() {
		go func() {
			refused, err := writes.Write(context.Background(), report)
			answers <- answer{refused, err}
		}()
	}
	state()
	statuses, reported := <-out.ch, <-out.ch
	if w := statuses.Write.Value; w.Seq != 1 || w.Write.OperationGroupID != apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES {
		t.Fatalf("the first write of the session = %d of group %v", w.Seq, w.Write.OperationGroupID)
	}
	if w := reported.Write.Value; w.Seq != 2 || w.Write.OperationGroupID != report.OperationGroupID {
		t.Fatalf("the second write of the session = %d of group %v", w.Seq, w.Write.OperationGroupID)
	}

	stale := apigen.OperationError{Rejection: apigen.OperationRejection{Value: apigen.OperationRejectionValueOneof{Stale: &apigen.Stale{}}}}
	if !out.answered(&apigen.NodeWriteReply{Seq: 2, Refused: apigen.Some(stale)}) {
		t.Fatal("the answer of the report reached no writer")
	}
	if got := <-answers; got.err != nil || got.refused == nil || got.refused.Rejection.Value.Stale == nil {
		t.Fatalf("the report was answered with %+v, %v, want the stale refusal", got.refused, got.err)
	}
	made := &apigen.NodeWriteReply{Seq: 1}
	if out.answered(made) {
		t.Fatal("the answer of the statuses was taken as the answer of a report")
	}
	if err := sender.answered(made); err != nil {
		t.Fatalf("the answer of the statuses: %v", err)
	}

	state()
	if w := (<-out.ch).Write.Value; w.Seq != 3 {
		t.Fatalf("the third write of the session = %d", w.Seq)
	}
	end()
	if got := <-answers; !errors.Is(got.err, errSessionEnded) {
		t.Fatalf("a write whose session ended was answered with %+v, %v", got.refused, got.err)
	}
}

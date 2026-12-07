package projection

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestReadAcmeReadsAnAttemptWithItsVersion(t *testing.T) {
	tree := NewTree()
	attempt := func(id uint64, hostname string, state apigen.AcmeIssuanceState) apigen.AcmeIssuanceAttempt {
		return apigen.AcmeIssuanceAttempt{ID: id, Hostname: hostname, Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1}, State: state}
	}
	second := apigen.NodeAcmeAttempt{Attempt: attempt(8, "b.example.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED), Version: 1}
	first := apigen.NodeAcmeAttempt{Attempt: attempt(7, "a.example.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED), Version: 5}
	tree.Put(acmeAttemptPath("b.example.test", 8), second.Encode())
	tree.Put(acmeAttemptPath("a.example.test", 7), first.Encode())
	got, err := ReadAcme(tree)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 2 || got[0].Attempt.ID != 7 || got[0].Version != 5 || got[0].Attempt.State != first.Attempt.State || got[1].Attempt.ID != 8 || got[1].Version != 1 {
		t.Fatalf("attempts = %+v, want 7 at version 5 and then 8 at version 1", got)
	}
}

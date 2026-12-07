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

// A projection that a release up to v0.0.643 stored holds an attempt with no
// version, under another element of its hostname.
func TestReadAcmeReadsAnAttemptStoredWithNoVersion(t *testing.T) {
	tree := NewTree()
	attempt := apigen.AcmeIssuanceAttempt{ID: 7, Hostname: "a.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: 1, AnsweringNodes: []uint64{1},
		State:       apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED,
		Certificate: apigen.Some(apigen.AcmeIssuedCertificate{Secret: apigen.SecretRef{SecretID: 9, Version: 2}})}
	tree.Put(Path{BranchAcme, AcmeHostnameKey("a.example.test"), acmeAttemptsBare, 7}, attempt.Encode())
	got, err := ReadAcme(tree)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 || got[0].Attempt.ID != 7 || got[0].Version != 0 || got[0].Attempt.Certificate.Value.Secret.SecretID != 9 {
		t.Fatalf("attempts = %+v, want the stored attempt with its certificate and no version", got)
	}
}

package clusterhandler

import (
	"context"
	"errors"
	"net/netip"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeissue"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func TestAcmeReportsAreTakenFromTheNodeOfTheAttemptAlone(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	nodes.EnsurePrimaryNode(store, "primary", "primary-id", netip.MustParseAddr("10.0.0.1"), "")
	node := acceptTestSecondary(t, store, "secondary-id")
	other := acceptTestSecondary(t, store, "other-id")
	handler := New(store, nil, nil, nil, network.Prefix{}, nil, nil, nil)
	as := func(identifier string) apigen.Context {
		return apigen.Context{Ctx: context.WithValue(context.Background(), machineCtxKey{}, identifier)}
	}
	id, err := acmeissue.Create(context.Background(), store, time.Now(), acmeissue.NewAttempt{
		Hostname: "app.example.test", Attempt: 1, Method: apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, Initiator: node.ID, AnsweringNodes: []uint64{node.ID},
	})
	if err != nil {
		t.Fatal(err)
	}
	challenge := &apigen.ClusterAcmeChallengeRequest{AttemptID: id, Token: "token", KeyAuthorization: "token.k"}
	steps := []struct {
		name string
		call func() error
		want error
	}{
		{"a challenge from a node that is not enrolled", func() error { return handler.PostV1ClusterAcmeChallenge(as("stranger"), challenge) }, clusterForbiddenErr},
		{"a challenge from a node that is not the initiator", func() error { return handler.PostV1ClusterAcmeChallenge(as(other.Identifier), challenge) }, clusterForbiddenErr},
		{"a challenge on an unknown attempt", func() error {
			return handler.PostV1ClusterAcmeChallenge(as(node.Identifier), &apigen.ClusterAcmeChallengeRequest{AttemptID: id + 100, Token: "token", KeyAuthorization: "token.k"})
		}, acmeAttemptNotFoundErr},
		{"a challenge with no token", func() error {
			return handler.PostV1ClusterAcmeChallenge(as(node.Identifier), &apigen.ClusterAcmeChallengeRequest{AttemptID: id, KeyAuthorization: "token.k"})
		}, acmeChallengeRequiredErr},
		{"a ready report before a challenge is posted", func() error {
			return handler.PostV1ClusterAcmeReady(as(node.Identifier), &apigen.ClusterAcmeReadyRequest{AttemptID: id})
		}, acmeAttemptStateErr},
		{"the initiator's challenge", func() error { return handler.PostV1ClusterAcmeChallenge(as(node.Identifier), challenge) }, nil},
		{"the same challenge again", func() error { return handler.PostV1ClusterAcmeChallenge(as(node.Identifier), challenge) }, nil},
		{"another challenge", func() error {
			return handler.PostV1ClusterAcmeChallenge(as(node.Identifier), &apigen.ClusterAcmeChallengeRequest{AttemptID: id, Token: "other", KeyAuthorization: "other.k"})
		}, acmeAttemptStateErr},
		{"a ready report from a node that does not answer", func() error {
			return handler.PostV1ClusterAcmeReady(as(other.Identifier), &apigen.ClusterAcmeReadyRequest{AttemptID: id})
		}, clusterForbiddenErr},
		{"the ready report of the answering node", func() error {
			return handler.PostV1ClusterAcmeReady(as(node.Identifier), &apigen.ClusterAcmeReadyRequest{AttemptID: id})
		}, nil},
		{"a certificate that is no certificate", func() error {
			return handler.PostV1ClusterAcmeCertificate(as(node.Identifier), &apigen.ClusterAcmeCertificateRequest{AttemptID: id, ChainPem: []byte("x"), KeyPem: []byte("y")})
		}, acmeCertificateErr},
		{"a failure from another node", func() error {
			return handler.PostV1ClusterAcmeFailure(as(other.Identifier), &apigen.ClusterAcmeFailureRequest{AttemptID: id, Reason: "dns"})
		}, clusterForbiddenErr},
		{"the initiator's failure", func() error {
			return handler.PostV1ClusterAcmeFailure(as(node.Identifier), &apigen.ClusterAcmeFailureRequest{AttemptID: id, Reason: "dns"})
		}, nil},
		{"a failure on a closed attempt", func() error {
			return handler.PostV1ClusterAcmeFailure(as(node.Identifier), &apigen.ClusterAcmeFailureRequest{AttemptID: id, Reason: "dns"})
		}, acmeAttemptClosedErr},
	}
	if err := handler.PostV1ClusterAcmeChallenge(apigen.Context{Ctx: context.Background()}, challenge); err == nil {
		t.Fatal("a challenge from a connection with no machine identity was taken")
	}
	for _, step := range steps {
		if err := step.call(); !errors.Is(err, step.want) || (step.want == nil && err != nil) {
			t.Fatalf("%s: err = %v, want %v", step.name, err, step.want)
		}
	}
}

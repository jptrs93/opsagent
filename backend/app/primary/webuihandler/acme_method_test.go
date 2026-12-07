package webuihandler

import (
	"context"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeissue"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func acmeCertSource(method apigen.AcmeChallenge) apigen.Maybe[apigen.CertSource] {
	return apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Acme: &apigen.AcmeCertSource{Challenge: method}}})
}

func acmeRequest(spaceID, nodeID uint64, name string, routes ...apigen.Ingress) *deploymentCreateRequest {
	return &deploymentCreateRequest{
		SpaceID: spaceID, Name: name,
		Scheduling: apigen.DedicatedScheduling(false, nodeID),
		Spec:       remoteDeploymentSpec("nginx", apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: routes}),
	}
}

func httpsPath(hostname, path string, cert apigen.Maybe[apigen.CertSource]) apigen.Ingress {
	route := httpsIngress(hostname, 8080, cert)
	route.Config.Value.Https.PathPrefix = path
	return route
}

func TestEveryRouteOfAHostnameStatesOneAcmeMethod(t *testing.T) {
	const (
		http01    = apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01
		tlsAlpn01 = apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01
	)
	h, staging, node := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	refused := func(err error, hostname string) {
		t.Helper()
		if msg := displayOf(err); err == nil || !strings.Contains(msg, "ACME challenge method") || !strings.Contains(msg, hostname) {
			t.Fatalf("err = %v (%q), want a refusal that names %s", err, msg, hostname)
		}
	}

	_, err := h.deploymentsCreate(admin, acmeRequest(nodes.DefaultSpaceID, node.ID, "both",
		httpsPath("one.example.com", "/a", acmeCertSource(http01)), httpsPath("one.example.com", "/b", acmeCertSource(tlsAlpn01))))
	if !brokenLaw(err, apigen.LawNetworkingConfigAcmeMethodPerHostname) {
		t.Fatalf("two methods for one hostname in one deployment: err = %v, want %v", err, apigen.LawNetworkingConfigAcmeMethodPerHostname)
	}

	web, err := h.deploymentsCreate(admin, acmeRequest(nodes.DefaultSpaceID, node.ID, "web", httpsPath("app.example.com", "/", acmeCertSource(tlsAlpn01))))
	if err != nil {
		t.Fatalf("a TLS-ALPN-01 route: %v", err)
	}

	_, err = h.deploymentsCreate(admin, acmeRequest(staging.ID, node.ID, "api", httpsPath("app.example.com", "/api", acmeCertSource(http01))))
	refused(err, "app.example.com")
	_, err = h.deploymentsCreate(admin, acmeRequest(staging.ID, node.ID, "api", httpsPath("app.example.com", "/api", apigen.Maybe[apigen.CertSource]{})))
	refused(err, "app.example.com")
	api, err := h.deploymentsCreate(admin, acmeRequest(staging.ID, node.ID, "api", httpsPath("app.example.com", "/api", acmeCertSource(tlsAlpn01))))
	if err != nil {
		t.Fatalf("a second space with the same method: %v", err)
	}
	if _, err := h.deploymentsCreate(admin, acmeRequest(staging.ID, node.ID, "other", httpsPath("other.example.com", "/", acmeCertSource(http01)))); err != nil {
		t.Fatalf("another hostname with another method: %v", err)
	}

	update := func(method apigen.AcmeChallenge, path string) error {
		_, err := h.deploymentsUpdate(admin, &deploymentUpdateRequest{
			DeploymentID: api.Deployment.ID,
			Update: deploymentUpdateOneof{Spec: &specUpdate{Spec: remoteDeploymentSpec("nginx", apigen.NetworkingConfig{
				Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL, Ingress: []apigen.Ingress{httpsPath("app.example.com", path, acmeCertSource(method))}})}},
		})
		return err
	}
	refused(update(http01, "/api"), "app.example.com")
	if err := update(tlsAlpn01, "/v2"); err != nil {
		t.Fatalf("an update that keeps the method: %v", err)
	}

	moved, err := h.deploymentsMove(admin, &deploymentMoveRequest{DeploymentID: web.Deployment.ID, SpaceID: staging.ID})
	if err != nil {
		t.Fatalf("moving a deployment whose clone states the method its source stated: %v", err)
	}
	if moved.Deployment.SpaceID != staging.ID {
		t.Fatalf("moved deployment space = %d, want %d", moved.Deployment.SpaceID, staging.ID)
	}
}

func TestAUserSeesTheAttemptsOfHostnamesItsDeploymentsRoute(t *testing.T) {
	const http01 = apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01
	h, staging, node := newDomainPolicyHandler(t)
	admin, spaceAdmin, viewer := enforceCtx(1, false), enforceCtx(2, false), enforceCtx(3, false)
	if _, err := h.deploymentsCreate(admin, acmeRequest(nodes.DefaultSpaceID, node.ID, "web", httpsPath("app.example.com", "/", acmeCertSource(http01)))); err != nil {
		t.Fatal(err)
	}
	if _, err := h.deploymentsCreate(admin, acmeRequest(staging.ID, node.ID, "api", httpsPath("staging.example.com", "/", acmeCertSource(http01)))); err != nil {
		t.Fatal(err)
	}
	attempt := func(hostname string) uint64 {
		t.Helper()
		id, err := acmeissue.Create(context.Background(), h.Store, acmeissue.NewAttempt{Hostname: hostname, Attempt: 1, Method: http01, Initiator: node.ID, AnsweringNodes: []uint64{node.ID}})
		if err != nil {
			t.Fatal(err)
		}
		return id
	}
	app, stagingAttempt := attempt("app.example.com"), attempt("staging.example.com")
	seen := func(ctx apigen.Context) map[uint64]*apigen.CoreEntity {
		return visibleOpening(t, h, ctx)[apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT]
	}
	if got := seen(admin); got[app] == nil || got[stagingAttempt] == nil {
		t.Fatalf("a cluster admin sees %d attempts, want both", len(got))
	}
	if got := seen(spaceAdmin); len(got) != 1 || got[app] == nil {
		t.Fatalf("an admin of one space sees %d attempts, want the one of the hostname its deployment routes", len(got))
	}
	if got := seen(viewer); len(got) != 0 {
		t.Fatalf("a user that sees no deployment sees %d attempts", len(got))
	}

	stream := followAs(t, h, spaceAdmin)
	const kind = apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT
	if err := statetest.FailAcmeAttempt(h.Store, app, "dns"); err != nil {
		t.Fatal(err)
	}
	if msgs := stream.drain(); len(msgs) != 1 || len(foldMsg(msgs[0], kind)) != 1 || foldMsg(msgs[0], kind)[app] == nil {
		t.Fatalf("the write of an attempt the user sees was sent as %+v", msgs)
	}
	if err := statetest.FailAcmeAttempt(h.Store, stagingAttempt, "dns"); err != nil {
		t.Fatal(err)
	}
	if msgs := stream.drain(); len(msgs) != 0 {
		t.Fatalf("the write of an attempt of another space's hostname was sent: %+v", msgs)
	}
	stream.assertCurrent("after both reports")
}

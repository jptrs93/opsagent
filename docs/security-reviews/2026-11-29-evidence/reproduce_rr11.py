#!/usr/bin/env python3
"""Checks for RR-11 against the tree this file sits in, via a Go overlay; no source edits.

The ACME work of 1 December 2026 closes two of the three routes of RR-11. The
third follows the space domain policies, which is accepted position AP-3 since
methodology version 2 of the same day. A fix of the same day makes a policy
write read the version every instance still runs. The other reproductions in
this directory were run against v0.0.633 by reproduce.py and are not repeated
here.

Each log line says what a PASS means:
- CLOSED: a deployment cannot bind the certificate of a hostname as a secret.
- CLOSED: a secret a user writes under the old certificate name is not taken
  as the certificate of a hostname and is not given to a node.
- HOLDS: a domain policy that gives a hostname to one space refuses a route
  for it from another space at write time.
- ACCEPTED (AP-3): with no policy that says otherwise, a deployment of a
  second space that routes the hostname has the certificate delivered to its
  node.
- CLOSED: a policy that takes a hostname away is refused while an instance
  still runs a version that routes it, and accepted once that instance is
  final; the node is then no longer given the certificate.

Only temporary directories are used. Against v0.0.636 or earlier the tests do
not compile.
Run from a checkout that holds the ACME work:
  python3 docs/security-reviews/2026-11-29-evidence/reproduce_rr11.py
"""
import json
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]

BIND_TEST = r'''
package webuihandler

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeissue"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
)

func TestRecheckAcmeCertificateCannotBeBoundAsASecret(t *testing.T) {
	h, node := newSecretLocalityHandler(t)
	name := acmeissue.CertSecretName("app.example.test")
	if err := h.Secrets.SetInternal(name, []byte("chain and key")); err != nil {
		t.Fatal(err)
	}
	id, ok := secrets.IDByNameInSpace(h.Store.Queries(), 0, name)
	if !ok {
		t.Fatalf("the certificate secret %s is not in space 0", name)
	}
	_, err := h.deploymentsCreate(apigen.Context{}, &apigen.DeploymentCreateRequest{
		SpaceID: nodes.DefaultSpaceID, Name: "reader",
		Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec:       secretEnvSpec("nginx", apigen.ValueRef{ID: id, Version: 1}),
	})
	if !isSecretRefOutsideSpaceErr(err) {
		t.Fatalf("NOT CLOSED: a deployment bound the certificate of a hostname as a secret: err = %v (RR-11)", err)
	}
	t.Logf("CLOSED: the certificate of a hostname is the internal secret %s of space 0, and a deployment that binds it is refused at write time (RR-11, the bound secret)", name)
}

func TestRecheckADomainPolicyKeepsAHostnameToOneSpace(t *testing.T) {
	h, staging, node := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	createDomainPolicy(t, h, "staging-names", domainRule(true, allSpacesBut(staging.ID), exactDomains("app.example.test")))
	if _, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "squat", "app.example.test")); !errors.Is(err, deployments.IngressDomainNotAllowedErr) {
		t.Fatalf("REGRESSED: another space published a hostname a policy gives to one space: err = %v (AP-3)", err)
	}
	if _, err := h.deploymentsCreate(admin, publishRequest(staging.ID, node.ID, "web", "app.example.test")); err != nil {
		t.Fatalf("the space the policy names was refused its hostname: %v", err)
	}
	t.Logf("HOLDS: with a policy that denies app.example.test to every space but one, a route for it from another space is refused at write time, so no node takes the hostname or its certificate for that space (AP-3)")
}
'''

NODE_TEST = r'''
package acmeissue

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/spacedomainpolicies"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestRecheckAPlantedCertificateSecretIsNeitherAdoptedNorDelivered(t *testing.T) {
	m := newManagerFixture(t, "a", "b", "c")
	chain, key := testCertificate(t, "app.example.test", m.now.Add(-time.Hour), m.now.Add(80*24*time.Hour))
	planted, err := m.secrets.Create(legacyCertSecretPrefix+"app.example.test", append(chain, key...), 0, nodes.DefaultSpaceID, 0)
	if err != nil {
		t.Fatal(err)
	}
	m.publish("web", "app.example.test", http01, "b")
	m.reconcile()
	attempt := m.last("app.example.test")
	if attempt.State != stateRequested {
		t.Fatalf("NOT CLOSED: the planted secret was taken as the certificate of the hostname: attempt = %+v (RR-11)", attempt)
	}
	if err := m.register(attempt.ID, "b", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	if _, err := m.secrets.ResolveForNode(ctx, m.nodes["b"], []apigen.ValueRef{planted.Ref()}); !errors.Is(err, secrets.ErrNotNodeDependent) {
		t.Fatalf("NOT CLOSED: the publishing node was given the planted secret: err = %v (RR-11)", err)
	}
	ref := m.get(attempt.ID).Certificate.Value.Secret.Ref()
	if _, err := m.secrets.ResolveForNode(ctx, m.nodes["c"], []apigen.ValueRef{ref}); !errors.Is(err, secrets.ErrNotNodeDependent) {
		t.Fatalf("NOT CLOSED: a node that publishes no route of the hostname was given its certificate: err = %v (RR-11)", err)
	}
	t.Logf("CLOSED: a secret a user writes as acme.cert.<hostname> is not taken as the certificate and is not given to a node; a node receives the certificate the issued attempt names, and only while it publishes the hostname (RR-11, the planted secret)")
}

func TestRecheckASecondSpaceStillReceivesTheCertificateOfAHostname(t *testing.T) {
	m := newManagerFixture(t, "a", "b", "c")
	m.publish("web", "app.example.test", http01, "b")
	m.reconcile()
	attempt := m.last("app.example.test")
	if err := m.register(attempt.ID, "b", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatal(err)
	}
	spec := acmeSpec("app.example.test", http01)
	spec.Networking.Ingress[0].Config.Value.Https.PathPrefix = "/other"
	other := statetest.MustCreateDeploymentForNode(m.store, apigen.Context{}, 7, "other-space", m.nodes["c"], spec)
	statetest.CreateInstance(m.store, other.Deployment.ID, other.Meta.Version, m.nodes["c"], 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	ref := m.get(attempt.ID).Certificate.Value.Secret.Ref()
	values, err := m.secrets.ResolveForNode(context.Background(), m.nodes["c"], []apigen.ValueRef{ref})
	if err != nil || values[ref] == "" {
		t.Fatalf("no longer reproduces: the node of a second space's deployment was refused the certificate: err = %v (RR-11)", err)
	}
	t.Logf("ACCEPTED (AP-3): a deployment of space 7 routes app.example.test under another path prefix on another node, and that node is given the certificate and key the first space's hostname uses. The domain policies decide this, and this fixture writes none")
}

func TestRecheckAPolicyCannotTakeAwayAHostnameAnInstanceStillServes(t *testing.T) {
	m := newManagerFixture(t, "a", "b")
	if err := spacedomainpolicies.SeedDefault(m.store); err != nil {
		t.Fatal(err)
	}
	record, _ := m.publish("web", "app.example.test", http01, "b")
	m.reconcile()
	attempt := m.last("app.example.test")
	if err := m.register(attempt.ID, "b", "app.example.test", 90*24*time.Hour); err != nil {
		t.Fatal(err)
	}
	ref := m.get(attempt.ID).Certificate.Value.Secret.Ref()

	withoutRoute := statetest.NonEmptySpec()
	withoutRoute.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
	statetest.UpdateDeploymentSpec(m.store, apigen.Context{}, record.Deployment.ID, withoutRoute)
	deny := func() apigen.SpaceDomainPolicy {
		return apigen.SpaceDomainPolicy{Name: "taken-away", Rule: apigen.SpaceDomainRule{
			Effect: apigen.SpaceDomainEffect{Value: apigen.SpaceDomainEffectValueOneof{Deny: &apigen.SpaceDomainDeny{}}},
			Selector: apigen.SpaceDomainSelector{
				Spaces:  apigen.AuthzSpaceSelector{AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{Values: []uint64{}})},
				Domains: apigen.DomainSelector{ExactDomains: apigen.Some(apigen.DomainList{Values: []string{"app.example.test"}})},
			},
		}}
	}
	first := deny()
	if _, err := spacedomainpolicies.Create(m.store, 0, &first); !errors.Is(err, spacedomainpolicies.RoutesInUseErr) {
		t.Fatalf("NOT CLOSED: a policy took a hostname away while an instance still runs a version that routes it: err = %v (RR-11)", err)
	}
	for _, instance := range statetest.NonFinalInstances(m.store, record.Deployment.ID) {
		statetest.SetInstanceState(m.store, instance.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	}
	second := deny()
	if _, err := spacedomainpolicies.Create(m.store, 0, &second); err != nil {
		t.Fatalf("the policy was refused with no instance left on the version: %v", err)
	}
	m.reconcile()
	if _, err := m.secrets.ResolveForNode(context.Background(), m.nodes["b"], []apigen.ValueRef{ref}); err == nil {
		t.Fatalf("NOT CLOSED: the node was given the certificate of a hostname no version routes (RR-11)")
	}
	t.Logf("CLOSED: a policy that denies app.example.test is refused while an instance runs the older version that routes it, is accepted once that instance is final, and the node is then refused the certificate (RR-11, the version an instance still runs)")
}
'''


def main():
    head = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--", "backend"], cwd=ROOT, text=True).strip()
    if dirty:
        head += " plus uncommitted changes under backend/"
    with tempfile.TemporaryDirectory(prefix="opendeploy-recheck-overlay-") as temp:
        temp = pathlib.Path(temp)
        bind = temp / "bind_test.go"
        bind.write_text(BIND_TEST)
        node = temp / "node_test.go"
        node.write_text(NODE_TEST)
        overlay = temp / "overlay.json"
        overlay.write_text(json.dumps({"Replace": {
            str(ROOT / "backend/app/primary/webuihandler/security_recheck_20261201_rr11_test.go"): str(bind),
            str(ROOT / "backend/app/primary/domain/acmeissue/security_recheck_20261201_rr11_test.go"): str(node),
        }}))
        result = subprocess.run(
            ["go", "test", "-overlay", str(overlay), "-count=1", "-run", "^TestRecheck(AcmeCertificateCannotBeBoundAsASecret|ADomainPolicyKeepsAHostnameToOneSpace|APlantedCertificateSecretIsNeitherAdoptedNorDelivered|ASecondSpaceStillReceivesTheCertificateOfAHostname|APolicyCannotTakeAwayAHostnameAnInstanceStillServes)$", "-v",
             "./app/primary/webuihandler", "./app/primary/domain/acmeissue"],
            cwd=ROOT / "backend", text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    text = f"# RR-11 checks against {head} (each line says what a PASS means)\n{result.stdout}"
    (HERE / "rr11-checks.txt").write_text(text)
    print(text)


if __name__ == "__main__":
    main()

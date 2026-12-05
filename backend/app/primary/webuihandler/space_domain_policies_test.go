package webuihandler

import (
	"errors"
	"fmt"
	"slices"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/spacedomainpolicies"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func newDomainPolicyHandler(t *testing.T) (*Handler, *apigen.Space, *state.Node) {
	t.Helper()
	h, staging := newEnforcementTestHandler(t)
	// The Web UI of the primary holds port 443 of its node, so the
	// deployments that publish hostnames run on a worker.
	node := ensureTestNode(h.Store, "worker", "worker")
	return h, staging, node
}

func domainRule(deny bool, spaces apigen.AuthzSpaceSelector, domains apigen.DomainSelector) apigen.SpaceDomainRule {
	effect := apigen.SpaceDomainEffectValueOneof{Allow: &apigen.SpaceDomainAllow{}}
	if deny {
		effect = apigen.SpaceDomainEffectValueOneof{Deny: &apigen.SpaceDomainDeny{}}
	}
	return apigen.SpaceDomainRule{Effect: apigen.SpaceDomainEffect{Value: effect}, Selector: apigen.SpaceDomainSelector{Spaces: spaces, Domains: domains}}
}

func exactDomains(values ...string) apigen.DomainSelector {
	return apigen.DomainSelector{ExactDomains: apigen.Some(apigen.DomainList{Values: values})}
}

func allDomains() apigen.DomainSelector {
	return apigen.DomainSelector{AllDomainsExcluding: apigen.Some(apigen.DomainList{Values: []string{}})}
}

func allSpacesBut(ids ...uint64) apigen.AuthzSpaceSelector {
	return apigen.AuthzSpaceSelector{AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{Values: ids})}
}

func domainPolicyOf(u *apigen.BlockFrame) *apigen.SpaceDomainPolicy {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY)
	if m == nil {
		return nil
	}
	return m.entity.Value.SpaceDomainPolicy
}

func createDomainPolicy(t *testing.T, h *Handler, name string, rule apigen.SpaceDomainRule) *apigen.SpaceDomainPolicy {
	t.Helper()
	u, err := createEntity(h, enforceCtx(1, false), &apigen.SpaceDomainPolicy{Name: name, Rule: rule})
	if err != nil {
		t.Fatalf("creating domain policy %q: %v", name, err)
	}
	return domainPolicyOf(u)
}

func defaultDomainPolicy(t *testing.T, h *Handler) *apigen.SpaceDomainPolicy {
	t.Helper()
	rows, err := h.Queries.ListSpaceDomainPolicies(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	for _, row := range rows {
		if row.Value.Name == domainpolicy.DefaultName {
			return &row.Value
		}
	}
	t.Fatal("the default domain policy is missing")
	return nil
}

func setDomainPolicyDisabled(h *Handler, p *apigen.SpaceDomainPolicy, disabled bool) error {
	next := *p
	next.Disabled = disabled
	_, err := updateEntity(h, enforceCtx(1, false), &next)
	return err
}

func publishRequest(spaceID, nodeID uint64, name, hostname string) *deploymentCreateRequest {
	return &deploymentCreateRequest{
		SpaceID: spaceID, Name: name,
		Scheduling: apigen.DedicatedScheduling(false, nodeID),
		Spec: remoteDeploymentSpec("nginx", apigen.NetworkingConfig{
			Mode:    apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL,
			Ingress: []apigen.Ingress{tlsPassthroughIngressOnPort(hostname, 5432, 8443)},
		}),
	}
}

func displayOf(err error) string {
	var apiErr apigen.ApiErr
	if errors.As(err, &apiErr) {
		return apiErr.DisplayErr
	}
	return ""
}

func TestDefaultDomainPolicySeededOnce(t *testing.T) {
	h, _, _ := newDomainPolicyHandler(t)
	p := defaultDomainPolicy(t, h)
	if p.Disabled || p.Rule.Effect.Value.Allow == nil {
		t.Fatalf("default policy = %+v, want an enabled allow", p)
	}
	if rows, _ := h.Queries.ListSpaceDomainPolicies(t.Context()); len(rows) != 1 {
		t.Fatalf("a second seed left %d policies, want 1", len(rows))
	}
	if err := deleteEntity(h, enforceCtx(1, false), spaceDomainPolicyEntity, p.ID); err != nil {
		t.Fatalf("deleting the default with nothing published: %v", err)
	}
	if rows, _ := h.Queries.ListSpaceDomainPolicies(t.Context()); len(rows) != 0 {
		t.Fatalf("the deleted default was seeded again: %d policies", len(rows))
	}
}

func TestDomainPolicyDenyRefusesTheSave(t *testing.T) {
	h, staging, node := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	createDomainPolicy(t, h, "staging-names", domainRule(true, allSpacesBut(staging.ID), exactDomains("*.example.com", "example.com")))

	for _, hostname := range []string{"example.com", "api.example.com", "a.b.example.com"} {
		_, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "squat", hostname))
		if !errors.Is(err, deployrules.IngressDomainNotAllowedErr) {
			t.Fatalf("global space publishing %s: err = %v, want IngressDomainNotAllowedErr", hostname, err)
		}
		if msg := displayOf(err); !strings.Contains(msg, `"staging-names"`) || !strings.Contains(msg, hostname) {
			t.Fatalf("refusal %q does not name the policy and hostname", msg)
		}
	}
	if _, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "other", "notexample.com")); err != nil {
		t.Fatalf("a name the deny does not cover was refused: %v", err)
	}
	if _, err := h.deploymentsCreate(admin, publishRequest(staging.ID, node.ID, "web", "api.example.com")); err != nil {
		t.Fatalf("the excluded space was refused its own name: %v", err)
	}
}

func TestNoAllowRefusesIngressButNotHostNetworking(t *testing.T) {
	h, _, node := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	if err := setDomainPolicyDisabled(h, defaultDomainPolicy(t, h), true); err != nil {
		t.Fatalf("disabling the default with nothing published: %v", err)
	}
	_, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "web", "web.example.com"))
	if !errors.Is(err, deployrules.IngressDomainNotAllowedErr) || !strings.Contains(displayOf(err), "no domain policy allows it") {
		t.Fatalf("publishing with no enabled allow: err = %v (%q)", err, displayOf(err))
	}
	if _, err := h.deploymentsCreate(admin, &deploymentCreateRequest{
		SpaceID: nodes.DefaultSpaceID, Name: "plain", Scheduling: apigen.DedicatedScheduling(false, node.ID),
		Spec: remoteDeploymentSpec("nginx", hostNetworking()),
	}); err != nil {
		t.Fatalf("a deployment without ingress was refused: %v", err)
	}
}

func TestDomainPolicyWritesKeepStoredRoutesAllowed(t *testing.T) {
	h, staging, node := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	if _, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "db", "db.example.com")); err != nil {
		t.Fatalf("publishing under the default: %v", err)
	}
	def := defaultDomainPolicy(t, h)
	stranding := func(what string, err error) {
		t.Helper()
		if !errors.Is(err, laws.SpaceDomainPolicyRoutesInUseErr) {
			t.Fatalf("%s: err = %v, want RoutesInUseErr", what, err)
		}
		if msg := displayOf(err); !strings.Contains(msg, "db.example.com") || !strings.Contains(msg, `"db"`) || !strings.Contains(msg, `"global"`) {
			t.Fatalf("%s: refusal %q does not name the hostname, deployment and space", what, msg)
		}
	}

	_, err := createEntity(h, admin, &apigen.SpaceDomainPolicy{Name: "lock", Rule: domainRule(true, allSpacesBut(staging.ID), exactDomains("*.example.com"))})
	stranding("a deny over a published name", err)
	stranding("disabling the only allow", setDomainPolicyDisabled(h, def, true))
	stranding("deleting the only allow", deleteEntity(h, admin, spaceDomainPolicyEntity, def.ID))
	narrowed := def.Rule
	narrowed.Selector.Spaces = exactSpaces(staging.ID)
	_, err = updateEntity(h, admin, &apigen.SpaceDomainPolicy{ID: def.ID, Name: def.Name, Rule: narrowed})
	stranding("narrowing the only allow", err)
	if rows, _ := h.Queries.ListSpaceDomainPolicies(t.Context()); len(rows) != 1 || rows[0].Value.Disabled {
		t.Fatalf("a refused write changed the policies: %+v", rows)
	}

	createDomainPolicy(t, h, "db-name", domainRule(false, exactSpaces(nodes.DefaultSpaceID), exactDomains("db.example.com")))
	if err := setDomainPolicyDisabled(h, def, true); err != nil {
		t.Fatalf("disabling the default once another allow covers the route: %v", err)
	}
	if _, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "other", "other.example.com")); !errors.Is(err, deployrules.IngressDomainNotAllowedErr) {
		t.Fatalf("a name outside the remaining allow: err = %v, want IngressDomainNotAllowedErr", err)
	}
}

func TestDomainPolicyWriteReadsTheVersionAnInstanceStillRuns(t *testing.T) {
	h, staging, node := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	record, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "db", "db.example.com"))
	if err != nil {
		t.Fatal(err)
	}
	old := statetest.CreateInstance(h.Store, record.Deployment.ID, record.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	withoutRoute := remoteDeploymentSpec("nginx", apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL})
	statetest.UpdateDeploymentSpec(h.Store, apigen.Context{}, record.Deployment.ID, &withoutRoute)

	lock := &apigen.SpaceDomainPolicy{Name: "lock", Rule: domainRule(true, allSpacesBut(staging.ID), exactDomains("db.example.com"))}
	_, err = createEntity(h, admin, lock)
	if !errors.Is(err, laws.SpaceDomainPolicyRoutesInUseErr) {
		t.Fatalf("a deny over a hostname an instance still serves: err = %v, want RoutesInUseErr", err)
	}
	if msg := displayOf(err); !strings.Contains(msg, "db.example.com") || !strings.Contains(msg, fmt.Sprintf("version %d", record.Version())) {
		t.Fatalf("refusal %q does not name the hostname and the version the instance runs", msg)
	}

	statetest.SetInstanceState(h.Store, old.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	if _, err := createEntity(h, admin, lock); err != nil {
		t.Fatalf("the deny once no instance runs the version: %v", err)
	}
}

func TestSpaceMoveChecksTheDestinationSpace(t *testing.T) {
	h, staging, node := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	cfg, err := h.deploymentsCreate(admin, publishRequest(nodes.DefaultSpaceID, node.ID, "db", "db.example.com"))
	if err != nil {
		t.Fatalf("publishing under the default: %v", err)
	}
	createDomainPolicy(t, h, "global-only", domainRule(true, allSpacesBut(nodes.DefaultSpaceID), exactDomains("db.example.com")))
	refusals := moveRefusals(t, h, admin, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, cfg.Deployment.ID, staging.ID)
	if _, refused := refusals[deployrules.IngressDomainNotAllowedErr.InternalErr]; !refused {
		t.Fatalf("moving a published hostname into a denied space: refusals = %v, want %s", refusals, deployrules.IngressDomainNotAllowedErr.InternalErr)
	}
}

func TestDomainPolicyValidation(t *testing.T) {
	h, staging, _ := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	create := func(name string, rule apigen.SpaceDomainRule) error {
		_, err := createEntity(h, admin, &apigen.SpaceDomainPolicy{Name: name, Rule: rule})
		return err
	}
	if err := create("", domainRule(false, allSpacesBut(), allDomains())); !errors.Is(err, laws.SpaceDomainPolicyInvalidErr) {
		t.Fatalf("empty name: err = %v, want InvalidErr", err)
	}
	if err := create("bad", domainRule(false, allSpacesBut(), exactDomains("not a host"))); !errors.Is(err, laws.SpaceDomainPolicyInvalidErr) {
		t.Fatalf("bad hostname: err = %v, want InvalidErr", err)
	}
	if err := create("bad", apigen.SpaceDomainRule{Selector: apigen.SpaceDomainSelector{Spaces: allSpacesBut(), Domains: allDomains()}}); !errors.Is(err, laws.SpaceDomainPolicyInvalidErr) {
		t.Fatalf("no effect: err = %v, want InvalidErr", err)
	}
	if err := create("ghost", domainRule(false, exactSpaces(999), allDomains())); !errors.Is(err, laws.SpaceDomainPolicySpaceNotFoundErr) {
		t.Fatalf("unknown space: err = %v, want SpaceNotFoundErr", err)
	}
	if err := create(domainpolicy.DefaultName, domainRule(false, allSpacesBut(), allDomains())); !errors.Is(err, laws.SpaceDomainPolicyDuplicateNameErr) {
		t.Fatalf("duplicate name: err = %v, want DuplicateNameErr", err)
	}

	normal := domainRule(false, exactSpaces(nodes.DefaultSpaceID, staging.ID), exactDomains("a.example.com", "b.example.com"))
	if err := create(" team ", normal); !errors.Is(err, laws.SpaceDomainPolicyInvalidErr) {
		t.Fatalf("a name with surrounding space: err = %v, want InvalidErr", err)
	}
	if err := create("team", domainRule(false, exactSpaces(staging.ID, nodes.DefaultSpaceID, staging.ID), normal.Selector.Domains)); !errors.Is(err, laws.SpaceDomainPolicyInvalidErr) {
		t.Fatalf("spaces that are not sorted without duplicates: err = %v, want InvalidErr", err)
	}
	if err := create("team", domainRule(false, normal.Selector.Spaces, exactDomains("B.Example.com.", "a.example.com", "b.example.com"))); !errors.Is(err, laws.SpaceDomainPolicyInvalidErr) {
		t.Fatalf("domains that are not canonical names: err = %v, want InvalidErr", err)
	}
	created := createDomainPolicy(t, h, "team", normal)
	if got := created.Rule.Selector.Spaces.ExactSpaces.Value.Values; created.Name != "team" || !slices.Equal(got, []uint64{nodes.DefaultSpaceID, staging.ID}) {
		t.Fatalf("created %q with spaces %v, want the policy as it was stated", created.Name, got)
	}
	if got := created.Rule.Selector.Domains.ExactDomains.Value.Values; !slices.Equal(got, []string{"a.example.com", "b.example.com"}) {
		t.Fatalf("domains = %v, want them as they were stated", got)
	}

	read := spacedomainpolicies.ByID(h.Queries, created.ID).Meta.Authorship.Version
	if _, err := updateEntityAt(h, admin, read+1, &apigen.SpaceDomainPolicy{ID: created.ID, Name: "team", Disabled: true, Rule: created.Rule}); err != nil {
		t.Fatalf("update that states the next version: %v", err)
	}
	if _, err := updateEntityAt(h, admin, read+1, &apigen.SpaceDomainPolicy{ID: created.ID, Name: "team", Rule: created.Rule}); !errors.Is(err, WriteVersionConflictErr) {
		t.Fatalf("update that states a stale version: err = %v, want WriteVersionConflictErr", err)
	}
}

func TestDomainPolicyAccess(t *testing.T) {
	h, _, _ := newDomainPolicyHandler(t)
	admin, agent, spaceop := enforceCtx(1, false), enforceCtx(1, true), enforceCtx(2, false)
	def := defaultDomainPolicy(t, h)
	rule := domainRule(false, allSpacesBut(), exactDomains("a.example.com"))

	for name, ctx := range map[string]apigen.Context{"space admin": spaceop, "agent session": agent} {
		if _, err := createEntity(h, ctx, &apigen.SpaceDomainPolicy{Name: "mine", Rule: rule}); !errors.Is(err, AccessDeniedErr) {
			t.Fatalf("%s create: err = %v, want AccessDeniedErr", name, err)
		}
		if _, err := updateEntity(h, ctx, &apigen.SpaceDomainPolicy{ID: def.ID, Name: def.Name, Disabled: true, Rule: def.Rule}); !errors.Is(err, laws.SpaceDomainPolicyNotFoundErr) {
			t.Fatalf("%s update: err = %v, want NotFoundErr", name, err)
		}
		if err := deleteEntity(h, ctx, spaceDomainPolicyEntity, def.ID); !errors.Is(err, laws.SpaceDomainPolicyNotFoundErr) {
			t.Fatalf("%s delete: err = %v, want NotFoundErr", name, err)
		}
		if seen := visibleOpening(t, h, ctx)[apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY]; len(seen) != 0 {
			t.Fatalf("%s sees %d domain policies in the stream", name, len(seen))
		}
	}
	if seen := visibleOpening(t, h, admin)[apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY]; len(seen) != 1 {
		t.Fatalf("the cluster admin sees %d domain policies, want 1", len(seen))
	}
	if err := deleteEntity(h, admin, spaceDomainPolicyEntity, 999); !errors.Is(err, laws.SpaceDomainPolicyNotFoundErr) {
		t.Fatalf("deleting an unknown policy: err = %v, want NotFoundErr", err)
	}
}

func TestSpaceDeleteRefusedWhileADomainPolicyNamesIt(t *testing.T) {
	h, staging, _ := newDomainPolicyHandler(t)
	admin := enforceCtx(1, false)
	p := createDomainPolicy(t, h, "staging-names", domainRule(false, exactSpaces(staging.ID), exactDomains("a.example.com")))
	err := deleteEntity(h, admin, spaceEntity, staging.ID)
	if msg := displayOf(err); !strings.Contains(msg, "1 domain policy") {
		t.Fatalf("space delete: err = %v (%q), want it to name the domain policy", err, msg)
	}
	if err := deleteEntity(h, admin, spaceDomainPolicyEntity, p.ID); err != nil {
		t.Fatalf("deleting the policy: %v", err)
	}
	if err := deleteEntity(h, admin, spaceEntity, staging.ID); err != nil {
		t.Fatalf("space delete once nothing names it: %v", err)
	}
}

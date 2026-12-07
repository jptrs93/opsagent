package webuihandler

import (
	"context"
	"errors"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/grants"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// newEnforcementTestHandler wires enough of a Handler for authz enforcement to
// be live, with three users: 1 = cluster_admin, 2 = space_admin of the default
// space, 3 = view-only on configs in the default space. A "staging" space is
// created so tests have somewhere users 2 and 3 cannot see.
func newEnforcementTestHandler(t *testing.T) (*Handler, *apigen.Space) {
	t.Helper()
	dir := t.TempDir()
	store := statetest.Open(filepath.Join(dir, "primary.db"))
	t.Cleanup(func() { store.Close() })
	secretManager, err := secrets.Initialize(dir, store)
	if err != nil {
		t.Fatalf("secrets.Initialize: %v", err)
	}
	configService, err := systemconfig.InitializeService(store, *systemconfig.Default(systemconfig.DefaultInitial()))
	if err != nil {
		t.Fatalf("systemconfig.InitializeService: %v", err)
	}
	authzService := grants.Open(store)
	for id, name := range map[uint64]string{1: "admin", 2: "spaceop", 3: "viewer"} {
		statetest.WriteUser(store, &apigen.User{ID: id, Name: apigen.Some(name)})
	}
	if _, err := seedGrant(store, clusterAdminGrant(1)); err != nil {
		t.Fatalf("seed admin grant: %v", err)
	}
	if _, err := seedGrant(store, templateGrant(2, authz.SpaceAdminTemplateID, spaceBinding(1, nodes.DefaultSpaceID))); err != nil {
		t.Fatalf("seed space_admin grant: %v", err)
	}
	if _, err := seedGrant(store, ruleGrant(3, allowRule(apigen.AuthzSelector{
		Permissions: exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
		Spaces:      exactSpaces(nodes.DefaultSpaceID),
		EntityTypes: exactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE),
		EntityRefs:  allEntityRefs(),
	}))); err != nil {
		t.Fatalf("seed viewer grant: %v", err)
	}
	staging, err := seedSpace(store, "staging")
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	h := &Handler{Store: store, Queries: store.Queries(), Secrets: secretManager, SystemConfig: configService, Authz: authzService}
	return h, staging
}

func enforceCtx(userID uint64, delegated bool) apigen.Context {
	return apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: userID}, Delegated: delegated}
}

func TestEnforcementConfigsBySpace(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin, spaceop, viewer := enforceCtx(1, false), enforceCtx(2, false), enforceCtx(3, false)

	hidden, err := h.plainValuesCreate(admin, staging.ID, 0, "staging.conf", "a")
	if err != nil {
		t.Fatalf("admin create in staging: %v", err)
	}
	granted, err := h.plainValuesCreate(admin, nodes.DefaultSpaceID, 0, "app.conf", "b")
	if err != nil {
		t.Fatalf("admin create in default space: %v", err)
	}

	if _, err := h.plainValuesCreate(spaceop, staging.ID, 0, "denied.conf", "x"); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("space-limited create in staging: got %v, want AccessDeniedErr", err)
	}
	if _, err := h.plainValuesCreate(spaceop, nodes.DefaultSpaceID, 0, "allowed.conf", "y"); err != nil {
		t.Fatalf("space-limited create in the default space: %v", err)
	}

	listed := visibleOpening(t, h, spaceop)[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE]
	for _, item := range listed {
		if item.Value.PlainValue.SpaceID != nodes.DefaultSpaceID {
			t.Fatalf("space-limited list leaked config %q from space %d", item.Value.PlainValue.Fs.Key, item.Value.PlainValue.SpaceID)
		}
	}
	if len(listed) != 2 {
		t.Fatalf("expected the 2 default-space configs, got %d", len(listed))
	}

	// Entities outside the caller's view read as absent, not forbidden.
	if _, err := h.plainValuesChange(spaceop, hidden.PlainValueID, func(p *apigen.PlainValue) { p.Fs.Key = "sneaky.conf" }); !errors.Is(err, PlainValueNotFoundErr) {
		t.Fatalf("rename of hidden config: got %v, want PlainValueNotFoundErr", err)
	}
	if _, err := h.plainValuesChange(spaceop, granted.PlainValueID, func(p *apigen.PlainValue) { p.Fs.Key = "renamed.conf" }); err != nil {
		t.Fatalf("rename in granted space: %v", err)
	}
	// A viewable entity without the requested verb reads as forbidden.
	if _, err := h.plainValuesChange(viewer, granted.PlainValueID, func(p *apigen.PlainValue) { p.Fs.Key = "viewer.conf" }); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("view-only rename: got %v, want AccessDeniedErr", err)
	}
}

func TestEnforcementSpaces(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin, spaceop := enforceCtx(1, false), enforceCtx(2, false)

	if _, err := h.spacesCreate(spaceop, "rogue"); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("space-limited space create: got %v, want AccessDeniedErr", err)
	}
	if _, err := updateEntity(h, spaceop, &apigen.Space{ID: staging.ID, Name: "hidden"}); !errors.Is(err, SpaceNotFoundErr) {
		t.Fatalf("update of hidden space: got %v, want SpaceNotFoundErr", err)
	}
	if err := deleteEntity(h, spaceop, spaceEntity, staging.ID); !errors.Is(err, SpaceNotFoundErr) {
		t.Fatalf("delete of hidden space: got %v, want SpaceNotFoundErr", err)
	}
	if _, err := updateEntity(h, admin, &apigen.Space{ID: staging.ID, Name: "staging2"}); err != nil {
		t.Fatalf("admin space update: %v", err)
	}
}

func TestEnforcementDelegated(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin, agent := enforceCtx(1, false), enforceCtx(1, true)

	// cluster_admin's delegable rule excludes space 0 entirely, so cluster-level
	// operations are human-only even for a fully privileged agent.
	settings := h.SystemConfig.Snapshot().Settings
	settings.HttpsWeb.AcmeEmail = systemconfig.StringLiteral("ops@example.com")
	if _, err := h.clusterSettingsUpdate(agent, &settings); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("delegated cluster settings update: got %v, want AccessDeniedErr", err)
	}
	if _, err := h.plainValuesCreate(agent, nodes.DefaultSpaceID, 0, "agent.conf", "x"); err != nil {
		t.Fatalf("delegated create in default space: %v", err)
	}

	// Secrets sit in their own delegable rule that grants view and create and
	// nothing else. An operator's secret is therefore visible to the agent, but
	// touching its value comes back forbidden.
	meta, err := h.Secrets.Create("db_password", []byte("hunter2"), apigen.UserAuthor(1), nodes.DefaultSpaceID, 0)
	if err != nil {
		t.Fatalf("Secrets.Create: %v", err)
	}
	stored, ok := secrets.Get(h.Store.Queries(), meta.SecretID)
	if !ok || len(statetest.ValueVersions(h.Store, stored)) == 0 {
		t.Fatalf("secret missing after create: %+v", stored)
	}
	agentList := visibleOpening(t, h, agent)[apigen.CoreEntityType_CORE_ENTITY_SECRET]
	if len(agentList) != 1 || agentList[meta.SecretID] == nil {
		t.Fatalf("delegated list should show the operator's secret meta, got %+v", agentList)
	}
	first := statetest.ValueVersions(h.Store, stored)[len(statetest.ValueVersions(h.Store, stored))-1].Ref
	if _, err := h.PostV1SecretsReveal(agent, &apigen.SecretRevealRequest{SecretID: first.ID, Version: first.Version}); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("delegated reveal: got %v, want AccessDeniedErr", err)
	}
	// The certificate check answers what the value holds, so it needs reveal.
	checkCert := &apigen.SecretCertificateCheckRequest{SecretID: first.ID, Version: first.Version, Hostname: "app.example.com"}
	if _, err := h.PostV1SecretsCheckCertificate(agent, checkCert); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("delegated certificate check: got %v, want AccessDeniedErr", err)
	}
	if check, err := h.PostV1SecretsCheckCertificate(admin, checkCert); err != nil || check.Result != apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_NOT_A_CERTIFICATE_AND_KEY || check.NotAfter.Present {
		t.Fatalf("certificate check of a password: %+v, %v, want not a certificate and key", check, err)
	}
	if _, err := h.secretsSet(agent, &secretSetRequest{SecretID: meta.SecretID, Value: []byte("x")}); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("delegated set: got %v, want AccessDeniedErr", err)
	}
	if err := deleteEntity(h, agent, secretEntity, meta.SecretID); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("delegated delete: got %v, want AccessDeniedErr", err)
	}
	// Supplying the value on create is a read in disguise — it needs reveal on
	// top of create, which the delegable rule withholds.
	if _, err := h.secretsCreate(agent, &secretCreateRequest{Key: "agent_supplied", SpaceID: nodes.DefaultSpaceID, Value: []byte("known")}); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("delegated value-supplied create: got %v, want AccessDeniedErr", err)
	}
	if _, err := h.secretsCreate(admin, &secretCreateRequest{Key: "admin_supplied", SpaceID: nodes.DefaultSpaceID, Value: []byte("known")}); err != nil {
		t.Fatalf("admin value-supplied create: %v", err)
	}
	revealed, err := h.PostV1SecretsReveal(admin, &apigen.SecretRevealRequest{SecretID: first.ID, Version: first.Version})
	if err != nil {
		t.Fatalf("admin reveal: %v", err)
	}
	if string(revealed.Value) != "hunter2" {
		t.Fatalf("revealed value = %q", revealed.Value)
	}

	// What the agent can do is mint one, which is a value it never sees either.
	minted, err := h.secretsGenerate(agent, &apigen.SecretGenerateRequest{
		Key:     "agent_minted",
		SpaceID: nodes.DefaultSpaceID,
		Spec:    apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{Length: 32}},
	})
	if err != nil {
		t.Fatalf("delegated generate: %v", err)
	}
	if len(statetest.ValueVersions(h.Store, minted)) != 1 {
		t.Fatalf("generate returned %d versions, want 1", len(statetest.ValueVersions(h.Store, minted)))
	}
	if _, err := h.PostV1SecretsReveal(agent, &apigen.SecretRevealRequest{SecretID: minted.SecretID, Version: statetest.ValueVersions(h.Store, minted)[0].Version}); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("delegated reveal of its own secret: got %v, want AccessDeniedErr", err)
	}
}

// The logs of the agent and of the proxy of a node are read by the node and
// its component, and need view_logs on the node; a permission on the
// deployments of space 0 does not open them.
func TestEnforcementTheLogsOfANodeNeedViewLogsOnTheNode(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	node := ensureTestNode(h.Store, "primary", "primary")
	grantRule := func(userID uint64, entity apigen.AuthzEntityKind) {
		t.Helper()
		if _, err := seedGrant(h.Store, ruleGrant(userID, allowRule(apigen.AuthzSelector{
			Permissions: exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS),
			Spaces:      exactSpaces(0),
			EntityTypes: exactEntityTypes(entity),
			EntityRefs:  allEntityRefs(),
		}))); err != nil {
			t.Fatalf("grant %v to user %d: %v", entity, userID, err)
		}
	}
	statetest.WriteUser(h.Store, &apigen.User{ID: 4, Name: apigen.Some("deploylogs")})
	statetest.WriteUser(h.Store, &apigen.User{ID: 5, Name: apigen.Some("nodelogs")})
	grantRule(4, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT)
	grantRule(5, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE)

	query := func(user uint64, component apigen.NodeComponent, nodeID uint64) (*apigen.LogQueryRequest, uint64, error) {
		req := &apigen.LogQueryRequest{NodeComponent: component, TargetNodeID: nodeID}
		got, err := h.logQueryTargetNode(enforceCtx(user, false), req)
		return req, got, err
	}
	for _, c := range []struct {
		component  apigen.NodeComponent
		deployment uint64
	}{{apigen.NodeComponent_NODE_COMPONENT_AGENT, 0}, {apigen.NodeComponent_NODE_COMPONENT_NET, 1}} {
		if req, got, err := query(1, c.component, node.ID); err != nil || got != node.ID || req.DeploymentID != c.deployment {
			t.Fatalf("admin, %v: node %d, deployment %d, %v", c.component, got, req.DeploymentID, err)
		}
		if req, got, err := query(5, c.component, node.ID); err != nil || got != node.ID || req.DeploymentID != c.deployment {
			t.Fatalf("view_logs on nodes, %v: node %d, deployment %d, %v", c.component, got, req.DeploymentID, err)
		}
		if _, _, err := query(4, c.component, node.ID); !errors.Is(err, deployrules.NotFoundErr) {
			t.Fatalf("view_logs on the deployments of space 0, %v: got %v, want NotFoundErr", c.component, err)
		}
		if _, _, err := query(2, c.component, node.ID); !errors.Is(err, deployrules.NotFoundErr) {
			t.Fatalf("space_admin of the default space, %v: got %v, want NotFoundErr", c.component, err)
		}
	}
	if _, _, err := query(1, apigen.NodeComponent_NODE_COMPONENT_AGENT, 0); !errors.Is(err, MissingKeyErr) {
		t.Fatalf("a component with no node: got %v, want MissingKeyErr", err)
	}
	req := &apigen.LogQueryRequest{NodeComponent: apigen.NodeComponent_NODE_COMPONENT_NET, TargetNodeID: node.ID, DeploymentID: 7}
	if _, err := h.logQueryTargetNode(enforceCtx(1, false), req); !errors.Is(err, MissingKeyErr) {
		t.Fatalf("a component with a deployment: got %v, want MissingKeyErr", err)
	}

	metrics := func(user uint64, component apigen.NodeComponent) (*apigen.MetricsQueryRequest, []uint64, error) {
		req := &apigen.MetricsQueryRequest{NodeComponent: component, TargetNodeID: node.ID}
		got, err := h.metricsQueryNodes(enforceCtx(user, false), req)
		return req, got, err
	}
	for _, user := range []uint64{1, 5} {
		if req, got, err := metrics(user, apigen.NodeComponent_NODE_COMPONENT_NET); err != nil || len(got) != 1 || got[0] != node.ID || req.DeploymentID != 1 {
			t.Fatalf("the metrics of the proxy for user %d: nodes %v, deployment %d, %v", user, got, req.DeploymentID, err)
		}
	}
	for _, user := range []uint64{2, 4} {
		if _, _, err := metrics(user, apigen.NodeComponent_NODE_COMPONENT_NET); !errors.Is(err, deployrules.NotFoundErr) {
			t.Fatalf("the metrics of the proxy for user %d: got %v, want NotFoundErr", user, err)
		}
	}
	if _, _, err := metrics(1, apigen.NodeComponent_NODE_COMPONENT_AGENT); !errors.Is(err, MissingKeyErr) {
		t.Fatalf("the metrics of the agent: got %v, want MissingKeyErr, as the node metrics hold them", err)
	}
}

func TestEnforcementStreamFiltering(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)

	hidden, err := h.plainValuesCreate(admin, staging.ID, 0, "staging.conf", "a")
	if err != nil {
		t.Fatalf("create in staging: %v", err)
	}
	visible, err := h.plainValuesCreate(admin, nodes.DefaultSpaceID, 0, "app.conf", "b")
	if err != nil {
		t.Fatalf("create in default space: %v", err)
	}

	states, initial := openTestEventStream(t, h, 2)
	fold := foldOpening(initial)
	if plainValues := fold[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE]; len(plainValues) != 1 || plainValues[visible.PlainValueID] == nil {
		t.Fatalf("initial configs = %+v, want only the default-space config", plainValues)
	}
	if fold[apigen.CoreEntityType_CORE_ENTITY_SPACE][staging.ID] != nil {
		t.Fatal("staging space leaked into a space-limited stream")
	}
	if grants := fold[apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT]; len(grants) != 2 {
		t.Fatalf("user 2 holds its own grant and the builtin grant, got %+v", grants)
	}
	for _, g := range fold[apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT] {
		if !authz.GrantSelects(g.Value.AuthzGrant, authz.User(2)) {
			t.Fatalf("a grant that does not select user 2 leaked to it: %+v", g.Value.AuthzGrant)
		}
	}
	if len(fold[apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE]) == 0 {
		t.Fatal("template catalogue should always be sent")
	}
	if side, err := h.PostV1GlobalEvents(enforceCtx(2, false), &apigen.EventStreamRequest{}); err != nil || !side.BackupStatus.Present || !reflect.DeepEqual(side.BackupStatus.Value, apigen.BackupStatus{}) {
		t.Fatalf("backup status is cluster-scoped and should be withheld: %+v %v", side, err)
	}

	// A hidden-space update must be dropped; the next visible one still flows.
	if _, err := h.plainValuesCreate(admin, staging.ID, 0, "staging2.conf", "c"); err != nil {
		t.Fatalf("create in staging: %v", err)
	}
	visible2, err := h.plainValuesCreate(admin, nodes.DefaultSpaceID, 0, "app2.conf", "d")
	if err != nil {
		t.Fatalf("create in default space: %v", err)
	}
	update := recvMsg(t, states)
	plainValues := foldMsg(update, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
	if len(plainValues) != 1 || plainValues[visible2.PlainValueID] == nil || update.BlockSeq != visible2.Meta.BlockSeq() {
		t.Fatalf("update = %+v, want the default-space config update only", update)
	}

	// A grant change arrives as one frame with what the grant reveals.
	if _, err := seedGrant(h.Store, clusterAdminGrant(2)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	gained := recvMsg(t, states)
	if plainValues := foldMsg(gained, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE); len(plainValues) != 2 || plainValues[hidden.PlainValueID] == nil {
		t.Fatalf("the frame of the grant has %d configs, want the 2 of the staging space", len(plainValues))
	}
	if foldMsg(gained, apigen.CoreEntityType_CORE_ENTITY_SPACE)[staging.ID] == nil {
		t.Fatal("the frame of the grant does not hold the staging space")
	}
	if all := visibleOpening(t, h, enforceCtx(2, false))[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE]; len(all) != 4 {
		t.Fatalf("a snapshot after the grant has %d configs, want 4", len(all))
	}
}

func TestEnforcementDerivedNodeVisibility(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin, spaceop := enforceCtx(1, false), enforceCtx(2, false)

	node := ensureTestNode(h.Store, "secondary", "secondary-id")

	// The default policy lets a new node run every space, so the space-limited
	// operator sees it through the derived path — no node:view grant exists
	// below cluster_admin.
	if nodes := visibleOpening(t, h, spaceop)[apigen.CoreEntityType_CORE_ENTITY_NODE]; len(nodes) != 2 || nodes[node.ID] == nil {
		t.Fatalf("space-limited operator should see the node via the spaces it may run, got %+v", nodes)
	}
	agent := enforceCtx(2, true)
	if nodes := visibleOpening(t, h, agent)[apigen.CoreEntityType_CORE_ENTITY_NODE]; len(nodes) != 2 || nodes[node.ID] == nil {
		t.Fatalf("the delegated session should inherit derived node visibility, got %+v", nodes)
	}

	// Seeing a node is not editing it: a visible node without node:edit reads
	// as forbidden, not absent.
	if _, err := h.nodesRename(spaceop, node.ID, "sneaky"); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("derived-visible rename: got %v, want AccessDeniedErr", err)
	}

	// Narrowing the node to staging removes it from the operator's world.
	if _, err := createEntity(h, admin, &apigen.NodeAccessPolicy{
		Name: "staging only", Nodes: exactNodes(node.ID), Rule: nodeAccessRule(true, allSpacesBut(staging.ID)),
	}); err != nil {
		t.Fatalf("narrow the node to staging: %v", err)
	}
	narrowed := visibleOpening(t, h, spaceop)
	if nodes := narrowed[apigen.CoreEntityType_CORE_ENTITY_NODE]; nodes[node.ID] != nil {
		t.Fatalf("node narrowed to staging should be hidden, got %+v", nodes)
	}
	if statuses := narrowed[apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS]; statuses[node.ID] != nil {
		t.Fatalf("node statuses should filter with the node, got %+v", statuses)
	}
	if _, err := h.nodesRename(spaceop, node.ID, "sneaky"); !errors.Is(err, NodeNotFoundErr) {
		t.Fatalf("hidden-node rename: got %v, want NodeNotFoundErr", err)
	}
	if nodes := visibleOpening(t, h, admin)[apigen.CoreEntityType_CORE_ENTITY_NODE]; len(nodes) != 2 || nodes[node.ID] == nil {
		t.Fatalf("cluster_admin keeps explicit node visibility, got %+v", nodes)
	}
}

func TestEnforcementUserRoster(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)

	// The seeded default_user_visibility rule shows the roster to every
	// approved user, including agents and users with no grant of their own.
	statetest.WriteUser(h.Store, &apigen.User{ID: 9, Name: apigen.Some("ungranted")})
	statetest.WriteUser(h.Store, &apigen.User{ID: 10, Name: apigen.Some("waiting"), Status: apigen.UserStatus_USER_STATUS_UNAPPROVED_LOCKED, Invite: apigen.Some(uint64(1))})
	for _, ctx := range []apigen.Context{enforceCtx(3, false), enforceCtx(3, true), enforceCtx(9, false)} {
		if got := visibleOpening(t, h, ctx)[apigen.CoreEntityType_CORE_ENTITY_USER]; len(got) != 4 {
			t.Fatalf("expected the roster of the 4 active users, got %+v", got)
		}
	}
	// A user who was not approved holds no grant, the one of every user
	// included.
	if got := visibleOpening(t, h, enforceCtx(10, false))[apigen.CoreEntityType_CORE_ENTITY_USER]; len(got) != 1 || got[10] == nil {
		t.Fatalf("a user who was not approved sees more than itself: %+v", got)
	}
	if got := visibleOpening(t, h, enforceCtx(10, false))[apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT]; len(got) != 0 {
		t.Fatalf("a user who was not approved is sent a grant of every user: %+v", got)
	}
	if got := visibleOpening(t, h, enforceCtx(9, false))[apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT]; len(got) != 1 {
		t.Fatalf("a user with no grant of its own is sent the grant of every user alone: %+v", got)
	}

	// The builtin grant cannot be disabled. A deny grant closes the roster
	// to the users it selects.
	for _, g := range h.Authz.Grants() {
		if g.Builtin != apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY {
			continue
		}
		deny := &apigen.AuthzRule{
			Effect:   apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{}}},
			Selector: g.Grant.Value.Rule.Selector,
		}
		if _, err := seedGrant(h.Store, &apigen.AuthzGrant{
			Name:  apigen.Some("closed_roster"),
			Users: authz.AllUsersExcluding(1),
			Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: deny}},
		}); err != nil {
			t.Fatalf("CreateGrant: %v", err)
		}
	}
	if got := visibleOpening(t, h, enforceCtx(3, false))[apigen.CoreEntityType_CORE_ENTITY_USER]; len(got) != 1 || got[3] == nil {
		t.Fatalf("under the deny a viewer should see only themself, got %+v", got)
	}
	if got := visibleOpening(t, h, enforceCtx(1, false))[apigen.CoreEntityType_CORE_ENTITY_USER]; len(got) != 5 {
		t.Fatalf("cluster_admin should keep the roster, with the user who waits for an approval, got %+v", got)
	}
}

func spaceZeroSecret(t *testing.T, h *Handler, name string) *pq.SecretEvent {
	t.Helper()
	for _, e := range secrets.List(h.Store.Queries()) {
		if e.Value.SpaceID == 0 && e.Value.Fs.Key == name {
			return e
		}
	}
	t.Fatalf("space 0 secret %q missing", name)
	return nil
}

// Space 0 holds two kinds of secret, told apart by name. An internal one is
// written by the primary and may be listed by a cluster admin and nothing
// else. Any other is the admin's, under the permission at the cluster level.
func TestSpaceZeroSecretsOnTheUserPaths(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin, spaceAdmin := enforceCtx(1, false), enforceCtx(2, false)
	if err := h.Secrets.SetInternal("internal.cluster.ca.key", []byte("ca-key")); err != nil {
		t.Fatalf("SetInternal: %v", err)
	}
	internal := spaceZeroSecret(t, h, "internal.cluster.ca.key")

	if _, err := h.postSecretsCreate(spaceAdmin, &secretCreateRequest{Key: "bucket.key", Value: []byte("k"), SystemSpace: true}); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("a space admin created a space 0 secret: err = %v, want %v", err, AccessDeniedErr)
	}
	if _, err := h.postSecretsCreate(admin, &secretCreateRequest{Key: "internal.mine", Value: []byte("k"), SystemSpace: true}); !errors.Is(err, SecretReservedNameErr) {
		t.Fatalf("a cluster admin created an internal name: err = %v, want %v", err, SecretReservedNameErr)
	}
	if _, err := h.postSecretsCreate(admin, &secretCreateRequest{Key: "bucket.key", Value: []byte("k"), SystemSpace: true}); err != nil {
		t.Fatalf("a cluster admin creating a space 0 secret: %v", err)
	}
	own := spaceZeroSecret(t, h, "bucket.key")

	seen := visibleOpening(t, h, admin)[apigen.CoreEntityType_CORE_ENTITY_SECRET]
	if seen[internal.SecretID] == nil || seen[own.SecretID] == nil {
		t.Fatalf("a cluster admin sees %d secrets, want the internal one and their own listed", len(seen))
	}
	for id, e := range visibleOpening(t, h, spaceAdmin)[apigen.CoreEntityType_CORE_ENTITY_SECRET] {
		if e.Value.Secret.SpaceID == 0 {
			t.Fatalf("a space admin sees space 0 secret %d", id)
		}
	}

	refusals := []struct {
		name string
		call func(apigen.Context, uint64, uint32) error
	}{
		{"reveal", func(ctx apigen.Context, id uint64, version uint32) error {
			_, err := h.PostV1SecretsReveal(ctx, &apigen.SecretRevealRequest{SecretID: id, Version: version})
			return err
		}},
		{"set", func(ctx apigen.Context, id uint64, _ uint32) error {
			_, err := h.postSecretsSet(ctx, &secretSetRequest{SecretID: id, Value: []byte("next")})
			return err
		}},
		{"rename", func(ctx apigen.Context, id uint64, _ uint32) error {
			_, err := h.postSecretsRename(ctx, &secretRenameRequest{SecretID: id, NewKey: "renamed.key"})
			return err
		}},
		{"delete", func(ctx apigen.Context, id uint64, _ uint32) error {
			return deleteEntity(h, ctx, secretEntity, id)
		}},
	}
	for _, r := range refusals {
		if err := r.call(admin, internal.SecretID, internal.ValueVersion); !errors.Is(err, SecretReservedNameErr) {
			t.Fatalf("a cluster admin's %s of an internal secret: err = %v, want %v", r.name, err, SecretReservedNameErr)
		}
		if err := r.call(spaceAdmin, internal.SecretID, internal.ValueVersion); !errors.Is(err, SecretNotFoundErr) {
			t.Fatalf("a space admin's %s of an internal secret: err = %v, want %v", r.name, err, SecretNotFoundErr)
		}
		if err := r.call(spaceAdmin, own.SecretID, own.ValueVersion); !errors.Is(err, SecretNotFoundErr) {
			t.Fatalf("a space admin's %s of a cluster admin's secret: err = %v, want %v", r.name, err, SecretNotFoundErr)
		}
	}
	if got, err := h.Secrets.RevealInternal("internal.cluster.ca.key"); err != nil || string(got) != "ca-key" {
		t.Fatalf("RevealInternal = %q, %v", got, err)
	}

	if _, err := h.postSecretsRename(admin, &secretRenameRequest{SecretID: own.SecretID, NewKey: "internal.bucket.key"}); !errors.Is(err, SecretReservedNameErr) {
		t.Fatalf("renaming a secret into the internal prefix: err = %v, want %v", err, SecretReservedNameErr)
	}
	for _, r := range refusals {
		own = spaceZeroSecret(t, h, map[bool]string{false: "bucket.key", true: "renamed.key"}[r.name == "delete"])
		if err := r.call(admin, own.SecretID, own.ValueVersion); err != nil {
			t.Fatalf("a cluster admin's %s of their space 0 secret: %v", r.name, err)
		}
	}

	if _, err := h.deploymentsCreate(admin, &deploymentCreateRequest{SpaceID: 0, Name: "rogue", Scheduling: apigen.DedicatedScheduling(false, 1), Spec: remoteDeploymentSpec("nginx", hostNetworking())}); err == nil || !strings.Contains(err.Error(), apigen.LawDeploymentNotInSpaceZero.String()) {
		t.Fatalf("deployment create in space 0 err = %v, want the law that no deployment is in space 0", err)
	}
}

func TestNoSpaceZeroSecretMovesToAnotherSpace(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	if err := h.Secrets.SetInternal("internal.cluster.ca.key", []byte("ca-key")); err != nil {
		t.Fatalf("SetInternal: %v", err)
	}
	if _, err := h.postSecretsCreate(admin, &secretCreateRequest{Key: "bucket.key", Value: []byte("k"), SystemSpace: true}); err != nil {
		t.Fatalf("a cluster admin creating a space 0 secret: %v", err)
	}
	for _, name := range []string{"internal.cluster.ca.key", "bucket.key"} {
		secret := spaceZeroSecret(t, h, name)
		_, err := h.secretsMove(admin, &secretMoveRequest{SecretID: secret.SecretID, SpaceID: apigen.Some(uint64(nodes.DefaultSpaceID))})
		if err == nil {
			t.Fatalf("%s moved out of space 0", name)
		}
		if after := spaceZeroSecret(t, h, name); after.SecretID != secret.SecretID {
			t.Fatalf("%s is secret %d after a refused move, was %d", name, after.SecretID, secret.SecretID)
		}
	}
}

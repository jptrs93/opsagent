package webuihandler

import (
	"errors"
	"slices"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodeaccesspolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func newNodeAccessHandler(t *testing.T) (*Handler, *apigen.Space, *state.Node) {
	t.Helper()
	h, staging := newEnforcementTestHandler(t)
	return h, staging, ensureTestNode(h.Store, "primary", "primary")
}

func exactNodes(ids ...uint64) apigen.NodeSelector {
	return apigen.NodeSelector{ExactNodes: apigen.Some(apigen.NodeIdList{Values: ids})}
}

func allNodes() apigen.NodeSelector {
	return apigen.NodeSelector{AllNodesExcluding: apigen.Some(apigen.NodeIdList{Values: []uint64{}})}
}

func nodeAccessRule(deny bool, spaces apigen.AuthzSpaceSelector) apigen.NodeAccessRule {
	effect := apigen.NodeAccessEffectValueOneof{Allow: &apigen.NodeAccessAllow{}}
	if deny {
		effect = apigen.NodeAccessEffectValueOneof{Deny: &apigen.NodeAccessDeny{}}
	}
	return apigen.NodeAccessRule{Effect: apigen.NodeAccessEffect{Value: effect}, Selector: apigen.NodeAccessSelector{
		Permissions: apigen.NodePermissionSelector{ExactPermissions: apigen.Some(apigen.NodePermissionList{Values: []apigen.NodePermission{nodeaccess.Run}})},
		Spaces:      spaces,
	}}
}

func nodeAccessPolicyOf(u *apigen.BlockFrame) *apigen.NodeAccessPolicy {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY)
	if m == nil {
		return nil
	}
	return m.entity.Value.NodeAccessPolicy
}

func createNodeAccessPolicy(t *testing.T, h *Handler, name string, nodes apigen.NodeSelector, rule apigen.NodeAccessRule) *apigen.NodeAccessPolicy {
	t.Helper()
	u, err := createEntity(h, enforceCtx(1, false), &apigen.NodeAccessPolicy{Name: name, Nodes: nodes, Rule: rule})
	if err != nil {
		t.Fatalf("creating node access policy %q: %v", name, err)
	}
	return nodeAccessPolicyOf(u)
}

func builtinNodeAccessPolicy(t *testing.T, h *Handler, builtin apigen.NodeAccessBuiltin) *apigen.NodeAccessPolicy {
	t.Helper()
	policies, err := h.Queries.NodeAccessPolicyValues(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	for i := range policies {
		if policies[i].Builtin == builtin {
			return &policies[i]
		}
	}
	t.Fatalf("built-in node access policy %v is missing", builtin)
	return nil
}

func setNodeAccessPolicyDisabled(h *Handler, p *apigen.NodeAccessPolicy, disabled bool) error {
	next := *p
	next.Disabled = disabled
	_, err := updateEntity(h, enforceCtx(1, false), &next)
	return err
}

func placeRequest(spaceID, nodeID uint64, name string) *deploymentCreateRequest {
	return &deploymentCreateRequest{
		SpaceID: spaceID, Name: name,
		Scheduling: apigen.DedicatedScheduling(false, nodeID),
		Spec:       remoteDeploymentSpec("nginx", hostNetworking()),
	}
}

func TestAFreshClusterHoldsTheBuiltinNodeAccessPolicies(t *testing.T) {
	h, _, _ := newNodeAccessHandler(t)
	system := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_SYSTEM)
	everything := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT)
	if system.Name != nodeaccess.SystemName || system.Disabled || everything.Name != nodeaccess.DefaultName || everything.Disabled {
		t.Fatalf("builtins = %+v and %+v, want both enabled under their names", system, everything)
	}
	seq, err := h.Queries.LastBlockSeq(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	if err := nodeaccesspolicies.EnsureBuiltins(h.Store); err != nil {
		t.Fatal(err)
	}
	if after, _ := h.Queries.LastBlockSeq(t.Context()); after != seq {
		t.Fatalf("ensuring builtins that are in place wrote block %d after %d", after, seq)
	}
}

func TestEnsureBuiltinsCreatesAndRestoresThem(t *testing.T) {
	h, _, _ := newNodeAccessHandler(t)
	ctx := t.Context()
	rows, err := h.Queries.ListNodeAccessPolicies(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if err := state.Write(h.Store, h.Store.Self(), func(q *pq.Queries, b *state.Block) error {
		var deletes []pq.Mutation
		for _, row := range rows {
			deletes = append(deletes, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, row.NodeAccessPolicyID))
		}
		b.Apply(ctx, deletes...)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if _, err := h.deploymentsCreate(enforceCtx(1, false), placeRequest(nodes.DefaultSpaceID, 1, "web")); err == nil || !strings.Contains(err.Error(), "node_space_not_allowed") {
		t.Fatalf("with no policies err = %v, want node_space_not_allowed", err)
	}

	if err := nodeaccesspolicies.EnsureBuiltins(h.Store); err != nil {
		t.Fatal(err)
	}
	everything := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT)
	builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_SYSTEM)

	if err := state.Write(h.Store, h.Store.Self(), func(q *pq.Queries, b *state.Block) error {
		drifted := *everything
		drifted.Name, drifted.Disabled = "renamed", true
		b.Apply(ctx, pq.NodeAccessPolicyMutation(pq.Update, drifted.ID, drifted))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if err := nodeaccesspolicies.EnsureBuiltins(h.Store); err != nil {
		t.Fatal(err)
	}
	restored := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT)
	if restored.ID != everything.ID || restored.Name != nodeaccess.DefaultName || !restored.Disabled {
		t.Fatalf("restored = %+v, want the definition back under id %d and still disabled", restored, everything.ID)
	}
}

func TestBuiltinNodeAccessPoliciesKeepTheirDefinition(t *testing.T) {
	h, staging, _ := newNodeAccessHandler(t)
	admin := enforceCtx(1, false)
	system := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_SYSTEM)
	everything := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT)

	if err := setNodeAccessPolicyDisabled(h, system, true); !errors.Is(err, laws.NodeAccessPolicyAlwaysEnabledErr) {
		t.Fatalf("disabling the system policy: %v, want AlwaysEnabledErr", err)
	}
	for _, p := range []*apigen.NodeAccessPolicy{system, everything} {
		if err := deleteEntity(h, admin, nodeAccessPolicyEntity, p.ID); !errors.Is(err, laws.NodeAccessPolicyBuiltinErr) {
			t.Fatalf("deleting %q: %v, want BuiltinErr", p.Name, err)
		}
		if _, err := updateEntity(h, admin, &apigen.NodeAccessPolicy{ID: p.ID, Name: "mine", Builtin: p.Builtin, Nodes: p.Nodes, Rule: p.Rule}); !errors.Is(err, laws.NodeAccessPolicyBuiltinErr) {
			t.Fatalf("renaming %q: %v, want BuiltinErr", p.Name, err)
		}
		if _, err := updateEntity(h, admin, &apigen.NodeAccessPolicy{ID: p.ID, Name: p.Name, Builtin: p.Builtin, Nodes: p.Nodes, Rule: nodeAccessRule(false, exactSpaces(staging.ID))}); !errors.Is(err, laws.NodeAccessPolicyBuiltinErr) {
			t.Fatalf("rewriting %q: %v, want BuiltinErr", p.Name, err)
		}
	}

	if err := setNodeAccessPolicyDisabled(h, everything, true); err != nil {
		t.Fatalf("disabling the default with nothing placed: %v", err)
	}
	off := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT)
	if !off.Disabled || off.Name != nodeaccess.DefaultName {
		t.Fatalf("after disabling = %+v", off)
	}
	if err := setNodeAccessPolicyDisabled(h, off, false); err != nil {
		t.Fatalf("enabling the default again: %v", err)
	}
}

func TestDeploymentCannotBePlacedOnANodeDeniedItsSpace(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	admin := enforceCtx(1, false)

	if _, err := h.deploymentsCreate(admin, placeRequest(staging.ID, node.ID, "web")); err != nil {
		t.Fatalf("placing under the default: %v", err)
	}
	createNodeAccessPolicy(t, h, "global only", exactNodes(node.ID), nodeAccessRule(true, allSpacesBut(nodes.DefaultSpaceID, staging.ID)))

	later, err := seedSpace(h.Store, "later")
	if err != nil {
		t.Fatal(err)
	}
	_, err = h.deploymentsCreate(admin, placeRequest(later.ID, node.ID, "web2"))
	if err == nil || !strings.Contains(err.Error(), "node_space_not_allowed") {
		t.Fatalf("err = %v, want node_space_not_allowed", err)
	}
	if msg := displayOf(err); !strings.Contains(msg, `"primary"`) || !strings.Contains(msg, `"later"`) || !strings.Contains(msg, `"global only"`) {
		t.Fatalf("refusal = %q, want the node, the space and the policy named", msg)
	}
	if _, err := h.deploymentsCreate(admin, placeRequest(nodes.DefaultSpaceID, node.ID, "web3")); err != nil {
		t.Fatalf("placing a space the deny leaves out: %v", err)
	}
}

func TestDeploymentCannotMoveIntoASpaceItsNodeMayNotRun(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	admin := enforceCtx(1, false)
	cfg, err := h.deploymentsCreate(admin, placeRequest(nodes.DefaultSpaceID, node.ID, "web"))
	if err != nil {
		t.Fatal(err)
	}
	createNodeAccessPolicy(t, h, "no staging", allNodes(), nodeAccessRule(true, exactSpaces(staging.ID)))

	refusals := moveRefusals(t, h, admin, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, cfg.Deployment.ID, staging.ID)
	if _, refused := refusals["node_space_not_allowed"]; !refused {
		t.Fatalf("refusals = %v, want node_space_not_allowed", refusals)
	}
}

func TestPlacementWithNoAllowIsRefused(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	admin := enforceCtx(1, false)
	if err := setNodeAccessPolicyDisabled(h, builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT), true); err != nil {
		t.Fatal(err)
	}
	createNodeAccessPolicy(t, h, "staging here", exactNodes(node.ID), nodeAccessRule(false, exactSpaces(staging.ID)))

	if _, err := h.deploymentsCreate(admin, placeRequest(staging.ID, node.ID, "web")); err != nil {
		t.Fatalf("placing the allowed space: %v", err)
	}
	_, err := h.deploymentsCreate(admin, placeRequest(nodes.DefaultSpaceID, node.ID, "web2"))
	if msg := displayOf(err); err == nil || !strings.Contains(msg, "no node access policy allows it") {
		t.Fatalf("err = %v (%q), want a refusal for want of an allow", err, msg)
	}
}

func TestNodeAccessPolicyWriteRefusedWhileItStrandsADeployment(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	admin := enforceCtx(1, false)
	if _, err := h.deploymentsCreate(admin, placeRequest(staging.ID, node.ID, "web")); err != nil {
		t.Fatal(err)
	}
	stranded := func(err error) {
		t.Helper()
		if !errors.Is(err, laws.NodeAccessPolicyPlacementsInUseErr) {
			t.Fatalf("err = %v, want PlacementsInUseErr", err)
		}
		if msg := displayOf(err); !strings.Contains(msg, `"web"`) || !strings.Contains(msg, `"staging"`) || !strings.Contains(msg, `"primary"`) {
			t.Fatalf("refusal = %q, want the deployment, its space and its node named", msg)
		}
	}

	_, err := createEntity(h, admin, &apigen.NodeAccessPolicy{Name: "no staging", Nodes: allNodes(), Rule: nodeAccessRule(true, exactSpaces(staging.ID))})
	stranded(err)
	everything := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT)
	stranded(setNodeAccessPolicyDisabled(h, everything, true))

	keep := createNodeAccessPolicy(t, h, "staging here", exactNodes(node.ID), nodeAccessRule(false, exactSpaces(staging.ID)))
	if err := setNodeAccessPolicyDisabled(h, everything, true); err != nil {
		t.Fatalf("disabling the default once another allow covers the placement: %v", err)
	}
	stranded(deleteEntity(h, admin, nodeAccessPolicyEntity, keep.ID))
	stranded(setNodeAccessPolicyDisabled(h, keep, true))
	_, err = updateEntity(h, admin, &apigen.NodeAccessPolicy{ID: keep.ID, Name: keep.Name, Nodes: keep.Nodes, Rule: nodeAccessRule(false, exactSpaces(nodes.DefaultSpaceID))})
	stranded(err)

	if _, err := createEntity(h, admin, &apigen.NodeAccessPolicy{Name: "no staging", Disabled: true, Nodes: allNodes(), Rule: nodeAccessRule(true, exactSpaces(staging.ID))}); err != nil {
		t.Fatalf("creating a disabled deny: %v", err)
	}
}

func TestNodeAccessPolicyWriteValidation(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	admin := enforceCtx(1, false)
	create := func(name string, nodes apigen.NodeSelector, rule apigen.NodeAccessRule) error {
		_, err := createEntity(h, admin, &apigen.NodeAccessPolicy{Name: name, Nodes: nodes, Rule: rule})
		return err
	}
	if err := create("", allNodes(), nodeAccessRule(true, exactSpaces(staging.ID))); !errors.Is(err, laws.NodeAccessPolicyInvalidErr) {
		t.Fatalf("no name: %v, want InvalidErr", err)
	}
	if err := create("p", apigen.NodeSelector{}, nodeAccessRule(true, exactSpaces(staging.ID))); !errors.Is(err, laws.NodeAccessPolicyInvalidErr) {
		t.Fatalf("no nodes: %v, want InvalidErr", err)
	}
	if err := create("p", allNodes(), nodeAccessRule(true, exactSpaces(999))); !errors.Is(err, laws.NodeAccessPolicySpaceNotFoundErr) {
		t.Fatalf("unknown space: %v, want SpaceNotFoundErr", err)
	}
	if err := create("p", exactNodes(999), nodeAccessRule(true, exactSpaces(staging.ID))); !errors.Is(err, laws.NodeAccessPolicyNodeNotFoundErr) {
		t.Fatalf("unknown node: %v, want NodeNotFoundErr", err)
	}
	if err := create(nodeaccess.DefaultName, allNodes(), nodeAccessRule(true, exactSpaces(staging.ID))); !errors.Is(err, laws.NodeAccessPolicyDuplicateNameErr) {
		t.Fatalf("a builtin's name: %v, want DuplicateNameErr", err)
	}
	if err := create("p", exactNodes(node.ID, node.ID), nodeAccessRule(true, exactSpaces(staging.ID))); !errors.Is(err, laws.NodeAccessPolicyInvalidErr) {
		t.Fatalf("a node listed twice: %v, want InvalidErr", err)
	}
	created := createNodeAccessPolicy(t, h, "p", exactNodes(node.ID), nodeAccessRule(true, exactSpaces(staging.ID)))
	if created.Builtin != apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_NONE || !slices.Equal(created.Nodes.ExactNodes.Value.Values, []uint64{node.ID}) {
		t.Fatalf("created = %+v, want a plain policy with its node", created)
	}
	if _, err := updateEntityAt(h, admin, 1, &apigen.NodeAccessPolicy{ID: created.ID, Name: "p", Nodes: created.Nodes, Rule: created.Rule}); !errors.Is(err, WriteVersionConflictErr) {
		t.Fatalf("update that states a stale version: %v, want WriteVersionConflictErr", err)
	}
	if err := deleteEntity(h, admin, nodeAccessPolicyEntity, created.ID); err != nil {
		t.Fatalf("delete: %v", err)
	}
	if err := deleteEntity(h, admin, nodeAccessPolicyEntity, created.ID); !errors.Is(err, laws.NodeAccessPolicyNotFoundErr) {
		t.Fatalf("second delete: %v, want NotFoundErr", err)
	}
}

func TestNodeAccessPoliciesNeedTheAccessPermission(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	spaceop := enforceCtx(2, false)
	everything := builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT)

	if _, err := createEntity(h, spaceop, &apigen.NodeAccessPolicy{Name: "p", Nodes: exactNodes(node.ID), Rule: nodeAccessRule(true, exactSpaces(staging.ID))}); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("create without access: %v, want AccessDeniedErr", err)
	}
	if _, err := updateEntity(h, spaceop, &apigen.NodeAccessPolicy{ID: everything.ID, Name: everything.Name, Disabled: true, Builtin: everything.Builtin, Nodes: everything.Nodes, Rule: everything.Rule}); !errors.Is(err, laws.NodeAccessPolicyNotFoundErr) {
		t.Fatalf("update without access: %v, want NotFoundErr", err)
	}
	if err := deleteEntity(h, spaceop, nodeAccessPolicyEntity, everything.ID); !errors.Is(err, laws.NodeAccessPolicyNotFoundErr) {
		t.Fatalf("delete without access: %v, want NotFoundErr", err)
	}
	if got := visibleOpening(t, h, spaceop)[apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY]; len(got) != 0 {
		t.Fatalf("a space operator's stream carries %d node access policies, want none", len(got))
	}
	if got := visibleOpening(t, h, enforceCtx(1, false))[apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY]; len(got) != 2 {
		t.Fatalf("the admin's stream carries %d node access policies, want the 2 builtins", len(got))
	}
}

func TestSpaceDeleteRefusedWhileANodeAccessPolicyNamesIt(t *testing.T) {
	h, staging, _ := newNodeAccessHandler(t)
	policy := createNodeAccessPolicy(t, h, "no staging", allNodes(), nodeAccessRule(true, exactSpaces(staging.ID)))
	admin := enforceCtx(1, false)
	err := deleteEntity(h, admin, spaceEntity, staging.ID)
	var apiErr apigen.ApiErr
	if !errors.As(err, &apiErr) || apiErr.InternalErr != "space_in_use" || !strings.Contains(apiErr.DisplayErr, "1 node access policy") {
		t.Fatalf("err = %v, want the space in use by 1 node access policy", err)
	}
	if err := deleteEntity(h, admin, nodeAccessPolicyEntity, policy.ID); err != nil {
		t.Fatal(err)
	}
	if err := deleteEntity(h, admin, spaceEntity, staging.ID); err != nil {
		t.Fatalf("deleting the space once no policy names it: %v", err)
	}
}

func runSpacesByNode(list apigen.NodeAccessList) map[uint64][]uint64 {
	out := map[uint64][]uint64{}
	for _, item := range list.Items {
		out[item.NodeID] = item.RunDeploymentSpaces
	}
	return out
}

func TestNodeAccessSidecarListsTheSpacesEachVisibleNodeMayRun(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	admin, spaceop := enforceCtx(1, false), enforceCtx(2, false)
	other := ensureTestNode(h.Store, "secondary", "secondary-id")

	got := runSpacesByNode(h.nodeAccessList(admin))
	want := []uint64{nodes.DefaultSpaceID, staging.ID}
	if !slices.Equal(got[node.ID], want) || !slices.Equal(got[other.ID], want) {
		t.Fatalf("admin sees %v, want every user space on both nodes", got)
	}
	if got := runSpacesByNode(h.nodeAccessList(spaceop)); !slices.Equal(got[node.ID], []uint64{nodes.DefaultSpaceID}) || !slices.Equal(got[other.ID], []uint64{nodes.DefaultSpaceID}) {
		t.Fatalf("the space operator sees %v, want only its own space on both nodes", got)
	}

	createNodeAccessPolicy(t, h, "staging only", exactNodes(other.ID), nodeAccessRule(true, allSpacesBut(staging.ID)))
	got = runSpacesByNode(h.nodeAccessList(admin))
	if !slices.Equal(got[node.ID], want) || !slices.Equal(got[other.ID], []uint64{staging.ID}) {
		t.Fatalf("after the deny the admin sees %v", got)
	}
	got = runSpacesByNode(h.nodeAccessList(spaceop))
	if _, listed := got[other.ID]; listed || len(got) != 1 {
		t.Fatalf("after the deny the space operator sees %v, want the other node gone", got)
	}
}

func TestStreamResendsNodeAccessWhenAPolicyChangesIt(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	f := followUser(t, h, 1)
	if !f.nodeAccess.Present || !slices.Contains(runSpacesByNode(f.nodeAccess.Value)[node.ID], staging.ID) {
		t.Fatalf("the list a stream opens with = %+v, want staging open on the node", f.nodeAccess)
	}
	one := func(step string) *apigen.EventStreamMsg {
		t.Helper()
		msgs := f.drain()
		if len(msgs) != 1 {
			t.Fatalf("%s: %d messages, want one: %+v", step, len(msgs), msgs)
		}
		f.assertCurrent(step)
		return msgs[0]
	}

	created := createNodeAccessPolicy(t, h, "no staging", allNodes(), nodeAccessRule(true, exactSpaces(staging.ID)))
	next := one("after the deny")
	if foldMsg(next, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY)[created.ID] == nil || len(f.fold()[apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY]) != 3 {
		t.Fatalf("after the deny = %+v, want the new policy", next)
	}
	if !next.NodeAccess.Present || !slices.Equal(runSpacesByNode(next.NodeAccess.Value)[node.ID], []uint64{nodes.DefaultSpaceID}) {
		t.Fatalf("the list beside the policy = %+v, want staging gone from the node", next.NodeAccess)
	}

	added := ensureTestNode(h.Store, "secondary", "secondary-id")
	next = one("after a node joined")
	if len(foldMsg(next, apigen.CoreEntityType_CORE_ENTITY_NODE)) != 1 {
		t.Fatalf("after a node joined = %+v, want its leaf", next)
	}
	if !next.NodeAccess.Present || !slices.Equal(runSpacesByNode(next.NodeAccess.Value)[added.ID], []uint64{nodes.DefaultSpaceID}) {
		t.Fatalf("the list beside the node = %+v, want the new node listed", next.NodeAccess)
	}

	scratch, err := seedSpace(h.Store, "scratch")
	if err != nil {
		t.Fatal(err)
	}
	if next = one("after a space was created"); !next.NodeAccess.Present || !slices.Contains(runSpacesByNode(next.NodeAccess.Value)[node.ID], scratch.ID) {
		t.Fatalf("after a space was created = %+v, want the list with the space", next)
	}
	if _, err := h.nodesRename(enforceCtx(1, false), added.ID, "renamed"); err != nil {
		t.Fatal(err)
	}
	if next = one("after a rename"); len(foldMsg(next, apigen.CoreEntityType_CORE_ENTITY_NODE)) != 1 || next.NodeAccess.Present {
		t.Fatalf("after a rename = %+v, want the node without the list", next)
	}
}

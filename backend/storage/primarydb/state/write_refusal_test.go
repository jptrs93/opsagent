package state_test

import (
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	vCreate, vUpdate, vView = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, apigen.AuthzVerb_AUTHZ_VERB_VIEW

	kOfSpace      = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE
	kOfDeployment = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT
	kOfSecret     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET
	kOfPlainValue = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE
	kOfCluster    = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER
	kOfUser       = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER
	kOfAccess     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
)

// rejectedOf is the class of the refusal of a write of the author, as
// classOf gives it.
func rejectedOf(t *testing.T, w *writes, author apigen.Author, ms ...apigen.Mutation) string {
	t.Helper()
	_, err := w.run(author, ms)
	if err == nil {
		t.Fatal("the write was taken, want a refusal")
	}
	return classOf(err)
}

func allowAll() apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{}}}
}

func everyUser() apigen.AuthzUserSelector {
	return apigen.AuthzUserSelector{AllUsersExcluding: apigen.Some(apigen.UserIdList{})}
}

func adminRule() apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: &apigen.AuthzRule{Effect: allowAll(), Selector: apigen.AuthzSelector{
		Permissions: apigen.AuthzPermissionSelector{AllVerbsExcluding: apigen.Some(apigen.AuthzVerbList{})},
		Spaces:      apigen.AuthzSpaceSelector{AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{})},
		EntityTypes: apigen.AuthzEntityTypeSelector{AllEntityTypesExcluding: apigen.Some(apigen.AuthzEntityKindList{})},
		EntityRefs:  apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{})},
	}}}}
}

func grant(kind apigen.MutationKind, id uint64, version uint32, name string, users apigen.AuthzUserSelector, source apigen.AuthzGrantSource) apigen.Mutation {
	return mutation(kind, grantT, id, version, apigen.CoreEntityValueOneof{AuthzGrant: &apigen.AuthzGrant{ID: id, Name: apigen.Some(name), Users: users, Grant: source}})
}

// spaceTemplate is a template with a rule for each argument, which gives
// every permission in the spaces bound to it.
func spaceTemplate(kind apigen.MutationKind, id uint64, version uint32, arguments ...apigen.AuthzTemplateArgument) apigen.Mutation {
	spec := apigen.AuthzGrantTemplateSpec{Arguments: arguments}
	for _, a := range arguments {
		spec.Rules = append(spec.Rules, apigen.AuthzTemplateRule{Effect: allowAll(), Selector: apigen.AuthzTemplateSelector{
			Permissions: apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Selector: &apigen.AuthzPermissionSelector{AllVerbsExcluding: apigen.Some(apigen.AuthzVerbList{})}}},
			Spaces:      apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: a.ID}}},
			EntityTypes: apigen.AuthzTemplateEntityTypeSelector{Value: apigen.AuthzTemplateEntityTypeSelectorValueOneof{Selector: &apigen.AuthzEntityTypeSelector{AllEntityTypesExcluding: apigen.Some(apigen.AuthzEntityKindList{})}}},
			EntityRefs:  apigen.AuthzTemplateEntityRefSelector{Value: apigen.AuthzTemplateEntityRefSelectorValueOneof{Selector: &apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{})}}},
		}})
	}
	return mutation(kind, grantTemplateT, id, version, apigen.CoreEntityValueOneof{AuthzGrantTemplate: &apigen.AuthzGrantTemplate{ID: id, Name: "space_team", Spec: spec}})
}

func boundTo(template uint64, args ...apigen.AuthzArgumentBinding) apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: template, Args: args}}}
}

func spacesBound(argument uint32, ids ...uint64) apigen.AuthzArgumentBinding {
	return apigen.AuthzArgumentBinding{ArgumentID: argument, Values: apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Spaces: &apigen.AuthzSpaceValues{Values: ids}}}}
}

func TestARefusedWriteOfAGrantOrATemplateStatesItsClass(t *testing.T) {
	w, _ := open(t)
	stranger := apigen.UserAuthor(2)
	space := apigen.AuthzTemplateArgument{ID: 1, Name: "space", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}
	other := apigen.AuthzTemplateArgument{ID: 2, Name: "other", Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}

	wantClass(t, "a grant by a user that holds no create on the access kind",
		rejectedOf(t, w, stranger, grant(pq.Create, 0, 1, "admins", everyUser(), adminRule())), noAccess(vCreate, kOfAccess))
	wantClass(t, "an update of a grant that does not exist",
		rejected(t, w, grant(pq.Update, 99, 2, "admins", everyUser(), adminRule())), noAccess(vView, kOfAccess))
	statetest.WriteUser(w.Engine, &apigen.User{ID: 1, Name: apigen.Some("alice")})
	statetest.WriteUser(w.Engine, &apigen.User{ID: 3, Name: apigen.Some("waiting"), Status: apigen.UserStatus_USER_STATUS_UNAPPROVED_LOCKED, Invite: apigen.Some(uint64(1))})
	statetest.WriteUser(w.Engine, &apigen.User{ID: 4, Name: apigen.Some("refused"), Status: apigen.UserStatus_USER_STATUS_REJECTED, Invite: apigen.Some(uint64(1))})
	for name, id := range map[string]uint64{"was not approved": 3, "was rejected": 4} {
		wantClass(t, "a grant to a user that "+name,
			rejected(t, w, grant(pq.Create, 0, 1, "admins", apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: []uint64{1, id}})}, adminRule())),
			breaks(apigen.LawAuthzUserSelectorExactUsersApproved, ".5.1[1]"))
	}
	wantClass(t, "a grant to a user that does not exist",
		rejected(t, w, grant(pq.Create, 0, 1, "admins", apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: []uint64{99}})}, adminRule())),
		noAccess(vView, kOfUser, ".5.1[0]"))
	wantClass(t, "a grant of a template that does not exist",
		rejected(t, w, grant(pq.Create, 0, 1, "team", everyUser(), boundTo(99, spacesBound(1, nodes.DefaultSpaceID)))), noAccess(vView, kOfAccess, ".6|2.1"))

	names := adminRule()
	names.Value.Rule.Selector.EntityRefs = apigen.AuthzEntityRefSelector{ExactEntityRefs: apigen.Some(apigen.AuthzEntityRefList{Values: []apigen.AuthzEntityRef{
		{Target: apigen.AuthzEntityRefTarget{Value: apigen.Some(apigen.AuthzEntityRefTargetValueOneof{Deployment: new(uint64)})}},
	}})}
	wantClass(t, "a grant with an entity ref to no deployment",
		rejected(t, w, grant(pq.Create, 0, 1, "team", everyUser(), names)), noAccess(vView, kOfDeployment, ".6|1.2.4.1[0].1|2"))
	wantClass(t, "a grant to the user 0",
		rejected(t, w, grant(pq.Create, 0, 1, "team", apigen.AuthzUserSelector{AllUsersExcluding: apigen.Some(apigen.UserIdList{Values: []uint64{0}})}, adminRule())),
		noAccess(vView, kOfUser, ".5.2[0]"))

	template := created(mustRun(t, w, spaceTemplate(pq.Create, 0, 1, space)), 0)
	wantClass(t, "a grant that binds no argument",
		rejected(t, w, grant(pq.Create, 0, 1, "team", everyUser(), boundTo(template))),
		breaks(apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce, ".6|2.2"))
	wantClass(t, "a grant that binds an argument the template does not declare",
		rejected(t, w, grant(pq.Create, 0, 1, "team", everyUser(), boundTo(template, spacesBound(1, nodes.DefaultSpaceID), spacesBound(2, nodes.DefaultSpaceID)))),
		breaks(apigen.LawAuthzTemplateGrantEveryBindingDeclared, ".6|2.2[1].1"))
	bound := created(mustRun(t, w, grant(pq.Create, 0, 1, "team", everyUser(), boundTo(template, spacesBound(1, nodes.DefaultSpaceID)))), 0)
	wantClass(t, "a template that a grant made from it no longer fits",
		rejected(t, w, spaceTemplate(pq.Update, template, 2, space, other)),
		breaks(apigen.LawAuthzTemplateGrantEveryArgumentBoundOnce))

	admins := created(mustRun(t, w, grant(pq.Create, 0, 1, "admins", everyUser(), adminRule())), 0)
	wantClass(t, "the delete of the last grant that lets an approved user give grants",
		rejected(t, w, mutation(pq.Delete, grantT, admins, 2, apigen.CoreEntityValueOneof{})),
		breaks(apigen.LawAccessAdminRemains))
	mustRun(t, w, mutation(pq.Delete, grantT, bound, 2, apigen.CoreEntityValueOneof{}))

	// A grant of every user selects the approved users. It leaves out a
	// user of any status, and it lets a user give grants while an approved
	// user is not among the ones it leaves out.
	excluding := func(ids ...uint64) apigen.AuthzUserSelector {
		return apigen.AuthzUserSelector{AllUsersExcluding: apigen.Some(apigen.UserIdList{Values: ids})}
	}
	but := created(mustRun(t, w, grant(pq.Create, 0, 1, "but", excluding(3, 4), adminRule())), 0)
	mustRun(t, w, mutation(pq.Delete, grantT, admins, 2, apigen.CoreEntityValueOneof{}))
	wantClass(t, "a grant of every user that leaves out every approved user, as the last that lets a user give grants",
		rejected(t, w, grant(pq.Update, but, 2, "but", excluding(1), adminRule())), breaks(apigen.LawAccessAdminRemains))
}

func spacePeer(id uint64) apigen.NetworkPolicyPeer {
	return apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Space: &apigen.SpacePeer{SpaceID: id}}}}
}

func deploymentPeer(id uint64) apigen.NetworkPolicyPeer {
	return apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Deployment: &apigen.DeploymentPeer{DeploymentID: id}}}}
}

func networkPolicy(kind apigen.MutationKind, id uint64, version uint32, source, destination apigen.NetworkPolicyPeer) apigen.Mutation {
	return mutation(kind, networkPolicyT, id, version, apigen.CoreEntityValueOneof{NetworkPolicy: &apigen.NetworkPolicy{
		ID: id, Action: apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW, Source: source, Destination: destination,
	}})
}

func denyRun(kind apigen.MutationKind, id uint64, version uint32, node, space uint64) apigen.Mutation {
	return mutation(kind, nodeAccessPolicyT, id, version, apigen.CoreEntityValueOneof{NodeAccessPolicy: &apigen.NodeAccessPolicy{
		ID: id, Name: "keep out",
		Nodes: apigen.NodeSelector{ExactNodes: apigen.Some(apigen.NodeIdList{Values: []uint64{node}})},
		Rule: apigen.NodeAccessRule{
			Effect: apigen.NodeAccessEffect{Value: apigen.NodeAccessEffectValueOneof{Deny: &apigen.NodeAccessDeny{}}},
			Selector: apigen.NodeAccessSelector{
				Permissions: apigen.NodePermissionSelector{ExactPermissions: apigen.Some(apigen.NodePermissionList{Values: []apigen.NodePermission{apigen.NodePermission_NODE_PERMISSION_RUN_DEPLOYMENTS}})},
				Spaces:      apigen.AuthzSpaceSelector{ExactSpaces: apigen.Some(apigen.SpaceIdList{Values: []uint64{space}})},
			},
		},
	}})
}

func TestARefusedWriteOfAPolicyStatesItsClass(t *testing.T) {
	w, store := open(t)
	stranger := apigen.UserAuthor(2)
	team := created(mustRun(t, w, space(pq.Create, 0, 1, "team")), 0)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	web := created(mustRun(t, w, createDeployment(stopped("web", node.ID))), 0)

	wantClass(t, "a network policy between a space and a deployment of it",
		rejected(t, w, networkPolicy(pq.Create, 0, 1, spacePeer(nodes.DefaultSpaceID), deploymentPeer(web))),
		breaks(apigen.LawNetworkPolicyPeersInDifferentSpaces, ".3", ".4"))
	wantClass(t, "a network policy from a space that does not exist",
		rejected(t, w, networkPolicy(pq.Create, 0, 1, spacePeer(99), spacePeer(team))),
		noAccess(vView, kOfSpace, ".3.1|1.1"))
	wantClass(t, "a network policy to a deployment that does not exist",
		rejected(t, w, networkPolicy(pq.Create, 0, 1, spacePeer(team), deploymentPeer(99))),
		noAccess(vView, kOfDeployment, ".4.1|2.1"))
	wantClass(t, "a network policy from a space id that no space has",
		rejected(t, w, networkPolicy(pq.Create, 0, 1, spacePeer(70000), spacePeer(team))), noAccess(vView, kOfSpace, ".3.1|1.1"))
	wantClass(t, "a network policy to the deployment 0",
		rejected(t, w, networkPolicy(pq.Create, 0, 1, spacePeer(team), deploymentPeer(0))), noAccess(vView, kOfDeployment, ".4.1|2.1"))
	wantClass(t, "a network policy to a space the author does not see",
		rejectedOf(t, w, stranger, networkPolicy(pq.Create, 0, 1, spacePeer(nodes.DefaultSpaceID), spacePeer(team))),
		noAccess(vView, kOfSpace, ".4.1|1.1"))
	wantClass(t, "an update of a network policy that does not exist",
		rejected(t, w, networkPolicy(pq.Update, 99, 2, spacePeer(nodes.DefaultSpaceID), spacePeer(team))),
		noAccess(vView, kOfSpace))

	wantClass(t, "a node access policy by a user that holds no create on the access kind",
		rejectedOf(t, w, stranger, denyRun(pq.Create, 0, 1, node.ID, team)), noAccess(vCreate, kOfAccess))
	wantClass(t, "an update of a node access policy that does not exist",
		rejected(t, w, denyRun(pq.Update, 99, 2, node.ID, team)), noAccess(vView, kOfAccess))
	wantClass(t, "a node access policy that leaves a deployment on a node that may not run it",
		rejected(t, w, denyRun(pq.Create, 0, 1, node.ID, nodes.DefaultSpaceID)),
		breaks(apigen.LawDeploymentAndSchedulingPlacementsAllowed))
	mustRun(t, w, denyRun(pq.Create, 0, 1, node.ID, team))
}

func TestADeploymentThatANetworkPolicyNamesIsNotDeleted(t *testing.T) {
	w, store := open(t)
	team := created(mustRun(t, w, space(pq.Create, 0, 1, "team")), 0)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	web := created(mustRun(t, w, createDeployment(stopped("web", node.ID))), 0)
	policy := created(mustRun(t, w, networkPolicy(pq.Create, 0, 1, spacePeer(team), deploymentPeer(web))), 0)

	wantClass(t, "the delete of a deployment that a network policy names",
		rejected(t, w, deleteDeployment(w, web)), breaks(apigen.LawDeploymentPeerDeploymentIdExists))
	mustRun(t, w, mutation(pq.Delete, networkPolicyT, policy, 2, apigen.CoreEntityValueOneof{}), deleteDeployment(w, web))
}

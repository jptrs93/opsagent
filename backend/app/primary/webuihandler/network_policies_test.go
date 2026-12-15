package webuihandler

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func spacePeer(id uint64) apigen.NetworkPolicyPeer {
	return apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Space: &apigen.SpacePeer{SpaceID: id}}}}
}

func deploymentPeer(id uint64) apigen.NetworkPolicyPeer {
	return apigen.NetworkPolicyPeer{Target: apigen.NetworkPolicyPeerTarget{Value: apigen.NetworkPolicyPeerTargetValueOneof{Deployment: &apigen.DeploymentPeer{DeploymentID: id}}}}
}

func tcpPort(port uint32) apigen.NetPortMatch {
	return apigen.NetPortMatch{Protocol: apigen.NetProtocol_NET_PROTOCOL_TCP, Range: apigen.PortRange{Start: port, End: port}}
}

func allowPolicy(source, destination apigen.NetworkPolicyPeer) *apigen.NetworkPolicy {
	return &apigen.NetworkPolicy{
		Action:      apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW,
		Source:      source,
		Destination: destination,
	}
}

func TestNetworkPolicyCreateValidation(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)

	if _, err := h.networkPoliciesCreate(admin, &apigen.NetworkPolicy{
		Action:      apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_UNSPECIFIED,
		Source:      spacePeer(staging.ID),
		Destination: spacePeer(nodes.DefaultSpaceID),
	}); !valueRefused(err) {
		t.Fatalf("unspecified action create error = %v, want netpolicy.InvalidErr", err)
	}

	if _, err := h.networkPoliciesCreate(admin, allowPolicy(spacePeer(nodes.DefaultSpaceID), spacePeer(nodes.DefaultSpaceID))); !errors.Is(err, netpolicy.RedundantErr) {
		t.Fatalf("same-space create error = %v, want netpolicy.RedundantErr", err)
	}

	if _, err := h.networkPoliciesCreate(admin, allowPolicy(spacePeer(999), spacePeer(nodes.DefaultSpaceID))); !errors.Is(err, netpolicy.PeerNotFoundErr) {
		t.Fatalf("missing space create error = %v, want netpolicy.PeerNotFoundErr", err)
	}

	if _, err := h.networkPoliciesCreate(admin, allowPolicy(deploymentPeer(42), spacePeer(nodes.DefaultSpaceID))); !errors.Is(err, netpolicy.PeerNotFoundErr) {
		t.Fatalf("missing deployment create error = %v, want netpolicy.PeerNotFoundErr", err)
	}

	bad := allowPolicy(spacePeer(staging.ID), spacePeer(nodes.DefaultSpaceID))
	bad.Ports = []apigen.NetPortMatch{tcpPort(700000)}
	if _, err := h.networkPoliciesCreate(admin, bad); !valueRefused(err) {
		t.Fatalf("bad port create error = %v, want netpolicy.InvalidErr", err)
	}

	created, err := h.networkPoliciesCreate(admin, allowPolicy(spacePeer(staging.ID), spacePeer(nodes.DefaultSpaceID)))
	if err != nil {
		t.Fatal(err)
	}
	if created.NetworkPolicyID <= 0 || created.Meta.BlockSeq() <= 0 || created.Value.Action != apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW {
		t.Fatalf("created = %+v", created)
	}
}

func TestNetworkPolicyPermissions(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	operator := enforceCtx(2, false)
	policy := allowPolicy(spacePeer(staging.ID), spacePeer(nodes.DefaultSpaceID))
	if _, err := h.networkPoliciesCreate(operator, policy); !errors.Is(err, AccessDeniedErr) {
		t.Fatalf("space admin without network_policy.manage: %v", err)
	}
	grant := func(p apigen.AuthzNetworkPolicyPermission) {
		r := &apigen.AuthzRule{Effect: allowEffect(false)}
		r.Kind.Value.NetworkPolicy = &apigen.AuthzNetworkPolicyRule{Permissions: []apigen.AuthzNetworkPolicyPermission{p}}
		if _, err := seedGrant(h.Store, ruleGrant(2, r)); err != nil {
			t.Fatal(err)
		}
	}
	grant(apigen.AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_MANAGE)
	created, err := h.networkPoliciesCreate(operator, policy)
	if err != nil {
		t.Fatal(err)
	}
	if created != nil {
		t.Fatal("a manage-only receipt disclosed the new policy")
	}
	list := visibleOpening(t, h, enforceCtx(1, false))[apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY]
	if len(list) != 1 {
		t.Fatalf("created policies %v", list)
	}
	var id uint64
	for id = range list {
	}
	if err := deleteEntity(h, operator, networkPolicyEntity, id); err == nil {
		t.Fatal("deleted without network_policy.view")
	}
	grant(apigen.AuthzNetworkPolicyPermission_AUTHZ_NETWORK_POLICY_PERMISSION_VIEW)
	if err := deleteEntity(h, operator, networkPolicyEntity, id); err != nil {
		t.Fatal(err)
	}
}
func TestNetworkPolicyUpdateVersionConflict(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	created, err := h.networkPoliciesCreate(admin, allowPolicy(spacePeer(staging.ID), spacePeer(nodes.DefaultSpaceID)))
	if err != nil {
		t.Fatal(err)
	}
	update := &apigen.NetworkPolicy{
		ID:          created.NetworkPolicyID,
		Action:      apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW,
		Source:      spacePeer(staging.ID),
		Destination: spacePeer(nodes.DefaultSpaceID),
		Ports:       []apigen.NetPortMatch{tcpPort(443)},
	}
	read := created.Meta.Authorship.Version
	frame, err := updateEntityAt(h, admin, read+1, update)
	if err != nil {
		t.Fatal(err)
	}
	updated := networkPolicyOf(frame)
	if updated.Meta.BlockSeq() <= created.Meta.BlockSeq() || len(updated.Value.Ports) != 1 {
		t.Fatalf("updated = %+v", updated)
	}
	if _, err := updateEntityAt(h, admin, read+1, update); !errors.Is(err, WriteVersionConflictErr) {
		t.Fatalf("stale update error = %v, want WriteVersionConflictErr", err)
	}
	if _, err := updateEntity(h, admin, &apigen.NetworkPolicy{ID: 99, Action: update.Action, Source: update.Source, Destination: update.Destination}); !errors.Is(err, netpolicy.NotFoundErr) {
		t.Fatalf("missing update error = %v, want netpolicy.NotFoundErr", err)
	}
}

func TestNetworkPolicyDeploymentPeerResolution(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	spec := remoteDeploymentSpec("nginx", virtualNetworking())
	cfg := createTestDeployment(h.Store, "primary", staging.ID, "api", &spec)

	created, err := h.networkPoliciesCreate(admin, allowPolicy(spacePeer(nodes.DefaultSpaceID), deploymentPeer(cfg.Deployment.ID)))
	if err != nil {
		t.Fatal(err)
	}
	if dest := created.Value.Destination.Target.Value.Deployment; dest == nil || dest.DeploymentID != cfg.Deployment.ID {
		t.Fatalf("created destination = %+v", created.Value.Destination)
	}

	if _, err := h.networkPoliciesCreate(admin, allowPolicy(deploymentPeer(cfg.Deployment.ID), spacePeer(staging.ID))); !errors.Is(err, netpolicy.RedundantErr) {
		t.Fatalf("deployment-to-own-space create error = %v, want netpolicy.RedundantErr", err)
	}
}

package state

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// ingressPlanInputs builds the evaluator's inputs from live state, replacing
// (or adding) the candidate deployment's spec.
func ingressPlanInputs(live LiveState, reservations []ingressplan.Reservation, nodeID, deploymentID uint64, candidate *apigen.DeploymentSpec) ingressplan.Inputs {
	in := ingressplan.Inputs{Reservations: reservations, Candidate: deploymentID}
	for _, node := range live.Nodes {
		in.Nodes = append(in.Nodes, ingressplan.Node{ID: node.ID, HostAddresses: ingressplan.HostAddresses(node.HostAddresses)})
	}
	for _, cfg := range live.Deployments {
		if cfg.Deployment.ID == deploymentID {
			continue
		}
		in.Deployments = append(in.Deployments, ingressplan.DeploymentFromSpec(cfg.Deployment.ID, cfg.Deployment.PlacementNodeID(), cfg.Deployment.Name, &cfg.Deployment.Spec))
	}
	if candidate != nil {
		name := ""
		if existing := live.Deployments[deploymentID]; existing != nil {
			name = existing.Deployment.Name
		}
		in.Deployments = append(in.Deployments, ingressplan.DeploymentFromSpec(deploymentID, nodeID, name, candidate))
	}
	return in
}

// ValidateNodeNetworkingClaims evaluates the candidate against every other
// deployment and the Web UI reservations and rejects the save on the first
// error; port collisions are decided on the listen selectors, not the
// inventory. A node selector must name a registered node, and until netproxy
// can dial backends on other machines it must be the deployment's own node:
// a route named for another node would validate and then publish nothing.
func ValidateNodeNetworkingClaims(live LiveState, reservations []ingressplan.Reservation, nodeID, deploymentID uint64, candidate *apigen.DeploymentSpec) error {
	if candidate == nil || candidate.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL {
		return nil
	}
	for i, route := range candidate.Networking.Ingress {
		for j, entry := range route.Listen {
			if !entry.Node.Present {
				continue
			}
			specific := entry.Node.Value.Value.Specific
			if specific == nil || specific.NodeID == 0 {
				continue
			}
			at := atNetworking.F(3).I(i).F(2).I(j).F(1).Alt(2).F(1)
			node := live.Nodes[specific.NodeID]
			if node == nil {
				return apigen.NoAccess(view, kNode, deployrules.InvalidConfigErrf("networking.ingress.listen.node: unknown node id %d", specific.NodeID), at)
			}
			if specific.NodeID != nodeID {
				return apigen.Breaks(apigen.LawDeploymentListenNodeIsOwnNode,
					deployrules.InvalidConfigErrf("networking.ingress.listen.node: ingress is served by the deployment's own node only; node %q cannot publish a route for a deployment on another node", node.Name), at)
			}
		}
	}
	// A deployment being created has no id yet; evaluate it under a sentinel
	// above every stored id so ordering rules still treat it as the newcomer.
	evalID := deploymentID
	if evalID == 0 {
		for id := range live.Deployments {
			if id >= evalID {
				evalID = id + 1
			}
		}
		if evalID == 0 {
			evalID = 1
		}
	}
	result := ingressplan.Evaluate(ingressPlanInputs(live, reservations, nodeID, evalID, candidate))
	for _, diag := range result.Errors {
		if diag.DeploymentID == evalID {
			return apigen.Breaks(diag.Law, deployrules.InvalidConfigErrf("%s", diag.Message), partAt(candidate, diag.Part)...)
		}
	}
	return nil
}

// partAt is the place of a part of the networking of the spec.
func partAt(spec *apigen.DeploymentSpec, part ingressplan.Part) []apigen.At {
	switch part.Kind {
	case ingressplan.RoutePart:
		return []apigen.At{atNetworking.F(3).I(part.Route)}
	case ingressplan.ForwardPart:
		protocol := apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP
		if part.UDP {
			protocol = apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_UDP
		}
		for i, pf := range spec.Networking.PortForwarding {
			if pf.Protocol == protocol && pf.HostPort == part.Port {
				return []apigen.At{atNetworking.F(2).I(i)}
			}
		}
	}
	return nil
}

// ValidateIngressAgainstSettings rejects a settings change whose Web UI
// listeners intersect an existing ingress claim. The caller holds the global
// store lock (SystemConfig.LockForUpdate).
func ValidateIngressAgainstSettings(live LiveState, primaryNodeID uint64, resolved *apigen.ClusterSettings) error {
	reservations := deployrules.LiteralReservations(primaryNodeID, resolved)
	result := ingressplan.Evaluate(ingressPlanInputs(live, reservations, 0, 0, nil))
	for _, diag := range result.Excluded {
		name := fmt.Sprintf("deployment %d", diag.DeploymentID)
		if cfg := live.Deployments[diag.DeploymentID]; cfg != nil {
			name = fmt.Sprintf("deployment %q", cfg.Deployment.Name)
		}
		return fmt.Errorf("%s: %s", name, diag.Message)
	}
	return nil
}

// validateIngressDomains refuses a deployment whose space the domain policies
// do not allow one of its ingress hostnames. It runs under the write lock, as
// policy writes do, so neither can slip past the other.
func validateIngressDomains(ctx context.Context, q *pq.Queries, dep *apigen.Deployment) error {
	if len(domainpolicy.Hostnames(&dep.Spec)) == 0 {
		return nil
	}
	rows, err := q.ListSpaceDomainPolicies(ctx)
	if err != nil {
		return err
	}
	policies := make([]apigen.SpaceDomainPolicy, 0, len(rows))
	for _, row := range rows {
		policies = append(policies, row.Value)
	}
	space, err := q.GetSpace(ctx, dep.SpaceID)
	if err != nil {
		return err
	}
	return deployrules.IngressDomainsAllowed(policies, space.Name, dep)
}

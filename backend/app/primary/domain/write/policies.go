package write

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"sort"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/networkpolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodeaccesspolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/spacedomainpolicies"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	spaceT             = apigen.CoreEntityType_CORE_ENTITY_SPACE
	deploymentT        = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	nodeT              = apigen.CoreEntityType_CORE_ENTITY_NODE
	networkPolicyT     = apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY
	spaceDomainPolicyT = apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY
	nodeAccessPolicyT  = apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY

	kSpace   = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE
	kCluster = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_CLUSTER
	kDomain  = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DOMAIN_POLICY
	kAccess  = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS
)

// found turns the error of a point read into no entity.
func found(e *apigen.CoreEntity, err error) (*apigen.CoreEntity, error) {
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return e, nil
}

// peerSpace is the space a peer of a network policy resolves to.
func peerSpace(v *View, peer *apigen.NetworkPolicyPeer) (uint64, bool) {
	switch target := peer.Target.Value; {
	case target.Space != nil:
		return target.Space.SpaceID, v.Exists(spaceT, target.Space.SpaceID)
	case target.Deployment != nil:
		if e := v.Entity(deploymentT, target.Deployment.DeploymentID); e != nil {
			return e.Value.Deployment.SpaceID, true
		}
	}
	return 0, false
}

func networkPolicyContent(v *View, policy *apigen.NetworkPolicy) (source, destination uint64, err error) {
	return networkpolicies.ValidateContent(policy, func(peer *apigen.NetworkPolicyPeer) (uint64, bool) { return peerSpace(v, peer) })
}

// A network policy opens the destination to the source, so its writer holds
// update on the space of the destination and sees the space of the source.
// A policy whose destination no longer resolves is written by a cluster
// admin.
func networkPolicyType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.NetworkPolicy == nil {
				return 0, false
			}
			return e.Value.NetworkPolicy.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetNetworkPolicy(ctx, id)
			if err != nil {
				return found(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NetworkPolicy: &row.Value}}, nil
		},
		Shape: func(after *apigen.CoreEntity) error { return networkpolicies.ValidateShape(after.Value.NetworkPolicy) },
		Authorize: func(v *View, a Access, c *Change) error {
			if c.Kind != pq.Create {
				if c.Before == nil {
					return networkpolicies.NotFoundErr
				}
				current := c.Before.Value.NetworkPolicy
				source, sourceOK := peerSpace(v, &current.Source)
				destination, destinationOK := peerSpace(v, &current.Destination)
				visible := !sourceOK && !destinationOK || sourceOK && a.SpaceVisible(source) || destinationOK && a.SpaceVisible(destination)
				if !visible {
					return networkpolicies.NotFoundErr
				}
				if !destinationOK {
					if !a.Can(update, kCluster, 0, 0) {
						return ErrDenied
					}
				} else if err := entityAccess(a, update, kSpace, destination, destination, networkpolicies.NotFoundErr); err != nil {
					return err
				}
			}
			if c.After == nil {
				return nil
			}
			source, destination, err := networkPolicyContent(v, c.After.Value.NetworkPolicy)
			if err != nil {
				return err
			}
			if err := entityAccess(a, update, kSpace, destination, destination, networkpolicies.PeerNotFoundErr); err != nil {
				return err
			}
			if !a.SpaceVisible(source) {
				return networkpolicies.PeerNotFoundErr
			}
			return nil
		},
		Context: func(v *View, c *Change) error {
			if c.After == nil {
				return nil
			}
			_, _, err := networkPolicyContent(v, c.After.Value.NetworkPolicy)
			return err
		},
	}
}

// clusterPolicy is the permissions of a policy of the cluster: a kind of
// entity with no space.
func clusterPolicy(kind apigen.AuthzEntityKind, notFound error) func(*View, Access, *Change) error {
	return func(_ *View, a Access, c *Change) error {
		if c.Kind == pq.Create {
			if !a.Can(create, kind, 0, 0) {
				return ErrDenied
			}
			return nil
		}
		if err := entityAccess(a, verbOf(c.Kind), kind, 0, c.ID, notFound); err != nil {
			return err
		}
		if c.Before == nil {
			return notFound
		}
		return nil
	}
}

func spaceDomainPolicyType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.SpaceDomainPolicy == nil {
				return 0, false
			}
			return e.Value.SpaceDomainPolicy.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetSpaceDomainPolicy(ctx, id)
			if err != nil {
				return found(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{SpaceDomainPolicy: &row.Value}}, nil
		},
		Shape: func(after *apigen.CoreEntity) error {
			return spacedomainpolicies.RequireNormal(after.Value.SpaceDomainPolicy)
		},
		Authorize: clusterPolicy(kDomain, spacedomainpolicies.NotFoundErr),
	}
}

// routesAllowed is the law that every published hostname is allowed to the
// deployment that holds it. It walks the deployments: no index holds the
// hostnames. A change of a space domain policy marks its key. A deployment
// that changes its hostnames is checked by its own rules.
func routesAllowed(v *View, _ []laws.Key) error {
	live := v.live()
	current := make([]*apigen.DeploymentRecord, 0, len(live.Deployments))
	for _, record := range live.Deployments {
		current = append(current, record)
	}
	sort.Slice(current, func(i, j int) bool { return current[i].Deployment.ID < current[j].Deployment.ID })
	err := spacedomainpolicies.RequireRoutesAllowed(v.ctx, v.q, v.domainPolicies(), current)
	if c := v.first(spaceDomainPolicyT); err != nil && c != nil {
		return c.refuse(err)
	}
	return err
}

func nodeAccessPolicyType() *Type {
	none := apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_NONE
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.NodeAccessPolicy == nil {
				return 0, false
			}
			return e.Value.NodeAccessPolicy.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetNodeAccessPolicy(ctx, id)
			if err != nil {
				return found(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NodeAccessPolicy: &row.Value}}, nil
		},
		Shape: func(after *apigen.CoreEntity) error {
			return nodeaccesspolicies.RequireNormal(after.Value.NodeAccessPolicy)
		},
		// A built-in policy is made by the primary. A write enables or
		// disables it, and never the one that lets every node run the
		// system space.
		Change: func(_ *View, c *Change) error {
			switch c.Kind {
			case pq.Create:
				if c.After.Value.NodeAccessPolicy.Builtin != none {
					return nodeaccesspolicies.BuiltinErr
				}
			case pq.Delete:
				if c.Before.Value.NodeAccessPolicy.Builtin != none {
					return nodeaccesspolicies.BuiltinErr
				}
			case pq.Update:
				before, after := c.Before.Value.NodeAccessPolicy, c.After.Value.NodeAccessPolicy
				if before.Builtin == none && after.Builtin == none {
					return nil
				}
				if !nodeaccess.SameDefinition(*before, *after) {
					return nodeaccesspolicies.BuiltinErr
				}
				if after.Disabled && after.Builtin == apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_SYSTEM {
					return nodeaccesspolicies.AlwaysEnabledErr
				}
			}
			return nil
		},
		Authorize: clusterPolicy(kAccess, nodeaccesspolicies.NotFoundErr),
	}
}

// placementsAllowed is the law that the node access policies let each node
// run the spaces of the deployments placed on it. A key is a node and a
// space, held by the deployments of the space on the node.
func placementsAllowed(v *View, keys []laws.Key) error {
	var policies []apigen.NodeAccessPolicy
	for _, e := range v.All(nodeAccessPolicyT) {
		policies = append(policies, *e.Value.NodeAccessPolicy)
	}
	policy := v.first(nodeAccessPolicyT)
	var stranded []string
	var holders []laws.Holder
	for _, k := range keys {
		placed := v.Holders(k)
		if len(placed) == 0 {
			continue
		}
		decision := nodeaccess.Decide(policies, k.A, nodeaccess.Run, k.B)
		if decision.Allowed {
			continue
		}
		space, node := v.Entity(spaceT, k.B).Value.Space.Name, v.Entity(nodeT, k.A).Value.Node.Operator.Name
		if c := v.written(placed); c != nil && policy == nil {
			refusal := deployments.NodeSpaceNotAllowedErr
			refusal.DisplayErr = nodeaccess.Refusal(node, space, decision)
			return c.refuse(refusal)
		}
		for _, h := range placed {
			name := v.Entity(deploymentT, h.ID).Value.Deployment.Name
			stranded = append(stranded, fmt.Sprintf("deployment %q of space %q on node %q", name, space, node))
		}
		holders = append(holders, placed...)
	}
	if len(stranded) == 0 {
		return nil
	}
	const maxShown = 5
	if total := len(stranded); total > maxShown {
		stranded = append(stranded[:maxShown:maxShown], fmt.Sprintf("%d more", total-maxShown))
	}
	refusal := nodeaccesspolicies.PlacementsInUseErr
	refusal.DisplayErr = "This change would leave deployments on nodes that may no longer run them: " + strings.Join(stranded, "; ")
	if policy != nil {
		return policy.refuse(refusal)
	}
	if c := v.written(holders); c != nil {
		return c.refuse(refusal)
	}
	return refusal
}

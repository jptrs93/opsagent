package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"sort"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/netpolicy"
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

// entityFound turns the error of a point read into no entity.
func entityFound(e *apigen.CoreEntity, err error) (*apigen.CoreEntity, error) {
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

// The places of the peers of a network policy.
var sourceAt, destinationAt = apigen.At{}.F(3), apigen.At{}.F(4)

// peerRef is the kind of the entity a peer names and the place of its id
// in the peer at.
func peerRef(peer *apigen.NetworkPolicyPeer, at apigen.At) (apigen.AuthzEntityKind, apigen.At) {
	if peer.Target.Value.Deployment != nil {
		return kDeployment, at.F(1).Alt(2).F(1)
	}
	return kSpace, at.F(1).Alt(1).F(1)
}

// namedPeer is the space of a peer that a network policy names. A peer
// that does not exist is refused at the place of its id.
func namedPeer(v *View, peer *apigen.NetworkPolicyPeer, at apigen.At) (uint64, error) {
	space, ok := peerSpace(v, peer)
	if !ok {
		kind, ref := peerRef(peer, at)
		return 0, apigen.NoAccess(view, kind, netpolicy.PeerNotFoundErr, ref)
	}
	return space, nil
}

// networkPolicyContent is the rules of a network policy that read its
// peers: both exist, and they are in different spaces. It returns the two
// spaces.
func networkPolicyContent(v *View, policy *apigen.NetworkPolicy) (source, destination uint64, err error) {
	if source, err = namedPeer(v, &policy.Source, sourceAt); err != nil {
		return 0, 0, err
	}
	if destination, err = namedPeer(v, &policy.Destination, destinationAt); err != nil {
		return 0, 0, err
	}
	if source == destination {
		return 0, 0, apigen.Breaks(apigen.LawNetworkPolicyPeersInDifferentSpaces, netpolicy.RedundantErr, sourceAt, destinationAt)
	}
	return source, destination, nil
}

// networkPolicyHeld is the permission to change or delete a network policy
// the state holds.
func networkPolicyHeld(v *View, a Access, current *apigen.NetworkPolicy) error {
	source, sourceOK := peerSpace(v, &current.Source)
	destination, destinationOK := peerSpace(v, &current.Destination)
	visible := !sourceOK && !destinationOK || sourceOK && a.SpaceVisible(source) || destinationOK && a.SpaceVisible(destination)
	if !visible {
		return apigen.NoAccess(view, kSpace, netpolicy.NotFoundErr)
	}
	if !destinationOK {
		if !a.Can(update, kCluster, 0, 0) {
			return apigen.NoAccess(update, kCluster, ErrDenied)
		}
		return nil
	}
	return entityAccess(a, update, kSpace, destination, destination, netpolicy.NotFoundErr)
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
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NetworkPolicy: &row.Value}}, nil
		},
		Authorize: func(v *View, a Access, c *Change) error {
			if c.Kind != pq.Create {
				if c.Before == nil {
					return apigen.NoAccess(view, kSpace, netpolicy.NotFoundErr)
				}
				if err := networkPolicyHeld(v, a, c.Before.Value.NetworkPolicy); err != nil {
					return err
				}
			}
			if c.After == nil {
				return nil
			}
			policy := c.After.Value.NetworkPolicy
			source, destination, err := networkPolicyContent(v, policy)
			if err != nil {
				return err
			}
			_, sourceRef := peerRef(&policy.Source, sourceAt)
			_, destinationRef := peerRef(&policy.Destination, destinationAt)
			if !a.Can(view, kSpace, destination, destination) {
				return apigen.NoAccess(view, kSpace, netpolicy.PeerNotFoundErr, destinationRef)
			}
			if !a.Can(update, kSpace, destination, destination) {
				return apigen.NoAccess(update, kSpace, ErrDenied, destinationRef)
			}
			if !a.SpaceVisible(source) {
				return apigen.NoAccess(view, kSpace, netpolicy.PeerNotFoundErr, sourceRef)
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
				return apigen.NoAccess(create, kind, ErrDenied)
			}
			return nil
		}
		if err := entityAccess(a, verbOf(c.Kind), kind, 0, c.ID, notFound); err != nil {
			return err
		}
		if c.Before == nil {
			return apigen.NoAccess(view, kind, notFound)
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
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{SpaceDomainPolicy: &row.Value}}, nil
		},
		Authorize: clusterPolicy(kDomain, laws.SpaceDomainPolicyNotFoundErr),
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
	err := RequireRoutesAllowed(v.ctx, v.q, v.domainPolicies(), current)
	if c := v.first(spaceDomainPolicyT); err != nil && c != nil {
		return c.refuse(err)
	}
	return err
}

func nodeAccessPolicyType() *Type {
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
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NodeAccessPolicy: &row.Value}}, nil
		},
		Authorize: clusterPolicy(kAccess, laws.NodeAccessPolicyNotFoundErr),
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
			refusal := deployrules.NodeSpaceNotAllowedErr
			refusal.DisplayErr = nodeaccess.Refusal(node, space, decision)
			return c.refuse(apigen.Breaks(apigen.LawDeploymentAndSchedulingPlacementsAllowed, refusal))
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
	inUse := laws.NodeAccessPolicyPlacementsInUseErr
	inUse.DisplayErr = "This change would leave deployments on nodes that may no longer run them: " + strings.Join(stranded, "; ")
	refusal := apigen.Breaks(apigen.LawDeploymentAndSchedulingPlacementsAllowed, inUse)
	if policy != nil {
		return policy.refuse(refusal)
	}
	if c := v.written(holders); c != nil {
		return c.refuse(refusal)
	}
	return refusal
}

// RequireRoutesAllowed refuses a policy set under which a hostname would no
// longer be allowed to a deployment that holds it: the current version of
// every deployment, which the caller gives, and the version every instance
// that is not final runs.
func RequireRoutesAllowed(ctx context.Context, q *pq.Queries, policies []apigen.SpaceDomainPolicy, deployments []*apigen.DeploymentRecord) error {
	type versionKey struct {
		deploymentID uint64
		version      uint32
	}
	seen := make(map[versionKey]struct{}, len(deployments))
	for _, record := range deployments {
		seen[versionKey{record.Deployment.ID, record.Version()}] = struct{}{}
	}
	pinned := map[versionKey]struct{}{}
	instances, err := q.ListNonFinalInstances(ctx)
	if err != nil {
		return err
	}
	for _, instance := range instances {
		key := versionKey{instance.Value.Deployment.DeploymentID, instance.Value.Deployment.Version}
		if _, ok := seen[key]; ok {
			continue
		}
		seen[key] = struct{}{}
		pinned[key] = struct{}{}
		record, err := q.GetDeploymentVersion(ctx, key.deploymentID, key.version)
		if err != nil {
			return err
		}
		deployments = append(deployments, record)
	}
	spaceNames := map[uint64]string{}
	var stranded []string
	for _, record := range deployments {
		dep := &record.Deployment
		for _, hostname := range domainpolicy.Hostnames(&dep.Spec) {
			decision := domainpolicy.Decide(policies, dep.SpaceID, hostname)
			if decision.Allowed {
				continue
			}
			name, ok := spaceNames[dep.SpaceID]
			if !ok {
				space, err := q.GetSpace(ctx, dep.SpaceID)
				if err != nil {
					return err
				}
				name = space.Name
				spaceNames[dep.SpaceID] = name
			}
			held := fmt.Sprintf("%s of deployment %q in space %q", hostname, dep.Name, name)
			if _, ok := pinned[versionKey{dep.ID, record.Version()}]; ok {
				held += fmt.Sprintf(" (version %d, which an instance still runs)", record.Version())
			}
			stranded = append(stranded, held)
		}
	}
	if len(stranded) == 0 {
		return nil
	}
	const maxShown = 5
	total := len(stranded)
	if total > maxShown {
		stranded = append(stranded[:maxShown:maxShown], fmt.Sprintf("%d more", total-maxShown))
	}
	e := laws.SpaceDomainPolicyRoutesInUseErr
	e.DisplayErr = "This change would leave published hostnames without permission: " + strings.Join(stranded, "; ")
	return apigen.Breaks(apigen.LawDeploymentAndSchedulingPublishedHostnamesAllowed, e)
}

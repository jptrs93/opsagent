package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/netip"
	"strings"

	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/lib/noderesources"
)

// nodeConnected reports whether the last status of the node states a
// connection to the primary.
func nodeConnected(ctx context.Context, q *pq.Queries, nodeID uint64) bool {
	status, err := q.LatestNodeObservedStatus(ctx, nodeID)
	if err != nil {
		panic(fmt.Sprintf("LatestNodeObservedStatus: %v", err))
	}
	return status.IsConnected
}

// canDeleteDeployment reports whether every live assignment for the deployment
// permits deletion. Checking only the newest is not enough: mid-rollover it can
// be STOPPED while an older instance is still RUNNING.
func canDeleteDeployment(connected func(uint64) bool, primaryNodeID uint64, cfg *apigen.DeploymentRecord, statuses []apigen.InstanceStatus) bool {
	if len(statuses) == 0 {
		return !cfg.WorkloadRunning()
	}
	for i := range statuses {
		if !instancePermitsDelete(connected, primaryNodeID, cfg, statuses[i]) {
			return false
		}
	}
	return true
}

func instancePermitsDelete(connected func(uint64) bool, primaryNodeID uint64, cfg *apigen.DeploymentRecord, status apigen.InstanceStatus) bool {
	running := status.Runner.Value.Status
	if running == apigen.RunningStatus_RUNNING_STATUS_STOPPED {
		return true
	}
	if running != apigen.RunningStatus_RUNNING_STATUS_RUNNING && running != apigen.RunningStatus_RUNNING_STATUS_UNSPECIFIED {
		return false
	}
	if cfg.Deployment.PlacementNodeID() == 0 || cfg.Deployment.PlacementNodeID() == primaryNodeID {
		return false
	}
	return !connected(cfg.Deployment.PlacementNodeID())
}

// queryResolver answers the rules of a spec from the tables.
type queryResolver struct{ q *pq.Queries }

func rowFound(err error) bool {
	if errors.Is(err, sql.ErrNoRows) {
		return false
	}
	if err != nil {
		panic(fmt.Sprintf("reading a value version: %v", err))
	}
	return true
}

func (r queryResolver) AssetVersionExists(ref apigen.ValueRef) bool {
	_, err := r.q.GetAssetVersionJoined(context.Background(), ref)
	return rowFound(err)
}

func (r queryResolver) SecretVersionExists(ref apigen.ValueRef) bool {
	_, err := r.q.GetSecretVersion(context.Background(), ref)
	return rowFound(err)
}

func (r queryResolver) ResolvePlainValue(ref apigen.ValueRef) (string, bool) {
	j, err := r.q.GetPlainValueVersionJoined(context.Background(), ref)
	if !rowFound(err) {
		return "", false
	}
	return j.Version.Value, true
}

// ValidateSpec is the spec in its normal form, with every value version it
// pins read from the tables.
func ValidateSpec(q *pq.Queries, spec *apigen.DeploymentSpec) (*apigen.DeploymentSpec, error) {
	resolver := queryResolver{q}
	return deployrules.ValidateSpecWithResolvers(spec, resolver, resolver, resolver)
}

func validateAddressEnvRefs(live LiveState, nodeID, deploymentID, spaceID uint64, spec *apigen.DeploymentSpec) error {
	if spec == nil || spec.Container() == nil {
		return nil
	}
	configs := live.Deployments
	for key, value := range spec.Container().Runtime.EnvVars {
		address := value.Value.Address
		if address == nil {
			continue
		}
		at := atRuntime.F(2).K(key).Alt(5)
		targetID := address.DeploymentID
		if targetID == deploymentID && deploymentID != 0 {
			return apigen.Breaks(apigen.LawDeploymentAddressRefsResolve,
				deployrules.InvalidConfigErrf("container1Spec.runtime.envVars.%s: deployment cannot reference its own address", key), at.F(1))
		}
		target := configs[targetID]
		if target == nil {
			return apigen.NoAccess(view, kDeployment,
				deployrules.InvalidConfigErrf("container1Spec.runtime.envVars.%s: unknown address deployment id %d", key, targetID), at.F(1))
		}
		if target.Deployment.Spec.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL {
			return apigen.Breaks(apigen.LawDeploymentAddressRefsResolve,
				deployrules.InvalidConfigErrf("container1Spec.runtime.envVars.%s: address deployment must use virtual networking", key), at.F(1))
		}
		if target.Deployment.SpaceID != address.SpaceID {
			return apigen.Breaks(apigen.LawDeploymentAddressRefsResolve,
				deployrules.InvalidConfigErrf("container1Spec.runtime.envVars.%s: address space does not match deployment", key), at.F(2))
		}
		if target.Deployment.SpaceID != spaceID && target.Deployment.SpaceID != laws.DefaultSpaceID {
			return apigen.Breaks(apigen.LawDeploymentAddressRefsInReach,
				deployrules.InvalidConfigErrf("container1Spec.runtime.envVars.%s: address deployment %q lives in space %d and cannot be referenced from a deployment in space %d", key, target.Deployment.Name, target.Deployment.SpaceID, spaceID), at.F(1))
		}
	}
	return nil
}

func validateCrossDeploymentMountSources(live LiveState, spec *apigen.DeploymentSpec, nodeID, currentID, spaceID uint64) error {
	if spec == nil || spec.Container() == nil {
		return nil
	}
	for i, mount := range spec.Container().Runtime.CrossDeploymentMounts {
		at := atRuntime.F(6).I(i).F(1)
		if mount.DeploymentID == currentID && currentID != 0 {
			return apigen.Breaks(apigen.LawDeploymentCrossDeploymentMountsResolve,
				deployrules.InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts: a deployment cannot mount its own default volume"), at)
		}
		source := live.Deployments[mount.DeploymentID]
		if source == nil {
			return apigen.NoAccess(view, kDeployment,
				deployrules.InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts: source deployment %d does not exist", mount.DeploymentID), at)
		}
		if source.Deployment.PlacementNodeID() != nodeID {
			return apigen.Breaks(apigen.LawDeploymentCrossDeploymentMountsResolve,
				deployrules.InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts: source deployment %d is on a different node", mount.DeploymentID), at)
		}
		if source.Deployment.SpaceID != spaceID && source.Deployment.SpaceID != laws.DefaultSpaceID {
			return apigen.Breaks(apigen.LawDeploymentMountSourcesInReach,
				deployrules.InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts: source deployment %q lives in space %d and cannot be mounted from a deployment in space %d", source.Deployment.Name, source.Deployment.SpaceID, spaceID), at)
		}
		container := source.Deployment.Spec.Container()
		if container == nil || container.Runtime.DefaultVolume.Disabled {
			return apigen.Breaks(apigen.LawDeploymentCrossDeploymentMountsResolve,
				deployrules.InvalidConfigErrf("container1Spec.runtime.crossDeploymentMounts: source deployment %d has no default volume", mount.DeploymentID), at)
		}
	}
	return nil
}

// NormalDeployment is the deployment d in the form a write states it, with existing
// the version before it and nil in a create: the spec as ValidateSpec
// returns it, and no workload version on a stopped deployment whose version
// source changed. A spec that differs from the one before it in its
// workload version alone is taken as it is, so a certificate that expired
// since does not refuse a stop. A pin on a plain value version or a secret
// version of staged resolves.
func NormalDeployment(q *pq.Queries, existing *apigen.DeploymentRecord, d *apigen.Deployment, staged Staged) (*apigen.Deployment, error) {
	updated := &apigen.DeploymentRecord{Deployment: *d}
	if existing != nil && deployrules.SpecKept(existing, &d.Spec) {
		spec, err := deployrules.CloneSpec(&d.Spec)
		if err != nil {
			return nil, deployrules.InvalidConfigErrf("spec is invalid: %v", err)
		}
		updated.Deployment.Spec = *spec
	} else {
		resolver := stagedValues{queryResolver{q}, staged}
		spec, err := deployrules.ValidateSpecWithResolvers(&d.Spec, resolver.rows, resolver, resolver)
		if err != nil {
			return nil, unresolved(q, d, staged, deployrules.RefersToNothing(d, err))
		}
		updated.Deployment.Spec = *spec
	}
	if existing != nil && !updated.WorkloadRunning() && !deployrules.SameDesiredVersionSource(&existing.Deployment.Spec, &updated.Deployment.Spec) {
		if err := updated.SetWorkloadState("", false); err != nil {
			return nil, deployrules.InvalidConfigErrf("spec: %v", err)
		}
	}
	return &updated.Deployment, nil
}

// Among is the entities the rules of a deployment read, in the state a
// write would leave.
type Among struct {
	Live           LiveState
	DomainPolicies []apigen.SpaceDomainPolicy
	SpaceName      string
	Staged         Staged
}

// stagedValues answers a pin from the value versions a write makes and then
// from the rows.
type stagedValues struct {
	rows   queryResolver
	staged Staged
}

func (r stagedValues) SecretVersionExists(ref apigen.ValueRef) bool {
	if _, ok := r.staged.at(apigen.CoreEntityType_CORE_ENTITY_SECRET, ref); ok {
		return true
	}
	return r.rows.SecretVersionExists(ref)
}

func (r stagedValues) ResolvePlainValue(ref apigen.ValueRef) (string, bool) {
	if _, ok := r.staged.at(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref); ok {
		return "", true
	}
	return r.rows.ResolvePlainValue(ref)
}

// CheckDeploymentAmong is the rules of a create or an update that read other
// entities. existing is nil in a create. The laws of the identity, the
// volume and the placement of a deployment are not among them.
func CheckDeploymentAmong(ctx context.Context, q *pq.Queries, reservations []ingressplan.Reservation, among Among, existing, updated *apigen.DeploymentRecord) error {
	dep := &updated.Deployment
	if err := deployrules.IngressDomainsAllowed(among.DomainPolicies, among.SpaceName, dep); err != nil {
		return err
	}
	if existing != nil {
		return updateRules(ctx, q, among.Live, reservations, existing, updated, among.Staged)
	}
	if among.Live.Nodes[dep.PlacementNodeID()] == nil {
		return apigen.Breaks(apigen.LawDeploymentPlacementNodesAreMembers, deployrules.InvalidConfigErrf("node is not registered"), atPlacementNode)
	}
	if err := validateNodeNotDraining(among.Live, updated, nil); err != nil {
		return err
	}
	if err := validateResourcesWithinCapacity(among.Live, updated, nil); err != nil {
		return err
	}
	return specRules(ctx, q, among.Live, reservations, dep, among.Staged)
}

// CheckDeploymentDelete is the rules of a delete. A deployment whose instances still
// run is deleted only from a node that is not the primary and whose last
// status states no connection. live is the state the write would
// leave, and holds the instances of the deployment.
func CheckDeploymentDelete(ctx context.Context, q *pq.Queries, primaryNodeID uint64, live LiveState, existing *apigen.DeploymentRecord) error {
	connected := func(nodeID uint64) bool { return nodeConnected(ctx, q, nodeID) }
	statuses := []apigen.InstanceStatus{}
	for _, entry := range live.Scheduled {
		if entry.Instance.Deployment.DeploymentID == existing.Deployment.ID {
			statuses = append(statuses, entry.Status.Value)
		}
	}
	if !canDeleteDeployment(connected, primaryNodeID, existing, statuses) {
		return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_DEPLOYMENT_NOT_STOPPED, deployrules.InvalidConfigErrf("deployment must be stopped before deletion"))
	}
	ids := deployrules.IDSet([]uint64{existing.Deployment.ID})
	if details := RefDetails(ctx, q, live, ids, deployrules.AddressRefIDs); len(details) > 0 {
		return apigen.Breaks(apigen.LawAddressEnvDeploymentIdExists, deployrules.ReferenceInUseDetailErr("Deployment address", details))
	}
	if details := RefDetails(ctx, q, live, ids, deployrules.CrossDeploymentMountSourceIDs); len(details) > 0 {
		return apigen.Breaks(apigen.LawCrossDeploymentMountDeploymentIdExists, deployrules.ReferenceInUseDetailErr("Deployment volume", details))
	}
	return nil
}

// Call under the write lock: a node access policy write checks placements
// under the same lock, so neither can slip past the other.
func validateNodeAllowsSpace(ctx context.Context, q *pq.Queries, live LiveState, nodeID, spaceID uint64) error {
	node := live.Nodes[nodeID]
	if node == nil {
		return apigen.Breaks(apigen.LawDeploymentPlacementNodesAreMembers, deployrules.InvalidConfigErrf("node is not registered"), atPlacementNode)
	}
	policies, err := q.NodeAccessPolicyValues(ctx)
	if err != nil {
		return err
	}
	decision := nodeaccess.Decide(policies, nodeID, nodeaccess.Run, spaceID)
	if decision.Allowed {
		return nil
	}
	space, err := q.GetSpace(ctx, spaceID)
	if err != nil {
		return err
	}
	e := deployrules.NodeSpaceNotAllowedErr
	e.DisplayErr = nodeaccess.Refusal(node.Name, space.Name, decision)
	return apigen.Breaks(apigen.LawDeploymentAndSchedulingPlacementsAllowed, e, atPlacementNode)
}

func validateNodeNotDraining(live LiveState, updated, existing *apigen.DeploymentRecord) error {
	node := live.Nodes[updated.Deployment.PlacementNodeID()]
	if node == nil || node.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING {
		return nil
	}
	if existing != nil && existing.Deployment.PlacementNodeID() == updated.Deployment.PlacementNodeID() && !updated.WorkloadRunning() {
		return nil
	}
	return apigen.Breaks(apigen.LawDeploymentStoppedAfterWriteOnDrainingNode, deployrules.NodeDrainingErr, atRunning)
}

// validateResourcesWithinCapacity is the law that a deployment states no
// more of a resource than its node has. It reads the total capacity and not
// what is free. An update that leaves the resources as they were is not
// checked, so a deployment on a node whose capacity fell can still be
// stopped and edited.
func validateResourcesWithinCapacity(live LiveState, updated, existing *apigen.DeploymentRecord) error {
	resources := updated.Deployment.Resources()
	need := noderesources.Of(resources)
	if need.Zero() {
		return nil
	}
	if existing != nil && noderesources.Of(existing.Deployment.Resources()).Equal(need) {
		return nil
	}
	node := live.Nodes[updated.Deployment.PlacementNodeID()]
	if node == nil {
		return nil
	}
	breaks := func(at apigen.At, format string, args ...any) error {
		return apigen.Breaks(apigen.LawDeploymentResourcesWithinNodeCapacity, deployrules.InvalidConfigErrf(format, args...), at)
	}
	if !node.Capacity.Present {
		return breaks(atResources, "node %s states no capacity, so a deployment on it states no resources", node.Name)
	}
	total := noderesources.Total(node.Capacity.Value)
	if need.MemoryBytes > total.MemoryBytes {
		return breaks(atResources.F(1), "the deployment states %d bytes of memory and node %s has %d", need.MemoryBytes, node.Name, total.MemoryBytes)
	}
	if need.CPUMillis > total.CPUMillis {
		return breaks(atResources.F(2), "the deployment states %d thousandths of a CPU and node %s has %d", need.CPUMillis, node.Name, total.CPUMillis)
	}
	for i, d := range resources.Devices {
		if uint64(d.Count) > total.Devices[d.Kind] {
			return breaks(atResources.F(4).I(i).F(2), "the deployment states %d devices of a kind and node %s has %d", d.Count, node.Name, total.Devices[d.Kind])
		}
	}
	return nil
}

func validateNoDuplicateIdentity(live LiveState, updated *apigen.DeploymentRecord) error {
	for _, other := range live.Deployments {
		if other.Deployment.ID == updated.Deployment.ID {
			continue
		}
		if storage.DeploymentKeyMatches(other.Deployment, updated.Deployment.PlacementNodeID(), updated.Deployment.SpaceID, updated.Deployment.Name) {
			return apigen.Breaks(apigen.LawDeploymentAndSchedulingDeploymentIdentity, deployrules.DuplicateErr, atDeploymentName)
		}
	}
	return nil
}

// validateVolumeHolder is the backstop of the rule that no two live
// deployments resolve to one volume. live must not hold a deployment the same
// commit deletes.
func validateVolumeHolder(live LiveState, deploymentID, volumeID uint64) error {
	for _, other := range live.Deployments {
		if other.Deployment.ID == deploymentID || other.Deleted || other.Deployment.ResolvedVolumeID() != volumeID {
			continue
		}
		e := deployrules.VolumeHeldErr
		e.DisplayErr = fmt.Sprintf("Volume %d is held by deployment %d", volumeID, other.Deployment.ID)
		return apigen.Breaks(apigen.LawDeploymentVolumeHeldOnce, e)
	}
	return nil
}

func deploymentCreateChecks(ctx context.Context, q *pq.Queries, live LiveState, reservations []ingressplan.Reservation, updated *apigen.DeploymentRecord) []func() error {
	dep := &updated.Deployment
	return []func() error{
		func() error { return validateNoDuplicateIdentity(live, updated) },
		func() error { return validateNodeAllowsSpace(ctx, q, live, dep.PlacementNodeID(), dep.SpaceID) },
		func() error { return validateNodeNotDraining(live, updated, nil) },
		func() error { return validateResourcesWithinCapacity(live, updated, nil) },
		func() error {
			return ValidateNodeNetworkingClaims(live, reservations, dep.PlacementNodeID(), dep.ID, &dep.Spec)
		},
		func() error {
			return validateAddressEnvRefs(live, dep.PlacementNodeID(), dep.ID, dep.SpaceID, &dep.Spec)
		},
		func() error {
			return validateCrossDeploymentMountSources(live, &dep.Spec, dep.PlacementNodeID(), dep.ID, dep.SpaceID)
		},
		func() error { return issuedNamesAreOwn(dep) },
		func() error { return validateIngressDomains(ctx, q, dep) },
		func() error { return validateAcmeMethods(live, dep) },
		func() error { return validateRefSpaces(ctx, q, &dep.Spec, dep.SpaceID, nil) },
	}
}

func validateDeploymentUpdate(ctx context.Context, q *pq.Queries, live LiveState, reservations []ingressplan.Reservation, updated *apigen.DeploymentRecord, expectedBlockSeq int64, staged *StagedClone) error {
	existing := live.Deployments[updated.Deployment.ID]
	if existing == nil || existing.Deleted {
		return apigen.NoAccess(view, kDeployment, deployrules.NotFoundErr)
	}
	if expectedBlockSeq != 0 && existing.BlockSeq() > expectedBlockSeq {
		return deployrules.InvalidConfigErrf("deployment %d changed since it was loaded", existing.Deployment.ID)
	}
	if err := deployrules.CheckChange(existing, updated); err != nil {
		return err
	}
	dep := &updated.Deployment
	if err := validateIngressDomains(ctx, q, dep); err != nil {
		return err
	}
	return updateRules(ctx, q, live, reservations, existing, updated, stagedClone(staged))
}

// updateRules is the rules of an update that read other entities, but for
// the hostnames the space may publish.
func updateRules(ctx context.Context, q *pq.Queries, live LiveState, reservations []ingressplan.Reservation, existing, updated *apigen.DeploymentRecord, staged Staged) error {
	dep := &updated.Deployment
	if err := validateNodeNotDraining(live, updated, existing); err != nil {
		return err
	}
	if err := validateResourcesWithinCapacity(live, updated, existing); err != nil {
		return err
	}
	if dep.Spec.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL &&
		UsesAddressID(live, deployrules.IDSet([]uint64{dep.ID})) {
		return apigen.Breaks(apigen.LawDeploymentAddressRefsResolve,
			deployrules.InvalidConfigErrf("deployment networking cannot leave virtual mode while address references exist"), atNetworking.F(1))
	}
	return specRules(ctx, q, live, reservations, dep, staged)
}

// specRules is the rules of a spec that read other entities: the claims of
// the node, the deployments it names, and the values it pins.
func specRules(ctx context.Context, q *pq.Queries, live LiveState, reservations []ingressplan.Reservation, dep *apigen.Deployment, staged Staged) error {
	node := dep.PlacementNodeID()
	if err := ValidateNodeNetworkingClaims(live, reservations, node, dep.ID, &dep.Spec); err != nil {
		return err
	}
	if err := validateAddressEnvRefs(live, node, dep.ID, dep.SpaceID, &dep.Spec); err != nil {
		return err
	}
	if err := validateCrossDeploymentMountSources(live, &dep.Spec, node, dep.ID, dep.SpaceID); err != nil {
		return err
	}
	if err := issuedNamesAreOwn(dep); err != nil {
		return err
	}
	if err := validateAcmeMethods(live, dep); err != nil {
		return err
	}
	return validateRefSpaces(ctx, q, &dep.Spec, dep.SpaceID, staged)
}

// issuedNamesAreOwn is the two laws on the extra names of the issued TLS
// mount: a name of the internal zone is of the space of the deployment, and
// an address of the cluster network is an address of the deployment.
func issuedNamesAreOwn(dep *apigen.Deployment) error {
	err := deployrules.ValidateIssuedTLSNames(&dep.Spec, dep.ID, dep.SpaceID)
	if err == nil {
		return nil
	}
	prefix, hasPrefix := network.Default.PrefixValue()
	for i, name := range dep.Spec.Container().Runtime.IssuedTlsMount.Value.ExtraNames {
		if network.ValidateIssuedName(name, int32(dep.SpaceID), int32(dep.ID), prefix, hasPrefix) == nil {
			continue
		}
		law := apigen.LawDeploymentIssuedNamesInOwnZone
		if _, notAnAddress := netip.ParseAddr(strings.TrimSuffix(strings.ToLower(strings.TrimSpace(name)), ".")); notAnAddress == nil {
			law = apigen.LawDeploymentIssuedAddressesAreOwn
		}
		return apigen.Breaks(law, err, atRuntime.F(11).F(2).I(i))
	}
	return err
}

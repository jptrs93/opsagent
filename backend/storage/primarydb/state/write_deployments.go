package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/clustersettings"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const kDeployment = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT

// The places of the parts of a deployment that a refusal names.
var (
	atDeploymentName   = apigen.At{}.F(2)
	atDeploymentSpace  = apigen.At{}.F(3)
	atContainer        = apigen.At{}.F(4).F(1).Alt(1)
	atRuntime          = atContainer.F(2)
	atResources        = atRuntime.F(12)
	atNetworking       = apigen.At{}.F(4).F(2)
	atServiceAccount   = apigen.At{}.F(4).F(3)
	atRunning          = apigen.At{}.F(5).F(1)
	atPlacementNode    = apigen.At{}.F(5).F(2).Alt(1).F(1).I(0)
	atDeploymentVolume = apigen.At{}.F(6)
)

var kindOfValue = map[apigen.CoreEntityType]apigen.AuthzEntityKind{secretT: kSecret, plainValueT: kPlainValue, assetT: kAsset}

// Denied is ErrDenied with the permission the author lacks.
type Denied struct{ Detail string }

func (d *Denied) Error() string        { return "access denied: " + d.Detail }
func (d *Denied) Is(target error) bool { return target == ErrDenied }

func recordOf(e *apigen.CoreEntity, version uint32) *apigen.DeploymentRecord {
	if e == nil {
		return nil
	}
	return &apigen.DeploymentRecord{
		Deployment: *e.Value.Deployment,
		Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: version}},
	}
}

// live is the deployments, the member nodes and the instances of the state
// the write would leave. The rules of a deployment walk it.
func (v *View) live() LiveState {
	if v.liveState != nil {
		return *v.liveState
	}
	live, err := ReadLiveState(v.ctx, v.q)
	if err != nil {
		panic(fmt.Sprintf("read live state: %v", err))
	}
	for h, c := range v.changes {
		switch h.Type {
		case deploymentT:
			delete(live.Deployments, h.ID)
			if c.After != nil {
				live.Deployments[h.ID] = recordOf(c.After, c.Version)
			}
		case nodeT:
			if node := live.Nodes[h.ID]; node != nil {
				written := *node
				written.Name, written.Status = c.After.Value.Node.Operator.Name, c.After.Value.Node.Status
				live.Nodes[h.ID] = &written
			}
		}
	}
	v.liveState = &live
	return live
}

func (v *View) domainPolicies() []apigen.SpaceDomainPolicy {
	var out []apigen.SpaceDomainPolicy
	for _, e := range v.All(spaceDomainPolicyT) {
		out = append(out, *e.Value.SpaceDomainPolicy)
	}
	return out
}

func deploymentType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.Deployment == nil {
				return 0, false
			}
			return e.Value.Deployment.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			record, err := q.GetLatestDeployment(ctx, id)
			if err != nil || record.Deleted {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: &record.Deployment}}, nil
		},
		Authorize: func(v *View, a Access, c *Change) error {
			var saved, proposed *apigen.DeploymentSpec
			spaceID := uint64(0)
			if c.After != nil {
				proposed, spaceID = &c.After.Value.Deployment.Spec, c.After.Value.Deployment.SpaceID
			}
			if c.Before != nil {
				saved, spaceID = &c.Before.Value.Deployment.Spec, c.Before.Value.Deployment.SpaceID
			}
			if err := require(a, c, deployrules.NotFoundErr, spaceID, c.ID, kDeployment); err != nil {
				return err
			}
			if proposed == nil {
				return nil
			}
			if err := SpecAccess(a, saved, proposed, spaceID, c.ID); err != nil {
				return err
			}
			return ViewOfAddedRefs(v.ctx, v.q, a, saved, proposed)
		},
		Normal: func(v *View, c *Change) error {
			if c.After == nil {
				return nil
			}
			normal, err := NormalDeployment(v.q, recordOf(c.Before, 0), c.After.Value.Deployment, v.staged())
			if err != nil {
				return err
			}
			if equal(c.After, &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: normal}}) {
				return nil
			}
			if normal.Spec.WorkloadVersion() == "" && c.After.Value.Deployment.Spec.WorkloadVersion() != "" {
				return apigen.Breaks(apigen.LawDeploymentVersionClearedOnSourceChange, deployrules.NotNormalErr, atContainer.F(3))
			}
			return deployrules.NotNormalErr
		},
		Context: func(v *View, c *Change) error {
			existing := recordOf(c.Before, 0)
			if c.After == nil {
				return CheckDeploymentDelete(v.ctx, v.q, v.e.self, v.live(), existing)
			}
			space := v.Entity(spaceT, c.After.Value.Deployment.SpaceID)
			if space == nil {
				return apigen.NoAccess(view, kSpace, laws.ErrSpaceNotFound, atDeploymentSpace)
			}
			if existing == nil && v.Entity(nodeT, c.After.Value.Deployment.PlacementNodeID()) == nil {
				return apigen.NoAccess(view, kNode, deployrules.InvalidConfigErrf("node is not registered"), atPlacementNode)
			}
			reservations, err := v.reservations()
			if err != nil {
				return err
			}
			among := Among{Live: v.live(), DomainPolicies: v.domainPolicies(), SpaceName: space.Value.Space.Name, Staged: v.staged()}
			return CheckDeploymentAmong(v.ctx, v.q, reservations, among, existing, recordOf(c.After, c.Version))
		},
	}
}

// reservations is the listeners the platform holds on the node of the
// primary, as the cluster settings of the state the write would leave name
// them. A state with no settings reserves none.
func (v *View) reservations() ([]ingressplan.Reservation, error) {
	config := v.Entity(systemConfigT, pq.SystemConfigEntityID)
	if config == nil {
		return nil, nil
	}
	_, resolved, err := clustersettings.Validate(&config.Value.SystemConfig.Settings, v.plainValueAt)
	if err != nil {
		return nil, clustersettings.InvalidErr(err)
	}
	return deployrules.LiteralReservations(v.e.self, resolved), nil
}

const privilegedPortLimit = 1024

// ClaimsPrivilegedPort reports whether the spec claims a host port below
// 1024 other than the default HTTPS port of a passthrough route.
func ClaimsPrivilegedPort(spec *apigen.DeploymentSpec) bool {
	if spec.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL {
		return false
	}
	for _, pf := range spec.Networking.PortForwarding {
		if pf.HostPort < privilegedPortLimit {
			return true
		}
	}
	for _, route := range spec.Networking.Ingress {
		passthrough := route.Config.Value.TlsPassthrough
		if passthrough == nil || !passthrough.HostPort.Present {
			continue
		}
		if port := passthrough.HostPort.Value; port < privilegedPortLimit && port != ingressplan.DefaultHTTPSPort {
			return true
		}
	}
	return false
}

// SpecAccess is the permissions a spec needs beside the ones of a
// deployment: they follow from the host mounts, the host network and the
// privileged ports it claims, and from the service account it runs as. The
// saved spec needs them as the proposed one does, so a write that removes
// host access, or the account, is still one of an author that holds it.
func SpecAccess(a Access, saved, proposed *apigen.DeploymentSpec, spaceID, deploymentID uint64) error {
	any := func(claims func(*apigen.DeploymentSpec) bool) bool {
		return saved != nil && claims(saved) || proposed != nil && claims(proposed)
	}
	for _, need := range []struct {
		verb   apigen.AuthzVerb
		claims func(*apigen.DeploymentSpec) bool
		at     func(*apigen.DeploymentSpec) []apigen.At
		detail string
	}{
		{apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, func(spec *apigen.DeploymentSpec) bool {
			container := spec.Container()
			return container != nil && len(container.Runtime.Mounts) > 0
		}, func(spec *apigen.DeploymentSpec) []apigen.At {
			var at []apigen.At
			for i := range spec.Container().Runtime.Mounts {
				at = append(at, atRuntime.F(7).I(i))
			}
			return at
		}, "Creating or updating a deployment with custom host mounts requires use_host_mounts permission in space %d"},
		{apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK, func(spec *apigen.DeploymentSpec) bool {
			return spec.Networking.Mode == apigen.NetworkingMode_NETWORKING_MODE_HOST
		}, func(*apigen.DeploymentSpec) []apigen.At { return []apigen.At{atNetworking.F(1)} },
			"Creating or updating a deployment with host networking requires use_host_network permission in space %d"},
		{apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS, ClaimsPrivilegedPort, privilegedPorts,
			fmt.Sprintf("Creating or updating a deployment that claims a host port below %d requires use_privileged_ports permission in space %%d", privilegedPortLimit)},
	} {
		if any(need.claims) && !a.Can(need.verb, kDeployment, spaceID, deploymentID) {
			var at []apigen.At
			if proposed != nil && need.claims(proposed) {
				at = need.at(proposed)
			}
			return apigen.NoAccess(need.verb, kDeployment, &Denied{Detail: fmt.Sprintf(need.detail, spaceID)}, at...)
		}
	}
	for _, spec := range []*apigen.DeploymentSpec{saved, proposed} {
		if spec == nil || !spec.ServiceAccount.Present || a.Can(runAs, kServiceAccount, 0, spec.ServiceAccount.Value) {
			continue
		}
		var at []apigen.At
		if spec == proposed {
			at = []apigen.At{atServiceAccount}
		}
		detail := fmt.Sprintf("Creating or updating a deployment that runs as service account %d requires run_as permission on the account", spec.ServiceAccount.Value)
		return apigen.NoAccess(runAs, kServiceAccount, &Denied{Detail: detail}, at...)
	}
	return nil
}

// privilegedPorts is the places of the host ports of the spec that
// ClaimsPrivilegedPort counts.
func privilegedPorts(spec *apigen.DeploymentSpec) []apigen.At {
	var at []apigen.At
	for i, pf := range spec.Networking.PortForwarding {
		if pf.HostPort < privilegedPortLimit {
			at = append(at, atNetworking.F(2).I(i).F(2))
		}
	}
	for i, route := range spec.Networking.Ingress {
		passthrough := route.Config.Value.TlsPassthrough
		if passthrough == nil || !passthrough.HostPort.Present {
			continue
		}
		if port := passthrough.HostPort.Value; port < privilegedPortLimit && port != ingressplan.DefaultHTTPSPort {
			at = append(at, atNetworking.F(3).I(i).F(3).Alt(1).F(1))
		}
	}
	return at
}

// pinsAt is the places of the pins of the spec on the entity, at every
// version when version is 0.
func pinsAt(spec *apigen.DeploymentSpec, t apigen.CoreEntityType, id uint64, version uint32) []apigen.At {
	var at []apigen.At
	for _, pin := range (&apigen.Deployment{Spec: *spec}).Pins() {
		if pin.Type == t && pin.Ref.ID == id && (version == 0 || pin.Ref.Version == version) {
			at = append(at, pin.At)
		}
	}
	return at
}

// fieldOf is the field with the tag n of each place.
func fieldOf(at []apigen.At, n uint64) []apigen.At {
	out := make([]apigen.At, len(at))
	for i := range at {
		out[i] = at[i].F(n)
	}
	return out
}

// ViewOfAddedRefs is the permission a write needs on each secret, plain
// value and asset it adds a reference to: view on that kind in the space of
// the value. A spec may name a value its author cannot see, since a user may
// hold one deployment of a space and nothing else in it, and a reference
// the saved spec already holds is kept without the permission, at any
// version. A value that does not exist is left to the rules of the spec.
func ViewOfAddedRefs(ctx context.Context, q *pq.Queries, a Access, saved, proposed *apigen.DeploymentSpec) error {
	record := func(spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
		if spec == nil {
			return nil
		}
		return &apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: *spec}}
	}
	before, after := record(saved), record(proposed)
	for _, kind := range []struct {
		entity apigen.AuthzEntityKind
		t      apigen.CoreEntityType
		name   string
		ids    func(*apigen.DeploymentRecord) []uint64
		space  func(uint64) (uint64, error)
	}{
		{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, secretT, "secret", deployrules.SecretRefIDs, func(id uint64) (uint64, error) {
			row, err := q.GetSecretRowByID(ctx, id)
			return row.SpaceID, err
		}},
		{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE, plainValueT, "plain value", deployrules.PlainValueRefIDs, func(id uint64) (uint64, error) {
			row, err := q.GetPlainValueRowByID(ctx, id)
			return row.SpaceID, err
		}},
		{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET, assetT, "asset", deployrules.AssetRefIDs, func(id uint64) (uint64, error) {
			row, err := q.GetAssetRowByID(ctx, id)
			return row.SpaceID, err
		}},
	} {
		var held []uint64
		if before != nil {
			held = kind.ids(before)
		}
		for _, id := range kind.ids(after) {
			if slices.Contains(held, id) {
				continue
			}
			space, err := kind.space(id)
			if errors.Is(err, sql.ErrNoRows) {
				continue
			}
			if err != nil {
				return err
			}
			if !a.Can(view, kind.entity, space, id) {
				return apigen.NoAccess(view, kind.entity,
					&Denied{Detail: fmt.Sprintf("Adding a reference to %s %d requires view permission on it in space %d", kind.name, id, space)},
					fieldOf(pinsAt(proposed, kind.t, id, 0), 1)...)
			}
		}
	}
	return nil
}

// volumeHeldOnce is the law that no two deployments resolve to one volume.
func volumeHeldOnce(v *View, k laws.Key) error {
	holders := v.Holders(k)
	if len(holders) < 2 {
		return nil
	}
	c := v.written(holders)
	if c == nil {
		return fmt.Errorf("the volume %d has the holders %v, none of them written by this write", k.A, holders)
	}
	refusal := deployrules.VolumeHeldErr
	for _, h := range holders {
		if h.ID != c.ID {
			refusal.DisplayErr = fmt.Sprintf("Volume %d is held by deployment %d", k.A, h.ID)
			break
		}
	}
	var at []apigen.At
	if c.After.Value.Deployment.VolumeID.Present {
		at = append(at, atDeploymentVolume)
	}
	return c.refuse(apigen.Breaks(apigen.LawDeploymentVolumeHeldOnce, refusal, at...))
}

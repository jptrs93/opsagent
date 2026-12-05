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
			if err := HostAccess(a, saved, proposed, spaceID, c.ID); err != nil {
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
			if !equal(c.After, &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: normal}}) {
				return deployrules.NotNormalErr
			}
			return nil
		},
		Context: func(v *View, c *Change) error {
			existing := recordOf(c.Before, 0)
			if c.After == nil {
				return CheckDeploymentDelete(v.ctx, v.q, v.e.self, v.live(), existing)
			}
			space := v.Entity(spaceT, c.After.Value.Deployment.SpaceID)
			if space == nil {
				return laws.ErrSpaceNotFound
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

// HostAccess is the permissions a spec needs beside the ones of a
// deployment: they follow from the host mounts, the host network and the
// privileged ports it claims. The saved spec needs them as the proposed one
// does, so a write that removes host access is still one of an author that
// holds it.
func HostAccess(a Access, saved, proposed *apigen.DeploymentSpec, spaceID, deploymentID uint64) error {
	any := func(claims func(*apigen.DeploymentSpec) bool) bool {
		return saved != nil && claims(saved) || proposed != nil && claims(proposed)
	}
	for _, need := range []struct {
		verb   apigen.AuthzVerb
		claims func(*apigen.DeploymentSpec) bool
		detail string
	}{
		{apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, func(spec *apigen.DeploymentSpec) bool {
			container := spec.Container()
			return container != nil && len(container.Runtime.Mounts) > 0
		}, "Creating or updating a deployment with custom host mounts requires use_host_mounts permission in space %d"},
		{apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK, func(spec *apigen.DeploymentSpec) bool {
			return spec.Networking.Mode == apigen.NetworkingMode_NETWORKING_MODE_HOST
		}, "Creating or updating a deployment with host networking requires use_host_network permission in space %d"},
		{apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS, ClaimsPrivilegedPort,
			fmt.Sprintf("Creating or updating a deployment that claims a host port below %d requires use_privileged_ports permission in space %%d", privilegedPortLimit)},
	} {
		if any(need.claims) && !a.Can(need.verb, kDeployment, spaceID, deploymentID) {
			return &Denied{Detail: fmt.Sprintf(need.detail, spaceID)}
		}
	}
	return nil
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
		name   string
		ids    func(*apigen.DeploymentRecord) []uint64
		space  func(uint64) (uint64, error)
	}{
		{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, "secret", deployrules.SecretRefIDs, func(id uint64) (uint64, error) {
			row, err := q.GetSecretRowByID(ctx, id)
			return row.SpaceID, err
		}},
		{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE, "plain value", deployrules.PlainValueRefIDs, func(id uint64) (uint64, error) {
			row, err := q.GetPlainValueRowByID(ctx, id)
			return row.SpaceID, err
		}},
		{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET, "asset", deployrules.AssetRefIDs, func(id uint64) (uint64, error) {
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
				return &Denied{Detail: fmt.Sprintf("Adding a reference to %s %d requires view permission on it in space %d", kind.name, id, space)}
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
	return c.refuse(refusal)
}

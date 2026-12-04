package webuihandler

import (
	"errors"
	"fmt"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/networkpolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var MoveDeleteDeniedErr = apigen.NewApiErr("A move needs the delete permission on the object it moves", "move_delete_denied", http.StatusForbidden)
var MoveCreateDeniedErr = apigen.NewApiErr("A move needs the create permission in the destination space", "move_create_denied", http.StatusForbidden)
var MoveHostAccessDeniedErr = apigen.NewApiErr("A move needs the host permissions of the deployment in the destination space", "move_host_access_denied", http.StatusForbidden)
var MoveReferrerUpdateDeniedErr = apigen.NewApiErr("A move needs the update permission on every deployment and network policy it rewrites", "move_referrer_update_denied", http.StatusForbidden)
var MoveReferencedBySettingsErr = apigen.NewApiErr("A value named by a cluster setting cannot leave the global space", "move_referenced_by_settings", http.StatusConflict)
var MovePreviewTypeErr = apigen.NewApiErr("A move preview takes a deployment, a secret, a plain value or an asset", "move_preview_type_invalid", http.StatusBadRequest)

// moveSubject is the object of one move and what its kind needs: the
// permission kind, the destination, the spec whose host permissions a
// deployment needs there, and the mapping of its domain errors.
type moveSubject struct {
	entityType apigen.CoreEntityType
	kind       apigen.AuthzEntityKind
	id         uint64
	spaceID    uint64
	destSpace  uint64
	spec       *apigen.DeploymentSpec
	mapErr     func(error) error
}

func mapDeploymentMoveErr(err error) error { return versionedValueSetError(err) }

// moveAccessRefusals checks the three permissions of a move: delete on the
// object, create in the destination and update on every referrer. It reads
// the access state, so it never runs inside a commit.
func (h *Handler) moveAccessRefusals(ctx apigen.Context, s moveSubject, deps []apigen.DeploymentExpectedBlockSeq, policies []apigen.NetworkPolicyExpectedBlockSeq) []values.Refusal {
	var out []values.Refusal
	if !h.canAccess(ctx, vDelete, s.kind, s.spaceID, s.id) {
		out = append(out, values.Refusal{Err: MoveDeleteDeniedErr})
	}
	if !h.canAccess(ctx, vCreate, s.kind, s.destSpace, 0) {
		out = append(out, values.Refusal{Err: MoveCreateDeniedErr})
	} else if s.spec != nil {
		if err := h.requireDeploymentHostAccess(ctx, nil, s.spec, s.destSpace, 0); err != nil {
			e := MoveHostAccessDeniedErr
			var denied apigen.ApiErr
			if errors.As(err, &denied) {
				e.DisplayErr = denied.DisplayErr
			}
			out = append(out, values.Refusal{Err: e})
		}
	}
	var denied []apigen.EntityRef
	for _, item := range deps {
		cfg := h.findConfigByID(item.DeploymentID)
		if cfg == nil {
			continue
		}
		dep := &cfg.Deployment
		if !h.canAccess(ctx, vUpdate, eDeployment, dep.SpaceID, dep.ID) || h.requireDeploymentHostAccess(ctx, &dep.Spec, nil, dep.SpaceID, dep.ID) != nil {
			denied = append(denied, apigen.EntityRef{EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: dep.ID})
		}
	}
	for _, item := range policies {
		current := networkpolicies.ByID(h.Queries, item.NetworkPolicyID)
		if current == nil {
			continue
		}
		if !h.movedPolicyUpdatable(ctx, &current.Value, s) {
			denied = append(denied, apigen.EntityRef{EntityType: apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, EntityID: current.NetworkPolicyID})
		}
	}
	if len(denied) > 0 {
		out = append(out, values.Refusal{Err: MoveReferrerUpdateDeniedErr, Entities: denied})
	}
	return out
}

// movedPolicyUpdatable is the permission of a policy update, checked on the
// policy as it is and on the policy the move leaves: the peer that names the
// moved deployment resolves to the destination space.
func (h *Handler) movedPolicyUpdatable(ctx apigen.Context, policy *apigen.NetworkPolicy, s moveSubject) bool {
	if !h.networkPolicyVisible(ctx, policy) || h.requireNetworkPolicyWriteAccess(ctx, policy) != nil {
		return false
	}
	peerSpace := func(peer *apigen.NetworkPolicyPeer) (uint64, bool) {
		if networkpolicies.PeerNamesDeployment(peer, s.id) {
			return s.destSpace, true
		}
		return networkpolicies.PeerSpace(h.Queries, peer)
	}
	sourceSpace, sourceOK := peerSpace(&policy.Source)
	destinationSpace, destinationOK := peerSpace(&policy.Destination)
	if !sourceOK || !destinationOK {
		return true
	}
	return h.requireNetworkPolicyPeerAccess(ctx, sourceSpace, destinationSpace) == nil
}

// authorisedBlockSeq is the block a referrer must not have passed for the
// write to rewrite it: the block the caller saw, and never one later than the
// block the permission check read.
func authorisedBlockSeq(sent, read int64) int64 {
	if sent <= 0 || sent > read {
		return read
	}
	return sent
}

func (h *Handler) authorisedDeployments(listed []apigen.DeploymentExpectedBlockSeq) []apigen.DeploymentExpectedBlockSeq {
	out := make([]apigen.DeploymentExpectedBlockSeq, 0, len(listed))
	for _, item := range listed {
		if cfg := h.findConfigByID(item.DeploymentID); cfg != nil && item.ExpectedBlockSeq >= 0 {
			item.ExpectedBlockSeq = authorisedBlockSeq(item.ExpectedBlockSeq, cfg.BlockSeq())
		}
		out = append(out, item)
	}
	return out
}

func (h *Handler) authorisedPolicies(listed []apigen.NetworkPolicyExpectedBlockSeq) []apigen.NetworkPolicyExpectedBlockSeq {
	out := make([]apigen.NetworkPolicyExpectedBlockSeq, 0, len(listed))
	for _, item := range listed {
		if current := networkpolicies.ByID(h.Queries, item.NetworkPolicyID); current != nil && item.ExpectedBlockSeq >= 0 {
			item.ExpectedBlockSeq = authorisedBlockSeq(item.ExpectedBlockSeq, current.Meta.BlockSeq())
		}
		out = append(out, item)
	}
	return out
}

func refusalCode(e apigen.ApiErr) string {
	if e.Code == deployments.InvalidConfigErr.Code && e.InternalErr == e.DisplayErr {
		return deployments.InvalidConfigErr.InternalErr
	}
	return e.InternalErr
}

func refusalApiErr(r values.Refusal, mapErr func(error) error) (apigen.ApiErr, bool) {
	var apiErr apigen.ApiErr
	ok := errors.As(mapErr(r.Err), &apiErr)
	return apiErr, ok
}

func (h *Handler) entityLabel(ref apigen.EntityRef) string {
	switch ref.EntityType {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		if cfg := h.deploymentByID(ref.EntityID); cfg != nil {
			return fmt.Sprintf("deployment %q (%d)", cfg.Deployment.Name, ref.EntityID)
		}
		return fmt.Sprintf("deployment %d", ref.EntityID)
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		return fmt.Sprintf("network policy %d", ref.EntityID)
	}
	return fmt.Sprintf("entity %d", ref.EntityID)
}

// refusalErr is the error a refused move answers with: the first refusal,
// with the entities it names added to the message.
func (h *Handler) refusalErr(refusals []values.Refusal, mapErr func(error) error) error {
	first := refusals[0]
	apiErr, ok := refusalApiErr(first, mapErr)
	if !ok {
		return first.Err
	}
	if len(first.Entities) > 0 {
		const maxShown = 5
		labels := make([]string, 0, maxShown+1)
		for i, ref := range first.Entities {
			if i == maxShown {
				labels = append(labels, fmt.Sprintf("%d more", len(first.Entities)-maxShown))
				break
			}
			labels = append(labels, h.entityLabel(ref))
		}
		apiErr.DisplayErr += ": " + strings.Join(labels, "; ")
	}
	return apiErr
}

func (h *Handler) moveErr(err error, mapErr func(error) error) error {
	if errors.Is(err, values.ErrStatedVersion) {
		return WriteVersionConflictErr
	}
	var refused *values.MoveRefusedError
	if errors.As(err, &refused) {
		return h.refusalErr(refused.Refusals, mapErr)
	}
	return mapErr(err)
}

// valueMove builds the move of a secret, a plain value or an asset. Its
// validation runs inside the commit: a value a cluster setting names stays
// where it is, and every rewritten deployment is validated as an update.
func (h *Handler) valueMove(ctx apigen.Context, s moveSubject, expected []apigen.DeploymentExpectedBlockSeq, preview bool) values.ValueMove {
	return values.ValueMove{
		SourceID: s.id, DestSpace: s.destSpace, Expected: expected, Preview: preview, Author: ctx.Author(),
		Validate: func(q *pq.Queries, clone values.StagedClone, referrers []*apigen.DeploymentRecord) ([]values.Refusal, error) {
			var out []values.Refusal
			ids := deployments.IDSet([]uint64{s.id})
			var settings []string
			switch s.entityType {
			case apigen.CoreEntityType_CORE_ENTITY_SECRET:
				settings = h.settingsSecretRefDetails(ids)
			case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
				settings = h.settingsPlainValueRefDetails(ids)
			}
			if len(settings) > 0 {
				e := MoveReferencedBySettingsErr
				e.DisplayErr += ": " + strings.Join(settings, "; ")
				out = append(out, values.Refusal{Err: e})
			}
			refusals, err := h.deploymentService().ValidateRewrittenReferrers(ctx, q, clone, referrers)
			return append(out, refusals...), err
		},
	}
}

func (h *Handler) runValueMove(s moveSubject, move values.ValueMove, directoryID uint64) (*values.MovePlan, error) {
	switch s.entityType {
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		return h.Secrets.Move(move, directoryID)
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		return values.MovePlainValue(h.Store, move, directoryID)
	default:
		return h.Assets.MoveAsset(move, directoryID)
	}
}

// moveValue moves a secret, a plain value or an asset to another space and
// answers with the create of the clone.
func (h *Handler) moveValue(ctx apigen.Context, s moveSubject, directoryID uint64, expected []apigen.DeploymentExpectedBlockSeq) (*apigen.BlockFrame, error) {
	if refusals := h.moveAccessRefusals(ctx, s, expected, nil); len(refusals) > 0 {
		return nil, h.refusalErr(refusals, s.mapErr)
	}
	plan, err := h.runValueMove(s, h.valueMove(ctx, s, h.authorisedDeployments(expected), false), directoryID)
	if err != nil {
		return nil, h.moveErr(err, s.mapErr)
	}
	return h.written(ctx, plan.Clone.Type, plan.Clone.ID), nil
}

var MoveMalformedErr = apigen.NewApiErr("The mutations are not those of a move: the clone first, the update of each deployment or network policy that names its source, and the delete of the source last", "move_malformed", http.StatusBadRequest)

// statedMove is a move as a write states it.
type statedMove struct {
	clone       *apigen.CoreEntity
	sourceID    uint64
	deployments []apigen.DeploymentExpectedBlockSeq
	policies    []apigen.NetworkPolicyExpectedBlockSeq
}

func entityIs(e *apigen.CoreEntity, t apigen.CoreEntityType) bool {
	if e == nil {
		return false
	}
	switch v := e.Value; t {
	case deploymentEntity:
		return v.Deployment != nil
	case plainValueEntity:
		return v.PlainValue != nil
	case assetEntity:
		return v.Asset != nil
	case networkPolicyEntity:
		return v.NetworkPolicy != nil
	}
	return false
}

const networkPolicyEntity = apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY

// readMove reads the mutations of the move of an entity of type t: the clone
// of the source first, the delete of the source last, and between them the
// update of each referrer. A referrer is a deployment, and for the move of a
// deployment a network policy as well.
func readMove(t apigen.CoreEntityType, mutations []apigen.Mutation) (*statedMove, error) {
	if len(mutations) < 2 {
		return nil, MoveMalformedErr
	}
	first, last := &mutations[0], &mutations[len(mutations)-1]
	if first.Kind() != pq.Clone || first.Type() != t || first.EntityID() != 0 || first.Header.SourceID == 0 || !entityIs(first.Entity(), t) {
		return nil, MoveMalformedErr
	}
	if last.Kind() != pq.Delete || last.Type() != t || last.EntityID() != first.Header.SourceID {
		return nil, MoveMalformedErr
	}
	out := &statedMove{clone: first.Entity(), sourceID: first.Header.SourceID}
	for i := 1; i < len(mutations)-1; i++ {
		m := &mutations[i]
		if m.Kind() != pq.Update || m.EntityID() == 0 || !entityIs(m.Entity(), m.Type()) {
			return nil, MoveMalformedErr
		}
		switch {
		case m.Type() == deploymentEntity:
			out.deployments = append(out.deployments, apigen.DeploymentExpectedBlockSeq{DeploymentID: m.EntityID()})
		case m.Type() == networkPolicyEntity && t == deploymentEntity:
			out.policies = append(out.policies, apigen.NetworkPolicyExpectedBlockSeq{NetworkPolicyID: m.EntityID()})
		default:
			return nil, MoveMalformedErr
		}
	}
	return out, nil
}

// statedAs is the stated move as the move function checks it. A referrer
// names the clone by the placeholder of the first mutation of the write, and
// the id of the clone takes its place. Everything else is as stated.
func statedAs(group apigen.OperationGroup, mutations []apigen.Mutation, t values.ReferenceType) *values.Stated {
	placeholder := apigen.PlaceholderID(0)
	return &values.Stated{Group: group, Mutations: mutations, Resolve: func(e *apigen.CoreEntity, cloneID uint64) {
		switch v := &e.Value; {
		case v.Deployment != nil && v.Deployment.ID == 0, v.PlainValue != nil, v.Asset != nil:
			pq.StampEntityID(e, cloneID)
		case v.Deployment != nil:
			values.RenameReferences(&v.Deployment.Spec, t, placeholder, cloneID)
		case v.NetworkPolicy != nil:
			policy := networkpolicies.RewriteDeployment(*v.NetworkPolicy, placeholder, cloneID)
			v.NetworkPolicy = &policy
		}
	}}
}

// writeDeploymentMove is the pathway of the group that moves a stopped
// deployment to another space as a clone under a new id.
func (h *Handler) writeDeploymentMove(ctx apigen.Context, mutations []apigen.Mutation) (*apigen.BlockFrame, error) {
	stated, err := readMove(deploymentEntity, mutations)
	if err != nil {
		return nil, err
	}
	dest := stated.clone.Value.Deployment.SpaceID
	s, err := h.deploymentMoveSubject(ctx, stated.sourceID, dest)
	if err != nil {
		return nil, err
	}
	if dest == internaldeploy.SpaceID {
		return nil, deployments.MoveSystemSpaceErr
	}
	if refusals := h.moveAccessRefusals(ctx, s, stated.deployments, stated.policies); len(refusals) > 0 {
		return nil, h.refusalErr(refusals, s.mapErr)
	}
	plan, err := h.deploymentService().Move(ctx, deployments.MoveRequest{
		DeploymentID: stated.sourceID, SpaceID: dest,
		Deployments: h.authorisedDeployments(stated.deployments), Policies: h.authorisedPolicies(stated.policies),
		Stated: statedAs(apigen.OperationGroup_OPERATION_GROUP_DEPLOYMENT_MOVE, mutations, values.DeploymentReference),
	})
	if err != nil {
		return nil, h.moveErr(err, s.mapErr)
	}
	return h.writtenAll(ctx, plan.Applied), nil
}

// writeValueMove is the pathway of the groups that move a plain value or an
// asset to another space as a clone under a new id.
func (h *Handler) writeValueMove(ctx apigen.Context, group apigen.OperationGroup, mutations []apigen.Mutation) (*apigen.BlockFrame, error) {
	t, reference := plainValueEntity, values.PlainValueReference
	if group == apigen.OperationGroup_OPERATION_GROUP_ASSET_MOVE {
		t, reference = assetEntity, values.AssetReference
	}
	stated, err := readMove(t, mutations)
	if err != nil {
		return nil, err
	}
	var s moveSubject
	var directoryID uint64
	if t == plainValueEntity {
		clone := stated.clone.Value.PlainValue
		directoryID = values.DirectoryID(clone.Fs.DirectoryID)
		s, err = h.plainValueMoveSubject(ctx, stated.sourceID, clone.SpaceID)
	} else {
		clone := stated.clone.Value.Asset
		directoryID = values.DirectoryID(clone.Fs.DirectoryID)
		s, err = h.assetMoveSubject(ctx, stated.sourceID, clone.SpaceID)
	}
	if err != nil {
		return nil, err
	}
	if refusals := h.moveAccessRefusals(ctx, s, stated.deployments, nil); len(refusals) > 0 {
		return nil, h.refusalErr(refusals, s.mapErr)
	}
	move := h.valueMove(ctx, s, h.authorisedDeployments(stated.deployments), false)
	move.Stated = statedAs(group, mutations, reference)
	plan, err := h.runValueMove(s, move, directoryID)
	if err != nil {
		return nil, h.moveErr(err, s.mapErr)
	}
	return h.writtenAll(ctx, plan.Applied), nil
}

func (h *Handler) deploymentMoveSubject(ctx apigen.Context, deploymentID, destSpace uint64) (moveSubject, error) {
	cfg := h.findConfigByID(deploymentID)
	if cfg == nil || !h.canAccess(ctx, vView, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID) {
		return moveSubject{}, deployments.NotFoundErr
	}
	return moveSubject{
		entityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, kind: eDeployment, id: cfg.Deployment.ID,
		spaceID: cfg.Deployment.SpaceID, destSpace: destSpace, spec: &cfg.Deployment.Spec, mapErr: mapDeploymentMoveErr,
	}, nil
}

func (h *Handler) secretMoveSubject(ctx apigen.Context, secretID, destSpace uint64) (moveSubject, error) {
	sec, ok := secrets.Get(h.Store.Queries(), secretID)
	if !ok || !h.canAccess(ctx, vView, eSecret, sec.SpaceID(), sec.SecretID) {
		return moveSubject{}, SecretNotFoundErr
	}
	return moveSubject{
		entityType: apigen.CoreEntityType_CORE_ENTITY_SECRET, kind: eSecret, id: sec.SecretID, spaceID: sec.SpaceID(),
		destSpace: nodes.NormalizedUserSpaceID(destSpace), mapErr: func(err error) error { return versionedValueSetError(mapSecretErr(err)) },
	}, nil
}

func (h *Handler) plainValueMoveSubject(ctx apigen.Context, plainValueID, destSpace uint64) (moveSubject, error) {
	existing, ok := values.GetPlainValue(h.Store.Queries(), plainValueID)
	if !ok || !h.canAccess(ctx, vView, ePlainValue, existing.SpaceID(), existing.PlainValueID) {
		return moveSubject{}, PlainValueNotFoundErr
	}
	return moveSubject{
		entityType: apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, kind: ePlainValue, id: existing.PlainValueID, spaceID: existing.SpaceID(),
		destSpace: nodes.NormalizedUserSpaceID(destSpace), mapErr: func(err error) error { return versionedValueSetError(mapPlainValueStoreErr(err)) },
	}, nil
}

func (h *Handler) assetMoveSubject(ctx apigen.Context, assetID, destSpace uint64) (moveSubject, error) {
	existing, ok := assets.GetAsset(h.Store.Queries(), assetID)
	if !ok || !h.canAccess(ctx, vView, eAsset, existing.SpaceID(), existing.AssetID) {
		return moveSubject{}, AssetNotFoundErr
	}
	return moveSubject{
		entityType: apigen.CoreEntityType_CORE_ENTITY_ASSET, kind: eAsset, id: existing.AssetID, spaceID: existing.SpaceID(),
		destSpace: nodes.NormalizedUserSpaceID(destSpace), mapErr: func(err error) error { return versionedValueSetError(mapAssetStoreErr(err)) },
	}, nil
}

// PostV1MovesPreview answers what a move to another space would do now. It
// runs the move itself and rolls the transaction back, so the referrers and
// the refusals are the ones the move endpoint derives. It writes nothing.
func (h *Handler) PostV1MovesPreview(ctx apigen.Context, req *apigen.MovePreviewRequest) (*apigen.MovePreview, error) {
	var (
		s    moveSubject
		plan *values.MovePlan
		err  error
	)
	switch req.EntityType {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		if s, err = h.deploymentMoveSubject(ctx, req.EntityID, req.SpaceID); err != nil {
			return nil, err
		}
		plan, err = h.deploymentService().Move(ctx, deployments.MoveRequest{DeploymentID: req.EntityID, SpaceID: req.SpaceID, Preview: true})
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		s, err = h.secretMoveSubject(ctx, req.EntityID, req.SpaceID)
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		s, err = h.plainValueMoveSubject(ctx, req.EntityID, req.SpaceID)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		s, err = h.assetMoveSubject(ctx, req.EntityID, req.SpaceID)
	default:
		return nil, MovePreviewTypeErr
	}
	if err == nil && plan == nil {
		plan, err = h.runValueMove(s, h.valueMove(ctx, s, nil, true), values.DirectoryID(req.DirectoryID))
	}
	if err != nil {
		if s.mapErr == nil {
			return nil, err
		}
		return nil, h.moveErr(err, s.mapErr)
	}
	out := &apigen.MovePreview{ReferencingDeployments: plan.Deployments, ReferencingNetworkPolicies: plan.Policies}
	refusals := append(h.moveAccessRefusals(ctx, s, plan.Deployments, plan.Policies), plan.Refusals...)
	for _, refusal := range refusals {
		apiErr, ok := refusalApiErr(refusal, s.mapErr)
		if !ok {
			return nil, refusal.Err
		}
		out.Refusals = append(out.Refusals, apigen.MoveRefusal{Code: refusalCode(apiErr), Message: apiErr.DisplayErr, Entities: refusal.Entities})
	}
	var grants []apigen.AuthzGrant
	if s.entityType == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT {
		if grants, err = authz.GrantsNamingDeployment(ctx, h.Queries, s.id); err != nil {
			return nil, err
		}
	}
	seeAll := h.canAccess(ctx, vView, eAccess, 0, 0)
	for i := range grants {
		if seeAll || ctx.User != nil && authz.GrantSelects(&grants[i], ctx.User.ID) {
			out.GrantIds = append(out.GrantIds, grants[i].ID)
		} else {
			out.HiddenGrants++
		}
	}
	return out, nil
}

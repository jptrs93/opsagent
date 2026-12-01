package webuihandler

import (
	"context"
	"fmt"
	"log/slog"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func filterVisible[T any](items []T, keep func(T) bool) []T {
	out := make([]T, 0, len(items))
	for _, item := range items {
		if keep(item) {
			out = append(out, item)
		}
	}
	return out
}

func (h *Handler) filterVaultDirectories(ctx apigen.Context, items []*apigen.VaultDirectory) []*apigen.VaultDirectory {
	return filterVisible(items, func(d *apigen.VaultDirectory) bool {
		return h.canAccessAny(ctx, vView, eValues, d.SpaceID, 0)
	})
}

func (h *Handler) filterAssetDirectories(ctx apigen.Context, items []*apigen.AssetDirectory) []*apigen.AssetDirectory {
	return filterVisible(items, func(d *apigen.AssetDirectory) bool {
		return h.canAccess(ctx, vView, eAsset, d.SpaceID, 0)
	})
}

// filterIngressDiagnostics keeps the diagnostics of deployments the caller may
// view. The result always carries a list so the client can treat it as a
// snapshot.
func (h *Handler) filterIngressDiagnostics(ctx apigen.Context, list *apigen.IngressDiagnosticList) apigen.Maybe[apigen.IngressDiagnosticList] {
	out := apigen.IngressDiagnosticList{Items: []apigen.IngressDiagnostic{}}
	if list == nil {
		return apigen.Some(out)
	}
	for _, item := range list.Items {
		cfg := h.findConfigByID(item.DeploymentID)
		if cfg == nil || !h.canAccess(ctx, vView, eDeployment, cfg.Deployment.SpaceID, cfg.Deployment.ID) {
			continue
		}
		out.Items = append(out.Items, item)
	}
	return apigen.Some(out)
}

type entityKey struct {
	t  apigen.CoreEntityType
	id uint64
}

// streamVisibility is one connection's view of the event stream. It keeps
// the deployment of each instance and the space of each deployment it has
// seen, so filtering an observed status or a delete never depends on a lookup
// racing the write, and the set of entities it has forwarded, so a delete
// reaches the browser exactly when the browser holds the entity. The space of
// a deployment never changes, so an entry is never replaced.
type streamVisibility struct {
	h                *Handler
	ctx              apigen.Context
	deployments      map[uint64]uint64
	instances        map[uint64]uint64
	nodeAccess       *nodeAccessView
	policies         map[uint64]*apigen.NetworkPolicy
	policyVisibility map[uint64]bool
	grants           map[uint64]bool
	acmeHostnames    map[string]struct{}
	sent             map[entityKey]bool
}

func newStreamVisibility(h *Handler, ctx apigen.Context) *streamVisibility {
	v := &streamVisibility{h: h, ctx: ctx}
	v.reset()
	return v
}

func (v *streamVisibility) reset() {
	v.deployments = map[uint64]uint64{}
	v.instances = map[uint64]uint64{}
	v.nodeAccess = nil
	v.policies = map[uint64]*apigen.NetworkPolicy{}
	v.policyVisibility = map[uint64]bool{}
	v.grants = map[uint64]bool{}
	v.acmeHostnames = nil
	v.sent = map[entityKey]bool{}
}

func (v *streamVisibility) userID() uint64 {
	if v.ctx.User == nil {
		return 0
	}
	return v.ctx.User.ID
}

func (v *streamVisibility) deploymentVisible(id uint64) bool {
	space, ok := v.deployments[id]
	if !ok {
		cfg := v.h.deploymentByID(id)
		if cfg == nil {
			return false
		}
		space = cfg.Deployment.SpaceID
		v.deployments[id] = space
	}
	return v.h.canAccess(v.ctx, vView, eDeployment, space, id)
}

// nodeVisible reads the policies once per snapshot: a policy or space write
// resets the stream, so what it read stays current until the next one.
func (v *streamVisibility) nodeVisible(id uint64) bool {
	if v.h.canAccess(v.ctx, vView, eNode, 0, id) || v.h.Authz == nil {
		return true
	}
	if v.nodeAccess == nil {
		v.nodeAccess = v.h.readNodeAccess()
	}
	return v.h.nodeVisibleIn(v.ctx, v.nodeAccess, id)
}

// attemptVisible reports whether the viewer sees a deployment with an ACME
// route for the hostname. The hostnames are read once and read again after a
// deployment write, so an attempt is decided against the routes of its own
// commit.
func (v *streamVisibility) attemptVisible(hostname string) bool {
	if v.acmeHostnames == nil {
		v.acmeHostnames = map[string]struct{}{}
		live, err := nodes.ReadLiveState(context.Background(), v.h.Queries)
		if err != nil {
			slog.ErrorContext(v.ctx, "reading the deployments to decide the visibility of an ACME attempt failed", "err", err)
			return false
		}
		for id, record := range live.Deployments {
			if !v.h.canAccess(v.ctx, vView, eDeployment, record.Deployment.SpaceID, id) {
				continue
			}
			for claimed := range ingressplan.AcmeRoutes(&record.Deployment.Spec) {
				v.acmeHostnames[claimed] = struct{}{}
			}
		}
	}
	_, ok := v.acmeHostnames[hostname]
	return ok
}

func (v *streamVisibility) instanceVisible(id uint64) bool {
	deployment, ok := v.instances[id]
	if !ok {
		event, err := v.h.Queries.GetInstance(context.Background(), id)
		if err != nil {
			return false
		}
		deployment = event.Value.Deployment.DeploymentID
		v.instances[id] = deployment
	}
	return v.deploymentVisible(deployment)
}

// needsReset reports whether the commit can change what this viewer may see:
// authorization changes, a node access policy change, or a network policy
// whose visibility flips. The stream answers with the compacted
// history rather than forwarding the commit.
func (v *streamVisibility) needsReset(u *state.WriteUpdate) bool {
	for i := range u.Mutations {
		m := &u.Mutations[i]
		e := m.Entity()
		id := m.EntityID()
		switch m.Type() {
		case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, apigen.CoreEntityType_CORE_ENTITY_SPACE,
			apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
			return true
		case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
			selected, seen := v.grants[id]
			if e != nil && e.Value.AuthzGrant != nil {
				created := m.Kind() == apigen.AuthzVerb_AUTHZ_VERB_CREATE
				if authz.GrantSelects(e.Value.AuthzGrant, v.userID()) || selected || (!seen && !created) {
					return true
				}
				continue
			}
			if !seen || selected {
				return true
			}
		case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
			if e != nil && e.Value.NetworkPolicy != nil {
				if old, ok := v.policyVisibility[id]; ok && old != v.h.networkPolicyVisible(v.ctx, e.Value.NetworkPolicy) {
					return true
				}
			}
		}
	}
	// A policy that names a deployment loses that peer when the deployment is
	// deleted.
	if u.Has(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT) {
		for id, policy := range v.policies {
			if v.policyVisibility[id] != v.h.networkPolicyVisible(v.ctx, policy) {
				return true
			}
		}
	}
	return false
}

// observe records the identities a payload carries whether or not the
// viewer may see it, so later statuses and deletes resolve without a lookup.
func (v *streamVisibility) observe(t apigen.CoreEntityType, id uint64, e *apigen.CoreEntity) {
	if e == nil {
		return
	}
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		if e.Value.Deployment != nil {
			v.deployments[id] = e.Value.Deployment.SpaceID
			v.acmeHostnames = nil
		}
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		if e.Value.Instance != nil {
			v.instances[id] = e.Value.Instance.Deployment.DeploymentID
		}
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		if e.Value.NetworkPolicy != nil {
			v.policies[id] = e.Value.NetworkPolicy
			v.policyVisibility[id] = v.h.networkPolicyVisible(v.ctx, e.Value.NetworkPolicy)
		}
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		if e.Value.AuthzGrant != nil {
			v.grants[id] = authz.GrantSelects(e.Value.AuthzGrant, v.userID())
		}
	}
}

func (v *streamVisibility) forget(m *apigen.CoreMutation) {
	id := m.EntityID()
	switch m.Type() {
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		delete(v.policies, id)
		delete(v.policyVisibility, id)
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		delete(v.grants, id)
	}
}

// entityVisible decides whether the viewer may see an entity in the state
// the payload describes. For observed statuses the payload is not needed;
// the parent identity decides.
func (v *streamVisibility) entityVisible(t apigen.CoreEntityType, id uint64, e *apigen.CoreEntity) bool {
	h, ctx := v.h, v.ctx
	if e == nil {
		e = &apigen.CoreEntity{}
	}
	if isRoot(ctx) {
		return rootVisible(t)
	}
	p := &e.Value
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		return p.Deployment != nil && h.canAccess(ctx, vView, eDeployment, p.Deployment.SpaceID, id)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
		return p.Instance != nil && v.deploymentVisible(p.Instance.Deployment.DeploymentID)
	case apigen.CoreEntityType_CORE_ENTITY_NODE:
		return p.Node != nil && v.nodeVisible(id)
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		return p.Secret != nil && h.canAccess(ctx, vView, eSecret, p.Secret.SpaceID, id)
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		return p.PlainValue != nil && h.canAccess(ctx, vView, ePlainValue, p.PlainValue.SpaceID, id)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		return p.Asset != nil && h.canAccess(ctx, vView, eAsset, p.Asset.SpaceID, id)
	case apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY:
		return p.NetworkPolicy != nil && h.networkPolicyVisible(ctx, p.NetworkPolicy)
	case apigen.CoreEntityType_CORE_ENTITY_SPACE:
		return h.spaceVisible(ctx, id)
	case apigen.CoreEntityType_CORE_ENTITY_USER:
		return id == v.userID() || h.canAccess(ctx, vView, eUser, 0, id)
	case apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:
		return p.VaultDirectory != nil && h.canAccessAny(ctx, vView, eValues, p.VaultDirectory.SpaceID, 0)
	case apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:
		return p.AssetDirectory != nil && h.canAccess(ctx, vView, eAsset, p.AssetDirectory.SpaceID, 0)
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		return true
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		return p.AuthzGrant != nil && (authz.GrantSelects(p.AuthzGrant, v.userID()) || h.canAccess(ctx, vView, eAccess, 0, 0))
	case apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY:
		return h.canAccess(ctx, vView, eDomain, 0, id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:
		return h.canAccess(ctx, vView, eAccess, 0, id)
	case apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET:
		return h.canAccess(ctx, vView, eCluster, 0, 0)
	case apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT:
		return p.AcmeIssuanceAttempt != nil && v.attemptVisible(p.AcmeIssuanceAttempt.Hostname)
	case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
		return v.instanceVisible(id)
	case apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS:
		return v.nodeVisible(id)
	// Sessions are owner-only: they reach the browser that holds them and no
	// one else, except a link, which its issuer also sees.
	case apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:
		return p.AgentSession != nil && p.AgentSession.UserID == v.userID()
	case apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:
		return p.UserSession != nil && v.userID() != 0 && (p.UserSession.UserID.Value == v.userID() ||
			(p.UserSession.Kind == apigen.UserSessionKind_USER_SESSION_KIND_LINK && p.UserSession.IssuedBy.Value == v.userID()))
	}
	return false
}

// visible decides one live mutation and updates the forwarded set. The
// mutation's own payload decides a create, clone or update. A delete is
// forwarded exactly when this connection forwarded the entity, in the
// snapshot or in a later commit. A mutation with no kind is never forwarded.
func (v *streamVisibility) visible(m *apigen.CoreMutation) bool {
	key := entityKey{m.Type(), m.EntityID()}
	switch m.Kind() {
	case apigen.AuthzVerb_AUTHZ_VERB_DELETE:
		defer v.forget(m)
		if v.sent[key] {
			delete(v.sent, key)
			return true
		}
		return false
	case apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE:
	default:
		return false
	}
	ok := v.entityVisible(key.t, key.id, m.Entity())
	if ok {
		v.sent[key] = true
	} else {
		delete(v.sent, key)
	}
	return ok
}

// visibleUpdate returns a live commit with only the mutations the viewer may
// see and with server-only fields cleared, or nil when nothing remains.
func (v *streamVisibility) visibleUpdate(u *state.WriteUpdate) *state.WriteUpdate {
	if u == nil {
		return nil
	}
	for i := range u.Mutations {
		m := &u.Mutations[i]
		v.observe(m.Type(), m.EntityID(), m.Entity())
	}
	out := &state.WriteUpdate{Seq: u.Seq, Time: u.Time, Actor: u.Actor}
	for i := range u.Mutations {
		m := &u.Mutations[i]
		if !v.visible(m) {
			continue
		}
		out.Mutations = append(out.Mutations, *m)
	}
	browserUpdate(v.ctx, out)
	if len(out.Mutations) == 0 {
		return nil
	}
	return out
}

// visibleSnapshot filters an opening. An entity's entries stand or fall
// together: its newest entry decides, so a value moved out of the viewer's
// space ships none of its versions and one moved in ships all of them. Every
// identity is observed first, so a child never resolves against a parent
// entry the snapshot has not reached yet. The retained versions of a deleted
// deployment ship when their newest version would, but are not counted as
// forwarded since no later delete can follow them.
func (v *streamVisibility) visibleSnapshot(entries []*apigen.MaterialisedEntity) []apigen.MaterialisedEntity {
	newest := map[entityKey]*apigen.CoreEntity{}
	for _, e := range entries {
		v.observe(e.EntityType, e.EntityID, &e.Entity)
		newest[entityKey{e.EntityType, e.EntityID}] = &e.Entity
	}
	out := make([]apigen.MaterialisedEntity, 0, len(entries))
	for _, e := range entries {
		key := entityKey{e.EntityType, e.EntityID}
		if !v.entityVisible(key.t, key.id, newest[key]) {
			continue
		}
		if !e.Meta.Deleted {
			v.sent[key] = true
		}
		copied := *e
		copied.Entity = browserEntity(e.Entity)
		out = append(out, copied)
	}
	return out
}

func (h *Handler) visibleUpdate(ctx apigen.Context, u *state.WriteUpdate) *state.WriteUpdate {
	return newStreamVisibility(h, ctx).visibleUpdate(u)
}

// rootVisible is what a root session sees on the stream: exactly what the
// enrol-or-recover widget needs to pick privileges and users, nothing of the
// cluster itself.
func rootVisible(t apigen.CoreEntityType) bool {
	switch t {
	case apigen.CoreEntityType_CORE_ENTITY_USER, apigen.CoreEntityType_CORE_ENTITY_SPACE,
		apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		return true
	}
	return false
}

// browserMutation rebuilds a mutation with the fields a browser never
// receives cleared: sealed secret bytes, credential blobs, token hashes, and
// the master password hash. Keyslots never reach a browser at all, but the
// visibility switch already drops them. A clone becomes a create.
//
// The result is built from the fields named here and not copied from the
// input, so the source of a clone, which may be in a space the viewer cannot
// see, is never sent.
func browserMutation(m *apigen.CoreMutation) (out apigen.CoreMutation, ok bool) {
	switch m.Kind() {
	case apigen.AuthzVerb_AUTHZ_VERB_DELETE:
		return apigen.DeleteMutationOf(m.Type(), m.EntityID()), true
	case apigen.AuthzVerb_AUTHZ_VERB_CREATE:
		out = apigen.CreateMutationOf(m.Type(), m.EntityID(), browserEntity(*m.Entity()))
	case apigen.AuthzVerb_AUTHZ_VERB_UPDATE:
		out = apigen.UpdateMutationOf(m.Type(), m.EntityID(), browserEntity(*m.Entity()))
	default:
		return apigen.CoreMutation{}, false
	}
	if meta := m.Meta(); meta != nil {
		out.SetMeta(*meta)
	}
	return out, true
}

func browserUpdate(ctx context.Context, u *apigen.CoreWriteUpdate) {
	kept := u.Mutations[:0]
	for i := range u.Mutations {
		m, ok := browserMutation(&u.Mutations[i])
		if !ok {
			slog.ErrorContext(ctx, fmt.Sprintf("dropped a mutation with no kind from the browser update seq=%d idx=%d", u.Seq, i))
			continue
		}
		kept = append(kept, m)
	}
	u.Mutations = kept
}

func browserEntity(e apigen.CoreEntity) apigen.CoreEntity {
	out := e
	p := &out.Value
	if p.Secret != nil {
		s := *p.Secret
		s.Sealed = apigen.Maybe[apigen.SealedSecret]{}
		p.Secret = &s
	}
	if p.User != nil {
		u := *p.User
		u.Authentication = apigen.UserAuthentication{}
		u.PasswordHash = apigen.Maybe[string]{}
		p.User = &u
	}
	if p.AgentSession != nil {
		s := *p.AgentSession
		if s.Token.Present {
			s.Token.Value.Hash = apigen.Maybe[[]byte]{}
		}
		p.AgentSession = &s
	}
	if p.UserSession != nil {
		s := *p.UserSession
		s.TokenHash = apigen.Maybe[[]byte]{}
		p.UserSession = &s
	}
	if p.SystemConfig != nil {
		c := *p.SystemConfig
		c.MasterPasswordHash = apigen.Maybe[string]{}
		p.SystemConfig = &c
	}
	return out
}

// writtenToWriter builds the receipt of a write the writer always gets to
// see, whatever its grants: the entity it just created or changed, stamped
// and stripped for a browser but not filtered. A root session, which has no
// grants at all, reads the id of the user it created from it.
func (h *Handler) writtenToWriter(ctx apigen.Context, m pq.Mutation) *apigen.CoreWriteUpdate {
	u := pq.Written(m)
	if err := h.Queries.StampMeta(ctx, u); err != nil {
		panic(fmt.Sprintf("stamp receipt meta: %v", err))
	}
	browserUpdate(ctx, u)
	return u
}

// written builds the receipt of a committed write: the update stamped with
// the meta the rows now hold, filtered to what the writer may see.
func (h *Handler) written(ctx apigen.Context, m pq.Mutation) *apigen.CoreWriteUpdate {
	u := pq.Written(m)
	if err := h.Queries.StampMeta(ctx, u); err != nil {
		panic(fmt.Sprintf("stamp receipt meta: %v", err))
	}
	if visible := h.visibleUpdate(ctx, u); visible != nil {
		return visible
	}
	return &apigen.CoreWriteUpdate{Seq: u.Seq, Time: u.Time, Actor: u.Actor}
}

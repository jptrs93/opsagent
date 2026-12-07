package webuihandler

import (
	"fmt"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// writtenEntity is the newest leaf of a type in a receipt. A receipt states
// the write metadata of every entity it holds.
func writtenEntity(u *apigen.BlockFrame, t apigen.CoreEntityType) *heldLeaf {
	leaf := writtenLeaf(u, t)
	if leaf != nil && leaf.meta.CreatedTime == 0 {
		panic(fmt.Sprintf("receipt for %v %d carries no metadata: %+v", t, leaf.place.EntityID, leaf))
	}
	return leaf
}

func deploymentOf(u *apigen.BlockFrame) *apigen.DeploymentRecord {
	return deploymentOfLeaf(writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT))
}

func deploymentOfLeaf(m *heldLeaf) *apigen.DeploymentRecord {
	if m == nil || m.entity.Value.Deployment == nil {
		return nil
	}
	d := *m.entity.Value.Deployment
	d.ID = m.place.EntityID
	return &apigen.DeploymentRecord{Deployment: d, Metadata: m.meta}
}

func secretOf(u *apigen.BlockFrame) *pq.SecretEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_SECRET)
	if m == nil || m.entity.Value.Secret == nil {
		return nil
	}
	return &pq.SecretEvent{SecretID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.Secret}
}

func configOf(u *apigen.BlockFrame) *pq.PlainValueEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
	if m == nil || m.entity.Value.PlainValue == nil {
		return nil
	}
	return &pq.PlainValueEvent{PlainValueID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.PlainValue}
}

func assetOf(u *apigen.BlockFrame) *pq.AssetEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_ASSET)
	if m == nil || m.entity.Value.Asset == nil {
		return nil
	}
	return &pq.AssetEvent{AssetID: m.place.EntityID, Meta: m.meta, ValueVersion: m.place.Version, Value: *m.entity.Value.Asset}
}

func nodeOf(u *apigen.BlockFrame) *pq.NodeEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_NODE)
	if m == nil || m.entity.Value.Node == nil {
		return nil
	}
	return &pq.NodeEvent{NodeID: m.place.EntityID, Meta: m.meta, Value: *m.entity.Value.Node}
}

func networkPolicyOf(u *apigen.BlockFrame) *pq.NetworkPolicyEvent {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
	if m == nil || m.entity.Value.NetworkPolicy == nil {
		return nil
	}
	return &pq.NetworkPolicyEvent{NetworkPolicyID: m.place.EntityID, Meta: m.meta, Value: *m.entity.Value.NetworkPolicy}
}

func grantTemplateOf(u *apigen.BlockFrame) *apigen.AuthzGrantTemplate {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE)
	if m == nil {
		return nil
	}
	return m.entity.Value.AuthzGrantTemplate
}

func grantOf(u *apigen.BlockFrame) *apigen.AuthzGrant {
	m := writtenEntity(u, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
	if m == nil {
		return nil
	}
	return m.entity.Value.AuthzGrant
}

// moveRefusals is what a move preview refuses, as the ids each refusal code
// names.
func moveRefusals(t *testing.T, h *Handler, ctx apigen.Context, entityType apigen.CoreEntityType, id, spaceID uint64) map[string][]uint64 {
	t.Helper()
	preview, err := h.PostV1MovesPreview(ctx, &apigen.MovePreviewRequest{EntityType: entityType, EntityID: id, SpaceID: spaceID})
	if err != nil {
		t.Fatalf("move preview: %v", err)
	}
	out := map[string][]uint64{}
	for _, refusal := range preview.Refusals {
		ids := []uint64{}
		for _, entity := range refusal.Entities {
			ids = append(ids, entity.EntityID)
		}
		out[refusal.Code] = ids
	}
	return out
}

// moveReferrers is the referrer list a move must carry, as the preview
// answers it.
func moveReferrers(t *testing.T, h *Handler, ctx apigen.Context, entityType apigen.CoreEntityType, id, spaceID uint64) ([]apigen.DeploymentExpectedBlockSeq, []apigen.NetworkPolicyExpectedBlockSeq) {
	t.Helper()
	preview, err := h.PostV1MovesPreview(ctx, &apigen.MovePreviewRequest{EntityType: entityType, EntityID: id, SpaceID: spaceID})
	if err != nil {
		t.Fatalf("move preview: %v", err)
	}
	return preview.ReferencingDeployments, preview.ReferencingNetworkPolicies
}

// nodesEvict evicts a node as the evict dialog states it: an update of the
// node to evicted through the write.
func (h *Handler) nodesEvict(ctx apigen.Context, id uint64) (*pq.NodeEvent, error) {
	u, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{statetest.Evicted(h.Store, id)}})
	if err != nil {
		return nil, err
	}
	return nodeOf(u), nil
}

const (
	secretValueWrites     = apigen.OperationGroup_OPERATION_GROUP_SECRET_VALUE
	secretPlacementWrites = apigen.OperationGroup_OPERATION_GROUP_SECRET_PLACEMENT
)

// secretCreateRequest is the create of a secret as a test states it: a
// write of the group of secret values. SystemSpace names space 0.
type secretCreateRequest struct {
	Key              string
	Value            []byte
	SpaceID          uint64
	VaultDirectoryID apigen.Maybe[uint64]
	SystemSpace      bool
}

// secretSetRequest is the next value of a secret as a test states it.
type secretSetRequest struct {
	SecretID uint64
	Value    []byte
}

// secretRenameRequest is the next key of a secret as a test states it: a
// write of the group of secret placement.
type secretRenameRequest struct {
	SecretID uint64
	NewKey   string
}

func (h *Handler) postSecretsCreate(ctx apigen.Context, req *secretCreateRequest) (*apigen.BlockFrame, error) {
	secret := apigen.Secret{SpaceID: secretCreateSpace(req.SpaceID, req.SystemSpace), Fs: apigen.SecretFs{Key: req.Key, DirectoryID: req.VaultDirectoryID}}
	if req.SystemSpace {
		secret.Fs.DirectoryID = apigen.Maybe[uint64]{}
	}
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: secretValueWrites, Mutations: []apigen.Mutation{statetest.SecretValueWrite(h.Store, secret, req.Value)}})
}

func (h *Handler) postSecretsSet(ctx apigen.Context, req *secretSetRequest) (*apigen.BlockFrame, error) {
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: secretValueWrites, Mutations: []apigen.Mutation{
		statetest.SecretValueWrite(h.Store, apigen.Secret{ID: req.SecretID}, req.Value),
	}})
}

// postSecretsPlace states the place of a secret as change leaves it.
func (h *Handler) postSecretsPlace(ctx apigen.Context, id uint64, change func(*apigen.SecretFs)) (*apigen.BlockFrame, error) {
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: secretPlacementWrites, Mutations: []apigen.Mutation{
		statetest.SecretPlacementWrite(h.Store, id, change),
	}})
}

func (h *Handler) postSecretsRename(ctx apigen.Context, req *secretRenameRequest) (*apigen.BlockFrame, error) {
	return h.postSecretsPlace(ctx, req.SecretID, func(fs *apigen.SecretFs) { fs.Key = req.NewKey })
}

func (h *Handler) secretsCreate(ctx apigen.Context, req *secretCreateRequest) (*pq.SecretEvent, error) {
	u, err := h.postSecretsCreate(ctx, req)
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

func (h *Handler) secretsSet(ctx apigen.Context, req *secretSetRequest) (*pq.SecretEvent, error) {
	u, err := h.postSecretsSet(ctx, req)
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

func (h *Handler) secretsGenerate(ctx apigen.Context, req *apigen.SecretGenerateRequest) (*pq.SecretEvent, error) {
	u, err := h.PostV1SecretsGenerate(ctx, req)
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

// secretsMove moves a secret as the explorer states it: to another space as
// the write of a move, and inside its space as a write of the group of
// secret placement.
func (h *Handler) secretsMove(ctx apigen.Context, req *secretMoveRequest) (*pq.SecretEvent, error) {
	var (
		u   *apigen.BlockFrame
		err error
	)
	held, _ := secrets.Get(h.Store.Queries(), req.SecretID)
	if req.SpaceID.Present && (held == nil || held.Value.SpaceID != req.SpaceID.Value) {
		u, err = h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: secretMoves, Mutations: h.secretMoveMutations(req)})
	} else {
		u, err = h.postSecretsPlace(ctx, req.SecretID, func(fs *apigen.SecretFs) { fs.DirectoryID = req.VaultDirectoryID })
	}
	if err != nil {
		return nil, err
	}
	return secretOf(u), nil
}

const (
	viewedUpdates = apigen.OperationGroup_OPERATION_GROUP_VIEWED_UPDATES
	userApprovals = apigen.OperationGroup_OPERATION_GROUP_USER_APPROVAL

	userEntityT         = apigen.CoreEntityType_CORE_ENTITY_USER
	userInviteEntityT   = apigen.CoreEntityType_CORE_ENTITY_USER_INVITE
	userRecoveryEntityT = apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY
	nodeInviteEntityT   = apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE
	agentSessionEntityT = apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION
	agentInviteEntityT  = apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE
)

// postViewedUpdate is the update of one entity as a browser states it: the
// entity it holds, without the fields no viewer receives, with one change.
func (h *Handler) postViewedUpdate(ctx apigen.Context, t apigen.CoreEntityType, id uint64, change func(*apigen.CoreEntityValueOneof)) (*apigen.BlockFrame, error) {
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: viewedUpdates, Mutations: []apigen.Mutation{
		statetest.ViewedUpdate(h.Store, t, id, change),
	}})
}

func revokedNow() apigen.Maybe[time.Time] { return apigen.Some(time.Now().Truncate(time.Second)) }

func (h *Handler) userInvitesRevoke(ctx apigen.Context, id uint64) (*apigen.BlockFrame, error) {
	return h.postViewedUpdate(ctx, userInviteEntityT, id, func(v *apigen.CoreEntityValueOneof) { v.UserInvite.RevokedAt = revokedNow() })
}

func (h *Handler) userRecoveriesRevoke(ctx apigen.Context, id uint64) (*apigen.BlockFrame, error) {
	return h.postViewedUpdate(ctx, userRecoveryEntityT, id, func(v *apigen.CoreEntityValueOneof) { v.UserRecovery.RevokedAt = revokedNow() })
}

// nodesAccept and nodesReject answer a request for enrolment as the
// Enrollments tab states the answer: an update of the node through the
// write.
func (h *Handler) nodesAccept(ctx apigen.Context, id uint64, name string) (*apigen.BlockFrame, error) {
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{statetest.Accepted(h.Store, id, name)}})
}

func (h *Handler) nodesReject(ctx apigen.Context, id uint64) (*apigen.BlockFrame, error) {
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{statetest.Rejected(h.Store, id)}})
}

func (h *Handler) nodeInvitesRevoke(ctx apigen.Context, id uint64) (*apigen.BlockFrame, error) {
	return h.postViewedUpdate(ctx, nodeInviteEntityT, id, func(v *apigen.CoreEntityValueOneof) { v.NodeInvite.RevokedAt = revokedNow() })
}

// agentSessionsApprove approves the request of an agent as the browser of
// the user states it.
func (h *Handler) agentSessionsApprove(ctx apigen.Context, sessionID string) error {
	row, err := h.Store.Queries().GetAgentSession(ctx, sessionID)
	if err != nil {
		return err
	}
	_, err = h.postViewedUpdate(ctx, agentSessionEntityT, row.ID, func(v *apigen.CoreEntityValueOneof) {
		v.AgentSession.Status = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED
		v.AgentSession.ApprovedAt = revokedNow()
	})
	return err
}

type userApproveRequest struct {
	UserID uint64
	Grants []apigen.AuthzGrantSource
}

// usersApprove approves a user as the browser of a cluster admin states it:
// the user made active, and a grant for each source that selects the user.
func (h *Handler) usersApprove(ctx apigen.Context, req *userApproveRequest) (*apigen.BlockFrame, error) {
	mutations := []apigen.Mutation{statetest.ViewedUpdate(h.Store, userEntityT, req.UserID, func(v *apigen.CoreEntityValueOneof) {
		v.User.Status = apigen.UserStatus_USER_STATUS_ACTIVE
	})}
	for _, source := range req.Grants {
		m := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{
			AuthzGrant: &apigen.AuthzGrant{Users: authz.ExactUsers(req.UserID), Grant: source},
		}})
		m.Header.Version = 1
		mutations = append(mutations, m)
	}
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: userApprovals, Mutations: mutations})
}

// usersReject rejects a user as the browser of a cluster admin states it:
// the user made rejected, and nothing else.
func (h *Handler) usersReject(ctx apigen.Context, userID uint64) (*apigen.BlockFrame, error) {
	return h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: userApprovals, Mutations: []apigen.Mutation{
		statetest.ViewedUpdate(h.Store, userEntityT, userID, func(v *apigen.CoreEntityValueOneof) {
			v.User.Status = apigen.UserStatus_USER_STATUS_REJECTED
		}),
	}})
}

// nodeInviteCreated is a node invite as the browser that created it holds
// it: the id the write gave it and the token of its key.
type nodeInviteCreated struct {
	ID    uint64
	Token string
}

var testLinkKeys atomic.Uint64

func testLinkKey() string {
	return fmt.Sprintf("the-key-of-a-test-invite-%020d", testLinkKeys.Add(1))
}

// postNodeInvite creates a node invite as a browser does: it makes the key
// of the link, states it, and forms the token with the id of the receipt.
// An invite that states no limit allows 10 nodes.
func (h *Handler) postNodeInvite(ctx apigen.Context, invite apigen.NodeInvite) (*nodeInviteCreated, error) {
	secret := testLinkKey()
	invite.LinkKey = secret
	if !invite.MaxUses.Present {
		invite.MaxUses = apigen.Some(uint32(10))
	}
	m := apigen.CreateMutationOf(nodeInviteEntityT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NodeInvite: &invite}})
	m.Header.Version = 1
	frame, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{m}})
	if err != nil {
		return nil, err
	}
	id := writtenEntity(frame, nodeInviteEntityT).entity.Value.NodeInvite.ID
	return &nodeInviteCreated{ID: id, Token: fmt.Sprintf("%s%d.%s", nodeInviteTokenKind, id, secret)}, nil
}

// agentInviteCreated is an agent session invite as the browser that created
// it holds it: the id the write gave it and the token of its key.
type agentInviteCreated struct {
	ID    uint64
	Token string
}

// postAgentInvite creates an agent session invite as a browser does: it
// makes the key of the link, states it, and forms the token with the id of
// the receipt. An invite that states no expiry expires in an hour, and one
// that states no limit allows 10 requests.
func (h *Handler) postAgentInvite(ctx apigen.Context, invite apigen.AgentSessionInvite) (*agentInviteCreated, error) {
	secret := testLinkKey()
	invite.LinkKey = secret
	if !invite.MaxUses.Present {
		invite.MaxUses = apigen.Some(uint32(10))
	}
	if invite.ExpiresAt.IsZero() {
		invite.ExpiresAt = time.Now().Add(time.Hour).Truncate(time.Second)
	}
	m := apigen.CreateMutationOf(agentInviteEntityT, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSessionInvite: &invite}})
	m.Header.Version = 1
	frame, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{m}})
	if err != nil {
		return nil, err
	}
	id := writtenEntity(frame, agentInviteEntityT).entity.Value.AgentSessionInvite.ID
	return &agentInviteCreated{ID: id, Token: fmt.Sprintf("%s%d.%s", agentInviteTokenKind, id, secret)}, nil
}

func (h *Handler) agentInvitesRevoke(ctx apigen.Context, id uint64) (*apigen.BlockFrame, error) {
	return h.postViewedUpdate(ctx, agentInviteEntityT, id, func(v *apigen.CoreEntityValueOneof) { v.AgentSessionInvite.RevokedAt = revokedNow() })
}

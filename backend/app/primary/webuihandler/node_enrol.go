package webuihandler

import (
	"crypto/subtle"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/middleware/clientaddr"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

// Node enrolment. A node invite is a link that many machines may follow,
// until it is revoked. A machine that follows it asks to be enrolled: the
// request is a write the invite authors, the create of a node in the status
// enrolment requested. A user with the permission to create a node then
// accepts or rejects the node, as an update of the node through the write.
// The machine asks for its certificate with its certificate request alone,
// and is answered with one once it is a member.

var (
	NodeInviteInvalidErr              = apigen.NewApiErr("This node invite is not valid", "node_invite_invalid", http.StatusUnauthorized)
	EnrollmentWriteGroupErr           = apigen.NewApiErr("The write is not a request for enrolment", "enrollment_write_group", http.StatusBadRequest)
	EnrollmentAfterMigrationErr       = apigen.NewApiErr("This cluster has migrated its storage and this release enrols no node after that", "enrollment_after_migration", http.StatusConflict)
	EnrollmentProtocolMismatchErr     = apigen.NewApiErr("Enrolling node runs a different OpenDeploy release than the primary", "enrollment_protocol_mismatch", http.StatusBadRequest)
	EnrollmentInvalidCSRErr           = apigen.NewApiErr("The certificate request of the node is invalid", "enrollment_invalid_csr", http.StatusBadRequest)
	EnrollmentSigningNotConfiguredErr = apigen.NewApiErr("Cluster CA signing key is not available", "enrollment_signing_not_configured", http.StatusServiceUnavailable)
)

// clusterCA is the certificate of the cluster CA, which signs the
// certificate of every node.
func (h *Handler) clusterCA() ([]byte, error) {
	material, err := pki.LoadPrimary(h.Secrets)
	if errors.Is(err, secrets.ErrLocked) || errors.Is(err, laws.ErrSecretNotFound) {
		return nil, EnrollmentSigningNotConfiguredErr
	}
	if err != nil {
		return nil, fmt.Errorf("loading the cluster CA: %w", err)
	}
	return material.CACert, nil
}

// GetV1NodeInvitesClusterCa is the fingerprint of the cluster CA. The
// browser that creates a node invite puts it in the link of the invite.
func (h *Handler) GetV1NodeInvitesClusterCa(ctx apigen.Context) (*apigen.ClusterCaFingerprint, error) {
	if err := h.requireAccess(ctx, vCreate, eNode, 0, 0); err != nil {
		return nil, err
	}
	caCert, err := h.clusterCA()
	if err != nil {
		return nil, err
	}
	fingerprint, err := certu.CertificatePEMSPKISHA256(caCert)
	if err != nil {
		return nil, fmt.Errorf("computing the fingerprint of the cluster CA: %w", err)
	}
	return &apigen.ClusterCaFingerprint{Fingerprint: fingerprint}, nil
}

// nodeInviteOf is the id of the invite whose token this is. The token is
// n_<id>.<key>, and the invite holds the key, which the author of the
// invite made and stated. Whether the invite still makes a node is a rule
// of the write, which the engine checks.
func (h *Handler) nodeInviteOf(ctx apigen.Context, token string) (uint64, error) {
	id, key, ok := splitLinkToken(token, nodeInviteTokenKind)
	if !ok {
		return 0, NodeInviteInvalidErr
	}
	row, err := h.Store.Queries().GetNodeInvite(ctx, id)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, NodeInviteInvalidErr
	}
	if err != nil {
		return 0, err
	}
	if subtle.ConstantTimeCompare([]byte(row.Invite.LinkKey), []byte(key)) != 1 {
		return 0, NodeInviteInvalidErr
	}
	return id, nil
}

// PostV1NodesEnrollmentsRequest is the request of a machine for enrolment.
// It carries the token of a node invite and no session. The write it states
// is submitted with the invite as its author. The certificate request is
// beside the write and is not stored: it shows that the machine holds the
// key its identifier is the hash of.
func (h *Handler) PostV1NodesEnrollmentsRequest(ctx apigen.Context, req *apigen.NodeEnrollmentRequest) (*apigen.WriteReply, error) {
	invite, err := h.nodeInviteOf(ctx, req.Token)
	if err != nil {
		return nil, err
	}
	if req.ClusterProtocolVersion != apigen.ClusterProtocolVersion {
		slog.WarnContext(ctx, fmt.Sprintf("refused an enrollment request with cluster protocol %d, this release speaks %d", req.ClusterProtocolVersion, apigen.ClusterProtocolVersion), "invite", invite)
		return nil, EnrollmentProtocolMismatchErr
	}
	if req.Write.OperationGroupID != apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST {
		return nil, EnrollmentWriteGroupErr
	}
	if h.Migration.Progress().Stage == migration.Following {
		slog.WarnContext(ctx, "refused an enrollment request: the storage is migrated and this release enrols no node after it", "invite", invite)
		return nil, EnrollmentAfterMigrationErr
	}
	peer := clientaddr.From(ctx)
	var identifier string
	if len(req.Write.Mutations) == 1 {
		if e := req.Write.Mutations[0].Entity(); e != nil && e.Value.Node != nil {
			identifier = e.Value.Node.Reported.Identifier
			if err := certu.VerifySecondaryCertificateRequest(req.CertificateRequest, identifier); err != nil {
				slog.WarnContext(ctx, fmt.Sprintf("refused an enrollment request with an invalid certificate request identifier=%s peer=%s", identifier, peer), "err", err, "invite", invite)
				return nil, EnrollmentInvalidCSRErr
			}
		}
	}
	op := state.Operation{Author: apigen.NodeInviteAuthor(invite), Group: req.Write.OperationGroupID, Mutations: req.Write.Mutations}
	receipt, err := h.submit(ctx, op)
	if err != nil {
		var refused *state.OperationError
		if errors.As(err, &refused) {
			if rejection, ok := refused.Rejection(); ok {
				slog.InfoContext(ctx, fmt.Sprintf("enrollment request refused identifier=%s peer=%s: %v", identifier, peer, refused), "invite", invite)
				return &apigen.WriteReply{Result: apigen.WriteReplyResultOneof{Refused: &rejection}}, nil
			}
		}
		return nil, mapWriteErr(err)
	}
	nodeID := receipt.Applied[0].Mutation.EntityID()
	nodes.Requested(h.Store, nodeID, peer)
	slog.InfoContext(ctx, fmt.Sprintf("enrollment requested identifier=%s peer=%s", identifier, peer), "invite", invite, "node", nodeID)
	return &apigen.WriteReply{Result: apigen.WriteReplyResultOneof{Receipt: h.writtenToWriter(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE, nodeID)}}, nil
}

// PostV1NodesEnrollmentsCertificate answers a machine with the state of the
// node whose identifier is the hash of the key of its certificate request,
// and with the certificate of the node once it is a member. It writes
// nothing. It carries no credential: the certificate is signed for the key
// of the request, and its holder alone can use it.
func (h *Handler) PostV1NodesEnrollmentsCertificate(ctx apigen.Context, req *apigen.NodeCertificateRequest) (*apigen.NodeCertificateReply, error) {
	if req.ClusterProtocolVersion != apigen.ClusterProtocolVersion {
		return nil, EnrollmentProtocolMismatchErr
	}
	identifier, err := certu.SecondaryCertificateRequestIdentifier(req.CertificateRequest)
	if err != nil {
		return nil, EnrollmentInvalidCSRErr
	}
	reply := func(s apigen.NodeEnrollmentState) (*apigen.NodeCertificateReply, error) {
		return &apigen.NodeCertificateReply{State: s}, nil
	}
	row, err := h.Store.Queries().GetNodeRowByIdentifier(ctx, identifier)
	if errors.Is(err, sql.ErrNoRows) {
		return reply(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_UNKNOWN)
	}
	if err != nil {
		return nil, err
	}
	node := state.NodeOf(row)
	switch {
	case node.Status == apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED:
		return reply(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_PENDING)
	case !isMember(node.Status):
		return reply(apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_REJECTED)
	}
	caCert, nodeCert, err := pki.SignSecondaryCertificateRequest(h.Secrets, req.CertificateRequest, identifier)
	if errors.Is(err, secrets.ErrLocked) || errors.Is(err, laws.ErrSecretNotFound) {
		return nil, EnrollmentSigningNotConfiguredErr
	}
	if err != nil {
		return nil, fmt.Errorf("signing the certificate request of node %d: %w", node.ID, err)
	}
	slog.InfoContext(ctx, fmt.Sprintf("signed the certificate of an enrolled node peer=%s", clientaddr.From(ctx)), "node", node.ID)
	return &apigen.NodeCertificateReply{
		State:    apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_ACCEPTED,
		Enrolled: apigen.Some(apigen.NodeEnrolled{NodeID: node.ID, NodeName: node.Name, CaCertificate: caCert, NodeCertificate: nodeCert}),
	}, nil
}

func isMember(status apigen.NodeLifecycleStatus) bool {
	for _, s := range pq.MemberNodeStatuses {
		if int64(status) == s {
			return true
		}
	}
	return false
}

package core

import (
	"bytes"
	"context"
	"crypto/subtle"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"encoding/pem"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/enrollment"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

type EnrollmentConfig struct {
	// Invite is the link of a node invite.
	Invite            string
	DataDir           string
	ClusterCAPath     string
	ClusterCertPath   string
	ClusterKeyPath    string
	OpendeployVersion string
	// Facts reads what the node states of itself in its request.
	Facts func(context.Context) (apigen.NodeFacts, error)
}

// ErrEnrollmentClosed is an enrolment that no retry completes: the request
// of this machine was rejected, or its invite makes no other node.
var ErrEnrollmentClosed = errors.New("enrollment is closed")

// enrollmentPollDelay is how long the machine waits before it asks again
// for its certificate, by the time since its first question.
func enrollmentPollDelay(elapsed time.Duration) time.Duration {
	switch {
	case elapsed < time.Minute:
		return 2 * time.Second
	case elapsed < 2*time.Minute:
		return 15 * time.Second
	}
	return 30 * time.Second
}

// Enroll makes this machine a node of the cluster. It asks the primary for
// the certificate of the node whose identifier is the hash of its key. A
// primary that does not know the node is sent the request for enrolment,
// which the invite authors. The machine then asks again at intervals until
// a user has accepted or rejected the node. An accepted node stores its id
// and then its certificate, and takes its first projection from its first
// session.
func Enroll(ctx context.Context, cfg EnrollmentConfig) error {
	ctx = logu.AddTag(ctx, "Enrollment")
	link, err := enrollment.ParseInviteLink(cfg.Invite)
	if err != nil {
		return err
	}
	clusterKeyPEM, err := loadOrGenerateClusterKey(cfg.ClusterKeyPath)
	if err != nil {
		return err
	}
	machineID, csrPEM, err := certu.SecondaryIdentity(clusterKeyPEM)
	if err != nil {
		return err
	}
	slog.InfoContext(ctx, fmt.Sprintf("secondary enrollment identity ready requestingMachineID=%s keyPath=%s primary=%s", machineID, cfg.ClusterKeyPath, link.BaseURL))
	capi := apigen.NewApiServerCapi(link.BaseURL, apigen.WithApiServerCapiHTTPClient(enrollmentHTTPClient()))
	version := strings.TrimSpace(cfg.OpendeployVersion)

	started := time.Now()
	for {
		enrolled, err := enrollmentStep(ctx, capi, link, version, csrPEM, func() (apigen.Node, error) {
			facts, err := cfg.Facts(ctx)
			if err != nil {
				return apigen.Node{}, err
			}
			reported, err := reportedOf(machineID, facts, nil)
			if err != nil {
				return apigen.Node{}, err
			}
			return apigen.Node{
				Status:   apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED,
				Operator: apigen.NodeOperator{Name: machineID, Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}},
				Reported: reported,
				Invite:   apigen.Some(link.InviteID),
			}, nil
		})
		if errors.Is(err, ErrEnrollmentClosed) {
			return err
		}
		if ctxErr := ctx.Err(); ctxErr != nil {
			return ctxErr
		}
		if err != nil {
			slog.WarnContext(ctx, fmt.Sprintf("secondary enrollment could not reach the primary; retrying primary=%s requestingMachineID=%s", link.BaseURL, machineID), "err", err)
		}
		if enrolled != nil {
			if err := checkEnrolled(enrolled, link.CAFingerprint, machineID, clusterKeyPEM); err != nil {
				return fmt.Errorf("the primary answered with a certificate this machine does not accept: %w", err)
			}
			store := state.Open(filepath.Join(cfg.DataDir, DBName))
			store.SetNodeID(enrolled.NodeID)
			store.Close()
			if err := writeEnrollmentTLSBundle(cfg, enrolled, clusterKeyPEM); err != nil {
				return err
			}
			slog.InfoContext(ctx, fmt.Sprintf("secondary enrollment accepted node=%d name=%s", enrolled.NodeID, enrolled.NodeName))
			return nil
		}
		select {
		case <-time.After(enrollmentPollDelay(time.Since(started))):
		case <-ctx.Done():
			return ctx.Err()
		}
	}
}

// enrollmentStep asks the primary once for the certificate of this machine,
// and makes the request for enrolment when the primary does not know the
// machine. It returns what an accepted node is given, and nil while the
// request is open.
func enrollmentStep(ctx context.Context, capi *apigen.ApiServerCapi, link enrollment.InviteLink, version string, csrPEM []byte, node func() (apigen.Node, error)) (*apigen.NodeEnrolled, error) {
	reply, err := capi.PostV1NodesEnrollmentsCertificate(ctx, &apigen.NodeCertificateRequest{
		CertificateRequest: csrPEM, ClusterProtocolVersion: apigen.ClusterProtocolVersion, OpendeployVersion: version,
	})
	if err != nil {
		return nil, err
	}
	switch reply.State {
	case apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_ACCEPTED:
		if !reply.Enrolled.Present {
			return nil, fmt.Errorf("the primary accepted the node and sent no certificate")
		}
		return &reply.Enrolled.Value, nil
	case apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_REJECTED:
		return nil, fmt.Errorf("%w: the request of this machine was rejected, or its node was evicted; reinstall the secondary to enroll a new identity", ErrEnrollmentClosed)
	case apigen.NodeEnrollmentState_NODE_ENROLLMENT_STATE_PENDING:
		return nil, nil
	}
	stated, err := node()
	if err != nil {
		return nil, err
	}
	written, err := capi.PostV1NodesEnrollmentsRequest(ctx, &apigen.NodeEnrollmentRequest{
		Token: link.Token,
		Write: apigen.WriteRequest{
			OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST,
			Mutations:        []apigen.Mutation{apigen.NodeEnrollmentMutationOf(stated)},
		},
		CertificateRequest: csrPEM, ClusterProtocolVersion: apigen.ClusterProtocolVersion,
	})
	if unauthorized(err) {
		return nil, fmt.Errorf("%w: the primary does not take this node invite; set OPENDEPLOY_NODE_INVITE in /etc/opendeploy/env to the link of a new node invite and restart the service", ErrEnrollmentClosed)
	}
	if err != nil {
		return nil, err
	}
	refused := written.Result.Refused
	if refused == nil {
		slog.InfoContext(ctx, "secondary enrollment requested; waiting for a user to accept it")
		return nil, nil
	}
	if g := refused.Rejection.Value.Group; g != nil && g.Rule == apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED {
		return nil, fmt.Errorf("%w: the node invite is revoked, expired or used up; set OPENDEPLOY_NODE_INVITE in /etc/opendeploy/env to the link of a new node invite and restart the service", ErrEnrollmentClosed)
	}
	detail, _ := json.Marshal(refused)
	return nil, fmt.Errorf("the primary refused the request for enrollment: %s", detail)
}

func unauthorized(err error) bool {
	var ptr *apigen.ApiErr
	if errors.As(err, &ptr) {
		return ptr.Code == http.StatusUnauthorized
	}
	var val apigen.ApiErr
	return errors.As(err, &val) && val.Code == http.StatusUnauthorized
}

// checkEnrolled checks what the primary answered an accepted node with. The
// machine does not authenticate the listener that answered, so it accepts
// the cluster CA by the fingerprint of its invite link alone, and its own
// certificate only when that CA signed it for the key and the identifier of
// this machine.
func checkEnrolled(enrolled *apigen.NodeEnrolled, caFingerprint []byte, machineID string, keyPEM []byte) error {
	if enrolled.NodeID == 0 {
		return fmt.Errorf("it names no node")
	}
	got, err := certu.CertificatePEMSPKISHA256(enrolled.CaCertificate)
	if err != nil {
		return fmt.Errorf("the cluster CA: %w", err)
	}
	gotBytes, err := certu.ParseSHA256Fingerprint(got)
	if err != nil {
		return err
	}
	if subtle.ConstantTimeCompare(gotBytes, caFingerprint) != 1 {
		return fmt.Errorf("the cluster CA has the fingerprint %s, and the invite link states %s", got, certu.FormatSHA256Fingerprint(caFingerprint))
	}
	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(enrolled.CaCertificate) {
		return fmt.Errorf("the cluster CA is no certificate")
	}
	block, _ := pem.Decode(enrolled.NodeCertificate)
	if block == nil {
		return fmt.Errorf("the node certificate is no PEM")
	}
	cert, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		return fmt.Errorf("the node certificate: %w", err)
	}
	if _, err := cert.Verify(x509.VerifyOptions{Roots: roots, KeyUsages: []x509.ExtKeyUsage{x509.ExtKeyUsageAny}}); err != nil {
		return fmt.Errorf("the node certificate is not signed by the cluster CA: %w", err)
	}
	if cert.Subject.CommonName != machineID {
		return fmt.Errorf("the node certificate is for %q and not for this machine", cert.Subject.CommonName)
	}
	if _, err := tls.X509KeyPair(enrolled.NodeCertificate, keyPEM); err != nil {
		return fmt.Errorf("the node certificate is not for the key of this machine: %w", err)
	}
	return nil
}

func writeEnrollmentTLSBundle(cfg EnrollmentConfig, enrolled *apigen.NodeEnrolled, keyPEM []byte) error {
	if len(enrolled.CaCertificate) == 0 || len(enrolled.NodeCertificate) == 0 || len(keyPEM) == 0 {
		return fmt.Errorf("accepted enrollment response missing TLS material")
	}
	if err := os.WriteFile(cfg.ClusterCAPath, enrolled.CaCertificate, 0o644); err != nil {
		return fmt.Errorf("writing cluster CA: %w", err)
	}
	if err := os.WriteFile(cfg.ClusterCertPath, enrolled.NodeCertificate, 0o644); err != nil {
		return fmt.Errorf("writing secondary cert: %w", err)
	}
	if err := os.WriteFile(cfg.ClusterKeyPath, keyPEM, 0o600); err != nil {
		return fmt.Errorf("writing secondary key: %w", err)
	}
	return nil
}

// enrollmentHTTPClient reaches the web listener of the primary. The machine
// has no trust root for that listener, so it does not check the certificate
// of it. TLS still prevents passive capture. What the machine takes from
// the listener it checks itself (checkEnrolled).
func enrollmentHTTPClient() *http.Client {
	return &http.Client{
		Timeout:   30 * time.Second,
		Transport: &http.Transport{TLSClientConfig: &tls.Config{InsecureSkipVerify: true}},
	}
}

func loadOrGenerateClusterKey(path string) ([]byte, error) {
	if path == "" {
		return nil, fmt.Errorf("cluster key path is empty")
	}
	keyPEM, err := os.ReadFile(path)
	if err == nil && len(bytes.TrimSpace(keyPEM)) > 0 {
		return keyPEM, nil
	}
	if err != nil && !os.IsNotExist(err) {
		return nil, err
	}
	keyPEM, err = certu.GenerateSecondaryKey()
	if err != nil {
		return nil, err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o750); err != nil {
		return nil, err
	}
	if err := os.WriteFile(path, keyPEM, 0o600); err != nil {
		return nil, err
	}
	return keyPEM, nil
}

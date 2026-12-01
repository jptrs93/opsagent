package clusterhandler

import (
	"errors"
	"net/http"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/acmeissue"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
)

var (
	acmeAttemptNotFoundErr   = apigen.NewApiErr("Not found", "acme_attempt_not_found", http.StatusNotFound)
	acmeAttemptClosedErr     = apigen.NewApiErr("The attempt is closed", "acme_attempt_closed", http.StatusConflict)
	acmeAttemptStateErr      = apigen.NewApiErr("The attempt is not in a state that takes this report", "acme_attempt_wrong_state", http.StatusConflict)
	acmeCertificateErr       = apigen.NewApiErr("The certificate is not for the hostname of the attempt or does not match its key", "acme_certificate_invalid", http.StatusBadRequest)
	acmeSecretsLockedErr     = apigen.NewApiErr("The secrets store is locked", "secrets_locked", http.StatusServiceUnavailable)
	acmeChallengeRequiredErr = apigen.NewApiErr("The challenge has no token or no key authorisation", "acme_challenge_invalid", http.StatusBadRequest)
)

func acmeErr(err error) error {
	switch {
	case err == nil:
		return nil
	case errors.Is(err, acmeissue.ErrAttemptNotFound):
		return acmeAttemptNotFoundErr
	case errors.Is(err, acmeissue.ErrNotInitiator), errors.Is(err, acmeissue.ErrNotAnswering):
		return clusterForbiddenErr
	case errors.Is(err, acmeissue.ErrAttemptClosed):
		return acmeAttemptClosedErr
	case errors.Is(err, acmeissue.ErrWrongState):
		return acmeAttemptStateErr
	case errors.Is(err, acmeissue.ErrInvalidCertificate):
		return acmeCertificateErr
	case errors.Is(err, acmeissue.ErrInvalidAttempt):
		return acmeChallengeRequiredErr
	case errors.Is(err, secrets.ErrLocked):
		return acmeSecretsLockedErr
	}
	return err
}

func (p *Handler) PostV1ClusterAcmeChallenge(authCtx apigen.Context, req *apigen.ClusterAcmeChallengeRequest) error {
	nodeID, err := p.requireNodeID(authCtx)
	if err != nil {
		return err
	}
	return acmeErr(acmeissue.PostChallenge(authCtx, p.store, time.Now(), nodeID, req.AttemptID, apigen.AcmeChallengeAnswer{Token: req.Token, KeyAuthorization: req.KeyAuthorization}))
}

func (p *Handler) PostV1ClusterAcmeReady(authCtx apigen.Context, req *apigen.ClusterAcmeReadyRequest) error {
	nodeID, err := p.requireNodeID(authCtx)
	if err != nil {
		return err
	}
	return acmeErr(acmeissue.ReportReady(authCtx, p.store, time.Now(), nodeID, req.AttemptID))
}

func (p *Handler) PostV1ClusterAcmeCertificate(authCtx apigen.Context, req *apigen.ClusterAcmeCertificateRequest) error {
	nodeID, err := p.requireNodeID(authCtx)
	if err != nil {
		return err
	}
	return acmeErr(acmeissue.Register(authCtx, p.store, p.secrets, nodeID, req.AttemptID, req.ChainPem, req.KeyPem))
}

func (p *Handler) PostV1ClusterAcmeFailure(authCtx apigen.Context, req *apigen.ClusterAcmeFailureRequest) error {
	nodeID, err := p.requireNodeID(authCtx)
	if err != nil {
		return err
	}
	return acmeErr(acmeissue.ReportFailure(authCtx, p.store, time.Now(), nodeID, req.AttemptID, req.Reason))
}

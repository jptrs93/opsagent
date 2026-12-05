package deployments

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/laws"
)

type NixSourceVerifier interface {
	ValidateNixSource(ctx context.Context, repo, commit, flakePath string) (bool, error)
}

// CertSecretRevealer opens the secret an ingress names as its certificate.
type CertSecretRevealer interface {
	RevealByRef(ref apigen.ValueRef) ([]byte, error)
}

// Admission is what a write of a deployment is checked against beside the
// state, before it is submitted: the repository of a Nix source, and the
// content of a secret that an ingress names as its certificate. The engine
// reads neither.
type Admission struct {
	Secrets     CertSecretRevealer
	GitVersions NixSourceVerifier
}

// Check is the checks of a create or an update. existing is the version
// before it, and nil in a create.
func (a *Admission) Check(ctx context.Context, existing, updated *apigen.DeploymentRecord) error {
	if err := a.checkCertSecrets(existing, updated); err != nil {
		return err
	}
	return a.verifySource(ctx, existing, updated)
}

// checkCertSecrets reads each certificate the spec names. A spec that
// differs from the one before it in its workload version alone is not
// checked, so a certificate that expired since does not refuse a stop.
func (a *Admission) checkCertSecrets(existing, updated *apigen.DeploymentRecord) error {
	if a.Secrets == nil || existing != nil && deployrules.SpecKept(existing, &updated.Deployment.Spec) {
		return nil
	}
	for _, cert := range deployrules.CertSecrets(&updated.Deployment.Spec) {
		value, err := a.Secrets.RevealByRef(cert.Ref)
		if errors.Is(err, laws.ErrSecretNotFound) {
			continue
		}
		if err != nil {
			return deployrules.InvalidConfigErrf("networking.ingress.httpsConfig.certSource.secret: reading secret %s failed", cert.Ref)
		}
		if err := deployrules.CheckCertSecret(value, cert.Ref, cert.Hostname, time.Now()); err != nil {
			return err
		}
	}
	return nil
}

// verifySource asks the repository of a running Nix deployment for the
// commit it would build, when the write starts it or changes what it builds.
func (a *Admission) verifySource(ctx context.Context, existing, updated *apigen.DeploymentRecord) error {
	spec := &updated.Deployment.Spec
	nix := deployrules.NixSource(spec)
	if !updated.WorkloadRunning() || nix == nil {
		return nil
	}
	if existing != nil && existing.WorkloadRunning() && updated.WorkloadVersion() == existing.WorkloadVersion() &&
		deployrules.SameNixBuildConfig(deployrules.NixSource(&existing.Deployment.Spec), nix) {
		return nil
	}
	if a.GitVersions == nil {
		return apigen.NewApiErr("Nix source verification is not configured", "nix_source_verification_unavailable", http.StatusServiceUnavailable)
	}
	if _, err := a.GitVersions.ValidateNixSource(ctx, nix.Repo, spec.WorkloadVersion(), nix.Flake); err != nil {
		return apigen.NewApiErr(fmt.Sprintf("Nix source verification failed: %v", err), "nix_source_verification_failed", http.StatusBadRequest)
	}
	return nil
}

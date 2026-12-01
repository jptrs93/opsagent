package secondary

import (
	"context"
	"fmt"
	"log/slog"
	"net/http"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/netproxy"
	"github.com/jptrs93/opsagent/backend/lib/acmenode"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

const certFetchRetry = 30 * time.Second

// primaryAcme is a worker's reports on an ACME attempt, through the cluster
// endpoints of the primary.
type primaryAcme struct {
	capi *apigen.OpsagentClusterV1Capi
}

func newPrimaryAcme(baseURL string, client *http.Client) primaryAcme {
	return primaryAcme{capi: apigen.NewOpsagentClusterV1Capi(baseURL, apigen.WithOpsagentClusterV1CapiHTTPClient(client))}
}

func (p primaryAcme) ReportChallenge(ctx context.Context, attemptID uint64, token, keyAuthorization string) error {
	return p.capi.PostV1ClusterAcmeChallenge(ctx, &apigen.ClusterAcmeChallengeRequest{AttemptID: attemptID, Token: token, KeyAuthorization: keyAuthorization})
}

func (p primaryAcme) ReportReady(ctx context.Context, attemptID uint64) error {
	return p.capi.PostV1ClusterAcmeReady(ctx, &apigen.ClusterAcmeReadyRequest{AttemptID: attemptID})
}

func (p primaryAcme) RegisterCertificate(ctx context.Context, attemptID uint64, chainPEM, keyPEM []byte) error {
	return p.capi.PostV1ClusterAcmeCertificate(ctx, &apigen.ClusterAcmeCertificateRequest{AttemptID: attemptID, ChainPem: chainPEM, KeyPem: keyPEM})
}

func (p primaryAcme) ReportFailure(ctx context.Context, attemptID uint64, reason string) error {
	return p.capi.PostV1ClusterAcmeFailure(ctx, &apigen.ClusterAcmeFailureRequest{AttemptID: attemptID, Reason: reason})
}

// missingCertSecrets lists the certificate secrets the node's routes serve
// and the node does not hold.
func missingCertSecrets(store *state.Service, inputs *runtimeinputs.RuntimeInputs, predicate storage.InstancePredicate, acme *acmenode.Holder) []apigen.ValueRef {
	var missing []apigen.ValueRef
	seen := make(map[apigen.ValueRef]struct{})
	add := func(ref apigen.ValueRef) {
		if _, dup := seen[ref]; dup {
			return
		}
		seen[ref] = struct{}{}
		if _, held := inputs.ResolveSecret(ref); !held {
			missing = append(missing, ref)
		}
	}
	bindings := acmenode.Bindings(acme.Get().Attempts)
	for _, ref := range bindings {
		add(ref)
	}
	for _, ref := range netproxy.CertRefs(store.FetchScheduledSnapshot(predicate), bindings) {
		if ref.Present {
			add(ref.Value)
		}
	}
	return missing
}

// runCertSecretFetch fetches the certificate secrets the stored projection
// names. They are dependents of the projection: the node fetches the ones it
// lacks when the projection changes and when a session opens, and tries a
// failed fetch again. Each arrival is signalled on held, and the proxy's
// bundle takes the certificate then.
func runCertSecretFetch(ctx context.Context, store *state.Service, inputs *runtimeinputs.RuntimeInputs, predicate storage.InstancePredicate, acme *acmenode.Holder, held chan<- struct{}) {
	ctx = logu.AddTag(ctx, "CertFetch")
	acmeUpdates, unsubscribeAcme := acme.Subscribe()
	defer unsubscribeAcme()
	_, instanceUpdates, unsubscribeInstances := store.MustFetchScheduledSnapshotAndSubscribe(predicate)
	defer func() { unsubscribeInstances() }()
	retry := time.NewTimer(0)
	defer retry.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-acmeUpdates:
		case _, ok := <-instanceUpdates:
			if !ok {
				unsubscribeInstances()
				_, instanceUpdates, unsubscribeInstances = store.MustFetchScheduledSnapshotAndSubscribe(predicate)
			}
		case <-retry.C:
		}
		fetched, failed := false, false
		for _, ref := range missingCertSecrets(store, inputs, predicate, acme) {
			if err := inputs.EnsureSecretRefs(ctx, []apigen.ValueRef{ref}); err != nil {
				failed = true
				slog.DebugContext(ctx, fmt.Sprintf("fetching certificate secret %s failed; the certificate in the bundle stays", ref), "err", err)
				continue
			}
			fetched = true
		}
		if fetched {
			select {
			case held <- struct{}{}:
			default:
			}
		}
		if !retry.Stop() {
			select {
			case <-retry.C:
			default:
			}
		}
		if failed {
			retry.Reset(certFetchRetry)
		}
	}
}

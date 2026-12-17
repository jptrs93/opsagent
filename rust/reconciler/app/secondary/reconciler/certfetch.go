package reconciler

import (
	"context"
	"fmt"
	"log/slog"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/app/netproxy"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/acmenode"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netmapstate"
)

const certFetchRetry = 30 * time.Second

// missingCertSecrets lists the certificate secrets the node's routes serve
// and the node does not hold.
func missingCertSecrets(store *instances, inputs *runtimeinputs.RuntimeInputs, acme *acmenode.Holder, net *netmapstate.Snapshot) []apigen.ValueRef {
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
	var wanted map[string]apigen.Maybe[apigen.ValueRef]
	if net != nil && net.Ingress != nil {
		wanted = netproxy.IngressCertRefs(net.Ingress, bindings)
	} else {
		wanted = netproxy.CertRefs(store.FetchScheduledSnapshot(), bindings)
	}
	for _, ref := range wanted {
		if ref.Present {
			add(ref.Value)
		}
	}
	return missing
}

// runCertSecretFetch fetches the certificate secrets the desired state
// names. They are dependents of the projection: the node fetches the ones it
// lacks when the desired state changes, and tries a failed fetch again. Each arrival is signalled on held, and the proxy's
// bundle takes the certificate then.
func runCertSecretFetch(ctx context.Context, store *instances, inputs *runtimeinputs.RuntimeInputs, acme *acmenode.Holder, nets *netmapstate.Holder, held chan<- struct{}) {
	ctx = logu.AddTag(ctx, "CertFetch")
	acmeUpdates, unsubscribeAcme := acme.Subscribe()
	defer unsubscribeAcme()
	_, netUpdates, unsubscribeNet := nets.SnapshotAndSubscribe()
	defer unsubscribeNet()
	_, instanceUpdates, unsubscribeInstances := store.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer func() { unsubscribeInstances() }()
	retry := time.NewTimer(0)
	defer retry.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-acmeUpdates:
		case <-netUpdates:
		case _, ok := <-instanceUpdates:
			if !ok {
				unsubscribeInstances()
				_, instanceUpdates, unsubscribeInstances = store.MustFetchScheduledSnapshotAndSubscribe(nil)
			}
		case <-retry.C:
		}
		fetched, failed := false, false
		for _, ref := range missingCertSecrets(store, inputs, acme, nets.Get()) {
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

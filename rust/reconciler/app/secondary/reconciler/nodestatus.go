package reconciler

import (
	"bytes"
	"context"
	"fmt"
	"log/slog"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// reportNodeStatus reports the status of the containers capability once the
// proxy has an outcome against the last desired state. It reports nothing
// while the proxy is in progress, and nothing when the status is the one it
// last reported. The status names the version of the node's entity the
// desired state carried, so its reader knows which write of the node the
// outcome is of.
func (r *Reconciler) reportNodeStatus() {
	r.statusMu.Lock()
	defer r.statusMu.Unlock()
	if r.nodeVersion == 0 {
		return
	}
	proxy, failure, settled := r.software.outcome()
	if !settled {
		return
	}
	status := apigen.NodeReportedStatus{
		NodeVersion: r.nodeVersion,
		Failures:    apigen.ReconcileFailures{Proxy: uint32(failure)},
		Proxy:       proxy,
	}
	encoded := status.Encode()
	if bytes.Equal(encoded, r.nodeStatus) {
		return
	}
	r.nodeStatus = encoded
	if failure != 0 {
		logProxyFailure(r.ctx, failure, proxy.Value)
	}
	r.cfg.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{NodeStatus: &status}})
}

func logProxyFailure(ctx context.Context, failure proxyCause, proxy apigen.ProxyStatus) {
	if failure == proxyCrashed {
		runner := proxy.Runner.Value
		exit := "none"
		if runner.ExitCode.Present {
			exit = fmt.Sprint(runner.ExitCode.Value)
		}
		slog.ErrorContext(ctx, fmt.Sprintf("the proxy of release %s crashed exitCode=%s crashReason=%d restarts=%d", proxy.Version, exit, runner.CrashReason, runner.NumberOfRestarts))
		return
	}
	preparer := proxy.Preparer.Value
	slog.ErrorContext(ctx, fmt.Sprintf("the image of the proxy of release %s could not be prepared inputs=%v image=%v", proxy.Version, preparer.Inputs, preparer.Image.Value))
}

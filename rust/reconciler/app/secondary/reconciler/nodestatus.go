package reconciler

import (
	"bytes"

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
	proxy, failures, settled := r.software.outcome()
	if !settled {
		return
	}
	status := apigen.NodeReportedStatus{
		NodeVersion: r.nodeVersion,
		Failures:    failures,
		Proxy:       proxy,
	}
	encoded := status.Encode()
	if bytes.Equal(encoded, r.nodeStatus) {
		return
	}
	r.nodeStatus = encoded
	r.cfg.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{NodeStatus: &status}})
}

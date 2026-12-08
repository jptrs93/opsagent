package reconciler

import (
	"bytes"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
)

// reportNodeStatus reports the status of the reconciliation of the node
// once every part of it has an outcome against the last desired state: the
// agent, the proxy and the profile. It reports nothing while a part is in
// progress, and nothing when the status is the one it last reported. The
// status names the version of the node's entity the desired state carried,
// so its reader knows which write of the node the outcome is of.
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
	profile, sshFailure, sudoFailure, settled := r.profiles.outcome()
	if !settled {
		return
	}
	if sshFailure != "" {
		failures = append(failures, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROFILE_SSH, Reason: sshFailure})
	}
	if sudoFailure != "" {
		failures = append(failures, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROFILE_SUDO, Reason: sudoFailure})
	}
	status := apigen.NodeReportedStatus{
		NodeVersion:                   r.nodeVersion,
		Profile:                       profile,
		Failures:                      failures,
		Proxy:                         proxy,
		RuntimeVersions:               runtimebin.InstalledSummary(),
		NvidiaDriverVersion:           r.nvidiaDriver,
		NvidiaContainerToolkitVersion: r.nvidiaToolkit,
	}
	encoded := status.Encode()
	if bytes.Equal(encoded, r.nodeStatus) {
		return
	}
	r.nodeStatus = encoded
	r.cfg.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{NodeStatus: &status}})
}

// setNvidiaSoftware takes the versions the observer read and reports the
// status of the node when they changed.
func (r *Reconciler) setNvidiaSoftware(driver, toolkit string) {
	r.statusMu.Lock()
	changed := driver != r.nvidiaDriver || toolkit != r.nvidiaToolkit
	r.nvidiaDriver, r.nvidiaToolkit = driver, toolkit
	r.statusMu.Unlock()
	if changed {
		r.reportNodeStatus()
	}
}

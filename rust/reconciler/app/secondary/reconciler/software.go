package reconciler

import (
	"sync"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// Rust handles agent upgrades and supplies a verified local proxy binary.
type software struct {
	changed func()
	mu      sync.Mutex
	wanted  string
	proxy   apigen.Maybe[apigen.ProxyStatus]
}

func (s *software) want(version string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.wanted = version
}

// proxyStatus takes a status of the proxy's instance, of the release its
// configuration states.
func (s *software) proxyStatus(st apigen.InstanceStatus, config *apigen.DeploymentRecord) {
	if config == nil {
		return
	}
	s.mu.Lock()
	s.proxy = apigen.Some(apigen.ProxyStatus{Version: config.WorkloadVersion(), Preparer: st.Preparer, Runner: st.Runner})
	s.mu.Unlock()
	s.changed()
}

// Report only the outcome of the proxy release the worker selected.
func (s *software) outcome() (proxy apigen.Maybe[apigen.ProxyStatus], failures []apigen.ReconcileFailure, settled bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.wanted == "" {
		return s.proxy, nil, true
	}
	if !s.proxy.Present || s.proxy.Value.Version != s.wanted {
		return proxy, nil, false
	}
	p := s.proxy.Value
	switch {
	case p.Runner.Present && p.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_RUNNING:
	case p.Runner.Present && p.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_CRASHED:
		failures = append(failures, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the proxy crashed"})
	case p.Preparer.Present && (p.Preparer.Value.Inputs == apigen.InputsStatus_INPUTS_STATUS_FAILED ||
		p.Preparer.Value.Image.Present && p.Preparer.Value.Image.Value == apigen.ImageStatus_IMAGE_STATUS_FAILED):
		failures = append(failures, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the image of the proxy could not be prepared"})
	default:
		return proxy, nil, false
	}
	return s.proxy, failures, true
}

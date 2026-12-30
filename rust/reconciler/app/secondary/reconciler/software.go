package reconciler

import (
	"sync"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// The values are those of ProxyFailure in the specification. The worker
// states the first five, of the binary of the proxy.
type proxyCause uint8

const (
	proxyUnknown proxyCause = iota + 1
	proxyNotFound
	proxyDownloadFailed
	proxyHashMismatch
	proxyInstallFailed
	proxyImageFailed
	proxyCrashed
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
func (s *software) outcome() (proxy apigen.Maybe[apigen.ProxyStatus], failure proxyCause, settled bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.wanted == "" {
		return s.proxy, 0, true
	}
	if !s.proxy.Present || s.proxy.Value.Version != s.wanted {
		return proxy, 0, false
	}
	p := s.proxy.Value
	switch {
	case p.Runner.Present && p.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_RUNNING:
	case p.Runner.Present && p.Runner.Value.Status == apigen.RunningStatus_RUNNING_STATUS_CRASHED:
		failure = proxyCrashed
	case p.Preparer.Present && (p.Preparer.Value.Inputs == apigen.InputsStatus_INPUTS_STATUS_FAILED ||
		p.Preparer.Value.Image.Present && p.Preparer.Value.Image.Value == apigen.ImageStatus_IMAGE_STATUS_FAILED):
		failure = proxyImageFailed
	default:
		return proxy, 0, false
	}
	return s.proxy, failure, true
}

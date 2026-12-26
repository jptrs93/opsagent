package reconciler

import (
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

func TestProxyOutcome(t *testing.T) {
	runner := func(status apigen.RunningStatus) apigen.Maybe[apigen.RunnerStatus] {
		return apigen.Some(apigen.RunnerStatus{Status: status})
	}
	failedImage := apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_FAILED)})
	for _, tc := range []struct {
		name    string
		proxy   apigen.Maybe[apigen.ProxyStatus]
		settled bool
		failure proxyCause
	}{
		{"no status of the proxy", apigen.Maybe[apigen.ProxyStatus]{}, false, 0},
		{"the proxy of another release", apigen.Some(apigen.ProxyStatus{Version: "v1", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_RUNNING)}), false, 0},
		{"the proxy starting", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_STARTING)}), false, 0},
		{"proxy running", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_RUNNING)}), true, 0},
		{"the proxy crashed", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_CRASHED)}), true, proxyCrashed},
		{"the image failed", apigen.Some(apigen.ProxyStatus{Version: "v2", Preparer: failedImage}), true, proxyImageFailed},
		{"the inputs failed", apigen.Some(apigen.ProxyStatus{Version: "v2", Preparer: apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_FAILED})}), true, proxyImageFailed},
	} {
		t.Run(tc.name, func(t *testing.T) {
			s := &software{proxy: tc.proxy, wanted: "v2"}
			status, failure, settled := s.outcome()
			if settled != tc.settled || failure != tc.failure || settled && !status.Present {
				t.Fatalf("settled = %v with the failure %d and the proxy %+v, want settled = %v with the failure %d", settled, failure, status, tc.settled, tc.failure)
			}
		})
	}
	if _, failure, settled := (&software{}).outcome(); !settled || failure != 0 {
		t.Fatal("a node that is told no software has no outcome")
	}
	if proxyCrashed != 7 || proxyImageFailed != 6 {
		t.Fatal("the values of the failures of the proxy moved")
	}
}

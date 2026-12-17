package reconciler

import (
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

func TestProxyOutcome(t *testing.T) {
	runner := func(status apigen.RunningStatus) apigen.Maybe[apigen.RunnerStatus] {
		return apigen.Some(apigen.RunnerStatus{Status: status})
	}
	failedImage := apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_FAILED)})
	for _, tc := range []struct {
		name     string
		proxy    apigen.Maybe[apigen.ProxyStatus]
		settled  bool
		failures []apigen.ReconcilePart
	}{
		{"no status of the proxy", apigen.Maybe[apigen.ProxyStatus]{}, false, nil},
		{"the proxy of another release", apigen.Some(apigen.ProxyStatus{Version: "v1", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_RUNNING)}), false, nil},
		{"the proxy starting", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_STARTING)}), false, nil},
		{"proxy running", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_RUNNING)}), true, nil},
		{"the proxy crashed", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_CRASHED)}), true, []apigen.ReconcilePart{apigen.ReconcilePart_RECONCILE_PART_PROXY}},
		{"the image failed", apigen.Some(apigen.ProxyStatus{Version: "v2", Preparer: failedImage}), true, []apigen.ReconcilePart{apigen.ReconcilePart_RECONCILE_PART_PROXY}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			s := &software{proxy: tc.proxy, wanted: "v2"}
			status, failures, settled := s.outcome()
			var parts []apigen.ReconcilePart
			for _, f := range failures {
				parts = append(parts, f.Part)
			}
			if settled != tc.settled || !slices.Equal(parts, tc.failures) || settled && !status.Present {
				t.Fatalf("settled = %v with the failures %v and the proxy %+v, want settled = %v with the failures %v", settled, parts, status, tc.settled, tc.failures)
			}
		})
	}
	if _, failures, settled := (&software{}).outcome(); !settled || len(failures) != 0 {
		t.Fatal("a node that is told no software has no outcome")
	}
}

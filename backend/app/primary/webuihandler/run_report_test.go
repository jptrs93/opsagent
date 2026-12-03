package webuihandler

import (
	"context"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/instances"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestRunReportCarriesTheCrashReasonOfARunTheAgentEnded(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	spec := remoteDeploymentSpec("nginx", hostNetworking())
	spec.Workload.Value.Container.Version = "1.25"
	created := createTestDeployment(store, "primary", 1, "web", &spec)
	inst := statetest.CreateInstance(store, created.Deployment.ID, created.Version(), created.Deployment.PlacementNodeID(), 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	started := time.Now().Add(-time.Minute)
	write := func(restarts uint32, status apigen.RunningStatus, exitCode apigen.Maybe[int32], reason apigen.CrashReason) {
		instances.WriteStatus(store, inst.ID, func(s *apigen.InstanceStatus) bool {
			s.BumpUpdatedAt()
			runner := apigen.RunnerStatus{
				Status:           status,
				NumberOfRestarts: restarts,
				LastRestartAt:    apigen.Some(started),
				ExitCode:         exitCode,
				CrashReason:      reason,
			}
			if status == apigen.RunningStatus_RUNNING_STATUS_RUNNING {
				runner.RunningPid = apigen.Some(uint32(42))
			}
			s.Runner = apigen.Some(runner)
			return true
		})
	}
	none := apigen.CrashReason_CRASH_REASON_UNSPECIFIED
	write(0, apigen.RunningStatus_RUNNING_STATUS_RUNNING, apigen.Maybe[int32]{}, none)
	write(0, apigen.RunningStatus_RUNNING_STATUS_CRASHED, apigen.Some(int32(143)), apigen.CrashReason_CRASH_REASON_NETWORK_RECOVERY_FAILED)
	write(1, apigen.RunningStatus_RUNNING_STATUS_RUNNING, apigen.Maybe[int32]{}, none)
	write(1, apigen.RunningStatus_RUNNING_STATUS_CRASHED, apigen.Some(int32(1)), none)
	write(1, apigen.RunningStatus_RUNNING_STATUS_CRASHED, apigen.Some(int32(1)), apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT)
	write(2, apigen.RunningStatus_RUNNING_STATUS_RUNNING, apigen.Maybe[int32]{}, none)
	write(2, apigen.RunningStatus_RUNNING_STATUS_CRASHED, apigen.Some(int32(2)), none)

	h := &Handler{SystemConfig: testConfigService(t, store), Store: store, Queries: store.Queries(), NodeID: created.Deployment.PlacementNodeID()}
	for _, tc := range []struct {
		run      int32
		exitCode int32
		reason   apigen.CrashReason
	}{
		{1, 143, apigen.CrashReason_CRASH_REASON_NETWORK_RECOVERY_FAILED},
		{2, 1, apigen.CrashReason_CRASH_REASON_READINESS_TIMED_OUT},
		{3, 2, none},
	} {
		report, err := h.PostV1DeploymentsRunReport(apigen.Context{}, &apigen.DeploymentRunReportRequest{InstanceID: inst.ID, Run: tc.run})
		if err != nil {
			t.Fatalf("run %d: PostV1DeploymentsRunReport = %v", tc.run, err)
		}
		if report.Status != apigen.RunningStatus_RUNNING_STATUS_CRASHED {
			t.Fatalf("run %d: status = %v, want CRASHED", tc.run, report.Status)
		}
		if !report.ExitCode.Present || report.ExitCode.Value != tc.exitCode {
			t.Fatalf("run %d: exit code = %+v, want %d", tc.run, report.ExitCode, tc.exitCode)
		}
		if report.CrashReason != tc.reason {
			t.Fatalf("run %d: crash reason = %v, want %v", tc.run, report.CrashReason, tc.reason)
		}
	}
}

func TestAViewerReceivesTheCrashReasonWithTheReport(t *testing.T) {
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	spec := remoteDeploymentSpec("nginx", hostNetworking())
	spec.Workload.Value.Container.Version = "1.25"
	created := createTestDeployment(store, "primary", 1, "web", &spec)
	inst := statetest.CreateInstance(store, created.Deployment.ID, created.Version(), created.Deployment.PlacementNodeID(), 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	h := &Handler{SystemConfig: testConfigService(t, store), Store: store, Queries: store.Queries(), NodeID: created.Deployment.PlacementNodeID()}
	stream := followAs(t, h, apigen.Context{Ctx: context.Background()})
	const reason = apigen.CrashReason_CRASH_REASON_START_FAILED
	instances.WriteStatus(store, inst.ID, func(s *apigen.InstanceStatus) bool {
		s.BumpUpdatedAt()
		s.Runner = apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_CRASHED, NumberOfRestarts: 1, CrashReason: reason})
		return true
	})
	msgs := stream.drain()
	if len(msgs) != 1 {
		t.Fatalf("the report was sent as %d messages", len(msgs))
	}
	sent := foldMsg(msgs[0], apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS)[inst.ID]
	if sent == nil || sent.Value.InstanceStatus.Runner.Value.CrashReason != reason {
		t.Fatalf("the frame of the report states %+v, want the crash reason", sent)
	}
	opening := visibleOpening(t, h, apigen.Context{Ctx: context.Background()})[apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS][inst.ID]
	if opening == nil || opening.Value.InstanceStatus.Runner.Value.CrashReason != reason {
		t.Fatalf("a snapshot states %+v, want the crash reason", opening)
	}
	stream.assertCurrent("after the report")
}

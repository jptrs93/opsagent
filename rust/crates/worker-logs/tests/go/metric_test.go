package metricstore

import (
	"context"
	"github.com/jptrs93/opsagent/backend/apigen"
	"os"
	"testing"
	"time"
)

func TestWorkerFiles(t *testing.T) {
	dir := os.Getenv("WORKER_FIXTURE") + "-metrics"
	ctx := context.Background()
	now := time.Date(2026, 6, 16, 1, 0, 0, 0, time.UTC)
	t0 := now.Add(-11 * time.Hour).UnixMilli()
	runs := []*apigen.MetricsSample{}
	nodes := []*apigen.NodeMetricsSample{}
	for i := int64(0); i < 2; i++ {
		runs = append(runs, &apigen.MetricsSample{Time: t0 + i*10000, DeploymentID: 42, InstanceID: 8, NodeID: 7, CpuUsageUsec: apigen.Some(i * 10), PsiCpuFullAvg10: apigen.Some(2.5)})
		nodes = append(nodes, &apigen.NodeMetricsSample{Time: t0 + i*10000, NodeID: 7, CpuUsageUsec: apigen.Some(i * 10), ExtraFilesystems: map[string]apigen.FilesystemUsage{"/vol": {TotalBytes: 512}}})
	}
	if os.Getenv("CHECK") == "" {
		w := newWALWriter(runTable, dir)
		n := newWALWriter(nodeTable, NodeDir(dir))
		for _, err := range []error{w.append(runs), w.close(), n.append(nodes), n.close(), Compact(ctx, dir, 7, now), compact(ctx, nodeTable, NodeDir(dir), 7, now)} {
			if err != nil {
				t.Fatal(err)
			}
		}
		runs[0].Time, nodes[0].Time = now.UnixMilli(), now.UnixMilli()
		w, n = newWALWriter(runTable, dir), newWALWriter(nodeTable, NodeDir(dir))
		for _, err := range []error{w.append(runs[:1]), w.close(), n.append(nodes[:1]), n.close()} {
			if err != nil {
				t.Fatal(err)
			}
		}
		return
	}
	r, err := Collect(ctx, dir, 7, Query{DeploymentID: 42})
	if err != nil || len(r) != 5 || r[2].CpuUsageUsec.Value != 20 || r[4].CpuUsageUsec.Value != 30 {
		t.Fatal("run query", len(r), err)
	}
	count := 0
	err = scan(ctx, nodeTable, NodeDir(dir), 7, scanSpec[apigen.NodeMetricsSample]{}, func(s *apigen.NodeMetricsSample) bool {
		if s.ExtraFilesystems["/vol"].TotalBytes != 512 {
			t.Fatal("filesystem")
		}
		count++
		return true
	})
	if err != nil || count != 5 {
		t.Fatal("node query", count, err)
	}
}

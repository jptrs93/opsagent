package logmanager

import (
	"context"
	"encoding/json"
	"fmt"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/logdb"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestWorkerFiles(t *testing.T) {
	data := os.Getenv("WORKER_FIXTURE")
	ainit.StaticConfig.LogArchiveDir = data + "-log-archive"
	ainit.StaticConfig.LogWALDir = data + "-run-logs"
	dir := walDeploymentDir(testDeploymentID)
	for _, p := range []string{data, dir, ainit.StaticConfig.LogArchiveDir} {
		if err := os.MkdirAll(p, 0750); err != nil {
			t.Fatal(err)
		}
	}
	db := logdb.Open(logDBPath())
	defer db.Close()
	c := NewLogStreamCollector(testDeploymentID, db)
	streamTiming(t, time.Millisecond, time.Millisecond, time.Millisecond)
	if os.Getenv("CHECK") == "" {
		writeBucket(t, dir, "20260615_1400", record(t, "2026-06-15T14:00:01.123456789Z", 1, 2, 0, `{"msg":"a","count":42,"ok":true,"n":2.5}`), record(t, "2026-06-15T14:00:02Z", 1, 2, 1, "b"))
		if err := c.RunCollectorOnce(deadProducer()); err != nil {
			t.Fatal(err)
		}
		line := map[string]any{"msg": "c", "count": 43, "ok": false, "n": 3.5, "z": 99}
		for i := 0; i < 400; i++ {
			line[fmt.Sprintf("x%d", i)] = i
		}
		raw, err := json.Marshal(line)
		if err != nil {
			t.Fatal(err)
		}
		writeBucket(t, dir, "20260615_1430", record(t, "2026-06-15T14:30:01Z", 1, 2, 0, string(raw)))
		return
	}
	var fixture struct {
		Seq, Size int64
		Keys      []struct {
			Key                   string
			Kind, Placement, Rows int64
		}
	}
	dataBytes, err := os.ReadFile(filepath.Join(data, "rust.json"))
	if err != nil {
		t.Fatal(err)
	}
	if err = json.Unmarshal(dataBytes, &fixture); err != nil {
		t.Fatal(err)
	}
	ts := mustTime(t, "2026-06-15T14:30:01Z").UnixNano()
	out := archiveOutput{node: 7, seq: fixture.Seq, size: fixture.Size, minTime: ts, maxTime: ts, count: 1}
	for _, k := range fixture.Keys {
		out.keys = append(out.keys, logdb.InsertLogFileKeyParams{Key: k.Key, Type: k.Kind, Placement: k.Placement, RowCount: k.Rows})
	}
	if err := insertArchiveOutput(context.Background(), db, testDeploymentID, int32(ts/86400e9), 1, &out); err != nil {
		t.Fatal(err)
	}
	m := maintenanceEnv(t, &Manager{db: db, collectors: map[int32]*LogStreamCollector{testDeploymentID: c}})
	check := func() {
		r := queryMsgsAll(t, m)
		if r.Stats.Value.MatchedRows != 3 {
			t.Fatal(r.Stats.Value.MatchedRows)
		}
		if queryMsgsAll(t, m, apigen.LogFilter{Field: "count", Op: "gte", Value: "42"}).Stats.Value.MatchedRows != 2 {
			t.Fatal("typed field")
		}
		if queryMsgsAll(t, m, apigen.LogFilter{Field: "z", Op: "eq", Value: "99"}).Stats.Value.MatchedRows != 1 {
			t.Fatal("spill field")
		}
	}
	check()
	if !step(t, m) || len(listFiles(t, db)) != 1 {
		t.Fatal("no rollup")
	}
	check()
}

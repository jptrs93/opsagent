package apigen

import (
	"slices"
	"testing"
)

func TestValueLawsOfTheChunks(t *testing.T) {
	hash := make([]byte, 32)
	held := ChunkLocation{Local: true}
	logChunk := func(change func(*LogChunk)) *CoreEntity {
		k := &LogChunk{DeploymentID: 7, Level: 2, MinTime: 1, MaxTime: 2, RowCount: 10, SizeBytes: 1000, Sha256: hash, Location: held}
		change(k)
		return entity(CoreEntityValueOneof{LogChunk: k})
	}
	depChunk := func(change func(*DeploymentMetricsChunk)) *CoreEntity {
		k := &DeploymentMetricsChunk{DeploymentID: 7, Seq: 1, MinTime: 1, MaxTime: 2, RowCount: 10, SizeBytes: 1000, Sha256: hash, Location: held}
		change(k)
		return entity(CoreEntityValueOneof{DeploymentMetricsChunk: k})
	}
	nodeChunk := func(change func(*NodeMetricsChunk)) *CoreEntity {
		k := &NodeMetricsChunk{Seq: 1, MinTime: 1, MaxTime: 2, RowCount: 10, SizeBytes: 1000, Sha256: hash, Location: held}
		change(k)
		return entity(CoreEntityValueOneof{NodeMetricsChunk: k})
	}
	cases := []struct {
		name      string
		entity    *CoreEntity
		want      []string
		notOfType int
	}{
		{"a log chunk", logChunk(func(*LogChunk) {}), nil, 0},
		{"a log chunk at each limit", logChunk(func(k *LogChunk) { k.DeploymentID, k.RowCount, k.SizeBytes = 1<<31-1, 1<<40, 1<<40 }), nil, 0},
		{"a log chunk above one tebibyte", logChunk(func(k *LogChunk) { k.SizeBytes = 1<<40 + 1 }), []string{"reported.value.ChunkBytes@S1.1"}, 0},
		{"a log chunk of 2^63 bytes", logChunk(func(k *LogChunk) { k.SizeBytes = 1 << 63 }), []string{"reported.value.ChunkBytes@S1.1"}, 0},
		{"a log chunk of 2^63 rows", logChunk(func(k *LogChunk) { k.RowCount = 1 << 63 }), []string{"reported.value.ChunkRows@S2.1"}, 0},
		{"a log chunk of a deployment id above 31 bits", logChunk(func(k *LogChunk) { k.DeploymentID = 1 << 31 }), []string{"reported.value.LogChunk@R24.4"}, 0},
		{"a log chunk of level 3", logChunk(func(k *LogChunk) { k.Level = 3 }), []string{"reported.value.LogChunk@R24.2"}, 0},
		{"a log chunk that ends before it starts", logChunk(func(k *LogChunk) { k.MinTime = 3 }), []string{"reported.value.LogChunk@R24.1"}, 0},
		{"a log chunk with a short hash", logChunk(func(k *LogChunk) { k.Sha256 = []byte{1} }), nil, 1},
		{"a log chunk held nowhere", logChunk(func(k *LogChunk) { k.Location = ChunkLocation{} }), []string{"reported.value.ChunkLocation@C1.1"}, 0},
		{"a deployment metrics chunk", depChunk(func(*DeploymentMetricsChunk) {}), nil, 0},
		{"a deployment metrics chunk of 2^63 bytes, 2^63 rows and a deployment id above 31 bits", depChunk(func(k *DeploymentMetricsChunk) { k.DeploymentID, k.RowCount, k.SizeBytes = 1<<63, 1<<63, 1<<63 }),
			[]string{"reported.value.ChunkBytes@S1.1", "reported.value.ChunkRows@S2.1", "reported.value.DeploymentMetricsChunk@R25.3"}, 0},
		{"a deployment metrics chunk with no number", depChunk(func(k *DeploymentMetricsChunk) { k.Seq = 0 }), []string{"core.value.PositiveU32@S2.1"}, 0},
		{"a deployment metrics chunk that ends before it starts", depChunk(func(k *DeploymentMetricsChunk) { k.MinTime = 3 }), []string{"reported.value.DeploymentMetricsChunk@R25.1"}, 0},
		{"a node metrics chunk", nodeChunk(func(*NodeMetricsChunk) {}), nil, 0},
		{"a node metrics chunk of 2^63 bytes and 2^63 rows", nodeChunk(func(k *NodeMetricsChunk) { k.RowCount, k.SizeBytes = 1<<63, 1<<63 }),
			[]string{"reported.value.ChunkBytes@S1.1", "reported.value.ChunkRows@S2.1"}, 0},
		{"a node metrics chunk that ends before it starts", nodeChunk(func(k *NodeMetricsChunk) { k.MinTime = 3 }), []string{"reported.value.NodeMetricsChunk@R26.1"}, 0},
		{"a node metrics chunk with a short hash", nodeChunk(func(k *NodeMetricsChunk) { k.Sha256 = nil }), nil, 1},
	}
	for _, tc := range cases {
		check := tc.entity.CheckValue()
		if got := lawsOf(check.Laws); !slices.Equal(got, tc.want) || len(check.NotOfType) != tc.notOfType {
			t.Errorf("%s: laws %v and %d places not of their type, want %v and %d", tc.name, got, len(check.NotOfType), tc.want, tc.notOfType)
		}
	}
}

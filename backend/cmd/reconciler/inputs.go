package main

import (
	"context"
	"encoding/json"
	"fmt"
	"maps"
	"path/filepath"
	"slices"
	"sync"

	"github.com/jptrs93/opsagent/backend/app/secondary/core/localinputs"
	"github.com/jptrs93/opsagent/backend/lib/machinekey"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

// The reconciler already knows when a pin is no longer in use. Keep that
// retention policy and sealing logic, with the Rust worker storing only
// ciphertext. Restore the rows before the first snapshot can start a workload.
type inputs struct {
	mu     sync.Mutex
	rows   map[[3]int64]state.LocalRuntimeInput
	bridge *bridge
}

func (b *bridge) inputs(ctx context.Context, dir string, dec *json.Decoder) (*localinputs.Store, error) {
	var first frame
	if err := dec.Decode(&first); err != nil {
		return nil, err
	}
	if first.Kind != "inputs" {
		return nil, fmt.Errorf("expected worker inputs, received %q", first.Kind)
	}
	var rows []state.LocalRuntimeInput
	if err := json.Unmarshal(first.Data, &rows); err != nil {
		return nil, err
	}
	db := &inputs{bridge: b, rows: make(map[[3]int64]state.LocalRuntimeInput, len(rows))}
	for _, r := range rows {
		db.rows[[3]int64{r.Kind, r.RefID, r.RefVersion}] = r
	}
	return localinputs.Open(ctx, db, &machinekey.File{Path: filepath.Join(dir, "member", "inputs.key")})
}

func (i *inputs) ListLocalRuntimeInputs() []state.LocalRuntimeInput {
	i.mu.Lock()
	defer i.mu.Unlock()
	return slices.Collect(maps.Values(i.rows))
}

func (i *inputs) UpsertLocalRuntimeInput(r state.LocalRuntimeInput) {
	i.mu.Lock()
	defer i.mu.Unlock()
	i.rows[[3]int64{r.Kind, r.RefID, r.RefVersion}] = r
	i.bridge.push("input", r)
}

func (i *inputs) DeleteLocalRuntimeInput(kind, id, version int64) {
	i.mu.Lock()
	defer i.mu.Unlock()
	key := [3]int64{kind, id, version}
	delete(i.rows, key)
	i.bridge.push("drop_input", key)
}

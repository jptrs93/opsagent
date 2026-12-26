package main

import (
	"context"
	"encoding/json"
	"fmt"
	"maps"
	"slices"
	"sync"

	"github.com/jptrs93/opsagent/rust/reconciler/app/secondary/core/localinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/machinekey"
	"golang.zx2c4.com/wireguard/wgctrl/wgtypes"
)

type nodeKeys struct {
	WireGuard wgtypes.Key
	Inputs    []byte
}

func readKeys(dec *json.Decoder) (nodeKeys, error) {
	var first frame
	if err := dec.Decode(&first); err != nil {
		return nodeKeys{}, err
	}
	if first.Kind != "keys" {
		return nodeKeys{}, fmt.Errorf("expected worker keys, received %q", first.Kind)
	}
	var data struct {
		WireGuard []byte `json:"wireguard"`
		Inputs    []byte `json:"inputs"`
	}
	if err := json.Unmarshal(first.Data, &data); err != nil {
		return nodeKeys{}, err
	}
	wireguard, err := wgtypes.NewKey(data.WireGuard)
	if err != nil {
		return nodeKeys{}, err
	}
	if len(data.Inputs) != machinekey.KeyLen {
		return nodeKeys{}, fmt.Errorf("the key of the runtime inputs is %d bytes, want %d", len(data.Inputs), machinekey.KeyLen)
	}
	return nodeKeys{WireGuard: wireguard, Inputs: data.Inputs}, nil
}

// The reconciler already knows when a pin is no longer in use. Keep that
// retention policy and sealing logic, with the Rust worker storing only
// ciphertext. Restore the rows before the first snapshot can start a workload.
type inputs struct {
	mu     sync.Mutex
	rows   map[[3]int64]localinputs.Row
	bridge *bridge
}

func (b *bridge) inputs(ctx context.Context, key []byte, dec *json.Decoder) (*localinputs.Store, error) {
	var first frame
	if err := dec.Decode(&first); err != nil {
		return nil, err
	}
	if first.Kind != "inputs" {
		return nil, fmt.Errorf("expected worker inputs, received %q", first.Kind)
	}
	var rows []localinputs.Row
	if err := json.Unmarshal(first.Data, &rows); err != nil {
		return nil, err
	}
	db := &inputs{bridge: b, rows: make(map[[3]int64]localinputs.Row, len(rows))}
	for _, r := range rows {
		db.rows[[3]int64{r.Kind, r.RefID, r.RefVersion}] = r
	}
	return localinputs.Open(ctx, db, key), nil
}

func (i *inputs) ListLocalRuntimeInputs() []localinputs.Row {
	i.mu.Lock()
	defer i.mu.Unlock()
	return slices.Collect(maps.Values(i.rows))
}

func (i *inputs) UpsertLocalRuntimeInput(r localinputs.Row) {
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

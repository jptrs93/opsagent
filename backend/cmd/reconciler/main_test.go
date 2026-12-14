package main

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
)

func TestRustProjection(t *testing.T) {
	input, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	d, api, err := desired(input)
	if err != nil {
		t.Fatal(err)
	}
	if !d.Snapshot || d.NodeID != 2 || d.NodeVersion != 2 || d.BlockSeq != 19 || api.Host != "example.org" || len(d.Instances) != 2 {
		t.Fatalf("wrong node snapshot: %+v, %+v", d, api)
	}
	net := d.Net.Value
	if net.LocalWgPort != 51820 || len(net.Publish) != 1 || net.Publish[0].Port != 443 || len(net.Routes) != 1 || net.Routes[0].NodeID != 1 || len(net.Peers) != 1 || net.Peers[0].NodeID != 1 || len(net.Services) != 1 || net.Services[0].Name != "cache" {
		t.Fatalf("incomplete network: %+v", net)
	}
	item := d.Instances[0]
	if item.Instance.ID != 9 || item.Config.Version() != 5 || item.Config.WorkloadVersion() != "3.21" || item.Config.Deployment.Spec.ServiceAccount.Value != 77 {
		t.Fatalf("lost pinned deployment: %+v", item)
	}
	ref := item.Config.Deployment.Spec.Workload.Value.Container.Runtime.EnvVars["TOKEN"].Value.Secret.Secret
	if ref.SecretID != 25 || ref.Version != 3 {
		t.Fatalf("lost secret pin: %+v", ref)
	}
	if d.Instances[1].Instance.ID != nodesoftware.NetproxyInstanceID || d.Instances[1].Config.WorkloadVersion() != "v1.0.0" {
		t.Fatalf("wrong proxy release: %+v", d.Instances[1])
	}
}

func TestConcurrentProviderReplies(t *testing.T) {
	r, w := io.Pipe()
	defer r.Close()
	defer w.Close()
	b := bridge{out: json.NewEncoder(w), pending: make(map[uint64]chan frame)}
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	results := make(chan error, 2)
	for _, kind := range []string{"secrets", "plain_values"} {
		go func() {
			refs := []apigen.ValueRef{{ID: 25, Version: 3}}
			values, err := b.values(ctx, kind, refs)
			if err == nil && values[refs[0]] != kind {
				t.Errorf("wrong reply to %s: %v", kind, values)
			}
			results <- err
		}()
	}
	dec := json.NewDecoder(r)
	var calls [2]frame
	for i := range calls {
		if err := dec.Decode(&calls[i]); err != nil {
			t.Fatal(err)
		}
	}
	for i := len(calls) - 1; i >= 0; i-- {
		f := calls[i]
		reply, err := json.Marshal([]struct {
			ID      uint64
			Version uint32
			Value   []byte
		}{{25, 3, []byte(f.Kind)}})
		if err != nil {
			t.Fatal(err)
		}
		b.consume(frame{ID: f.ID, Kind: "reply", Data: reply})
	}
	for range calls {
		if err := <-results; err != nil {
			t.Fatal(err)
		}
	}
}

func TestSealedInputsSurviveOfflineBootAndRetention(t *testing.T) {
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, "member"), 0700); err != nil {
		t.Fatal(err)
	}
	var out bytes.Buffer
	b := bridge{out: json.NewEncoder(&out)}
	seed := func(items string) *json.Decoder {
		return json.NewDecoder(strings.NewReader(`{"kind":"inputs","data":[` + items + `]}`))
	}
	cache, err := b.inputs(t.Context(), dir, seed(""))
	if err != nil {
		t.Fatal(err)
	}
	ref := apigen.ValueRef{ID: 25, Version: 3}
	if err := cache.StoreRuntimeInputs(map[apigen.ValueRef]string{ref: "fixture-private-value"}, nil); err != nil {
		t.Fatal(err)
	}
	var row frame
	if err := json.NewDecoder(&out).Decode(&row); err != nil {
		t.Fatal(err)
	}
	if row.Kind != "input" || bytes.Contains(row.Data, []byte("fixture-private-value")) {
		t.Fatal("unexpected plaintext or missing encrypted row")
	}
	cache, err = b.inputs(t.Context(), dir, seed(string(row.Data)))
	if err != nil {
		t.Fatal(err)
	}
	secrets, _, err := cache.LoadRuntimeInputs()
	if err != nil || secrets[ref] != "fixture-private-value" {
		t.Fatalf("lost sealed input after boot: %v", err)
	}
	if count, err := cache.RetainRuntimeInputs(nil, nil); err != nil || count != 1 {
		t.Fatalf("expected one removal: %d, %v", count, err)
	}
	var removal frame
	if err := json.NewDecoder(&out).Decode(&removal); err != nil {
		t.Fatal(err)
	}
	if removal.Kind != "drop_input" || string(removal.Data) != "[1,25,3]" {
		t.Fatal("missing cache removal")
	}
}

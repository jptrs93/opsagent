package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/app/secondary/core/localinputs"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodesoftware"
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
	if net.LocalWgPort != 51820 || len(net.Publish) != 2 || net.Publish[0].Port != 80 || net.Publish[1].Port != 443 || len(net.Routes) != 2 || net.Routes[0].NodeID != 1 || net.Routes[1].NodeID != 1 || len(net.Peers) != 1 || net.Peers[0].NodeID != 1 || len(net.Services) != 1 || net.Services[0].Name != "cache" {
		t.Fatalf("incomplete network: %+v", net)
	}
	if len(d.Ingress) != 1 || d.Ingress[0].DeploymentID != 13 || len(d.Ingress[0].Routes) != 2 {
		t.Fatalf("missing independent ingress: %+v", d.Ingress)
	}
	first, second := d.Ingress[0].Routes[0], d.Ingress[0].Routes[1]
	root, apiPath := first.Config.Value.Https, second.Config.Value.Https
	if first.Hostname != "cache.example.org" || root.ContainerPort != 8080 || root.PathPrefix != "/" ||
		second.Hostname != first.Hostname || apiPath.ContainerPort != 9090 || apiPath.PathPrefix != "/api" ||
		!apiPath.StripPrefix || apiPath.MaxRequestBodyBytes.Value != 2048 || apiPath.FlushIntervalMs.Value != 15 ||
		apiPath.BackendProtocol != apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1 {
		t.Fatalf("lost HTTPS configuration: %+v, %+v", root, apiPath)
	}
	for _, route := range d.Ingress[0].Routes {
		cert := route.Config.Value.Https.CertSource.Value.Value.Secret.Secret
		if cert.SecretID != 27 || cert.Version != 2 {
			t.Fatalf("lost publication certificate: %+v", cert)
		}
	}
	item := d.Instances[0]
	if item.Instance.ID != 9 || item.Config.Version() != 5 || item.Config.WorkloadVersion() != "sha256:abababababababababababababababababababababababababababababababab" || item.Config.Deployment.Spec.ServiceAccount.Value != (apigen.ServiceAccountRef{Kind: "cluster", ID: 77}) {
		t.Fatalf("lost pinned deployment: %+v", item)
	}
	ref := item.Config.Deployment.Spec.Workload.Value.Container.Runtime.EnvVars["TOKEN"].Value.Secret.Secret
	if ref.SecretID != 25 || ref.Version != 3 {
		t.Fatalf("lost secret pin: %+v", ref)
	}
	if d.Instances[1].Instance.ID != nodesoftware.NetproxyInstanceID || d.Instances[1].Config.WorkloadVersion() != "v1.0.0" {
		t.Fatalf("wrong proxy release: %+v", d.Instances[1])
	}
	if len(d.Proxy.Sha256) != 32 || d.Proxy.Binary != "/var/lib/opendeploy/proxy/v1.0.0" {
		t.Fatalf("lost the hash or the binary of the proxy: %+v", d.Proxy)
	}
}

func TestSnapshotRejectsAmbiguousServiceAccounts(t *testing.T) {
	input, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	for _, change := range [][2]string{{`"kind": "cluster"`, `"kind": "unknown"`}, {`"id": 77`, `"id": 0`}} {
		modified := bytes.Replace(input, []byte(change[0]), []byte(change[1]), 1)
		if _, _, err := desired(modified); err == nil {
			t.Fatalf("accepted %s", change[1])
		}
	}
}

func TestWireGuardKeyCrossesThePipeAsBase64(t *testing.T) {
	input, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	d, _, err := desired(input)
	if err != nil {
		t.Fatal(err)
	}
	var one apigen.WgPublicKey
	for i := range one {
		one[i] = 1
	}
	if peers := d.Net.Value.Peers; len(peers) != 1 || peers[0].WgPublicKey != one {
		t.Fatalf("wrong peer key: %+v", peers)
	}
	stated, err := json.Marshal(apigen.NodeFacts{WgPublicKey: one})
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(stated), `"wg_public_key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="`) {
		t.Fatalf("facts state the key as %s", stated)
	}
	leaf, err := apigen.DecodeProjectionPeer((&apigen.ProjectionPeer{NodeID: 1, WgPublicKey: one, WgListenPort: 51820}).Encode())
	if err != nil || leaf.WgPublicKey != one {
		t.Fatalf("peer leaf lost the key: %+v, %v", leaf, err)
	}
	for _, refused := range []string{`"AQEB"`, `"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEB"`, `"not base64"`, `""`} {
		var key apigen.WgPublicKey
		if err := json.Unmarshal([]byte(refused), &key); err == nil {
			t.Fatalf("accepted the key %s", refused)
		}
	}
}

func TestPeerOfAnotherUnderlayFamilyIsLeftOutWithItsRoutes(t *testing.T) {
	input, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	input = bytes.Replace(input, []byte(`"10.0.0.1"`), []byte(`"fd00::1"`), -1)
	d, _, err := desired(input)
	if err != nil {
		t.Fatal(err)
	}
	net := d.Net.Value
	if len(d.Unreachable) != 1 || d.Unreachable[0] != 1 || len(net.Peers) != 0 || len(net.Routes) != 0 {
		t.Fatalf("kept the peer of another family: %+v, %+v", d.Unreachable, net)
	}
	if len(net.Publish) != 2 || len(net.Services) != 1 || len(d.Instances) != 2 {
		t.Fatalf("lost the rest of the network: %+v", net)
	}
}

func TestPeersOfOneWireGuardKeyAndOfTheKeyOfThisNodeAreRead(t *testing.T) {
	input, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	var in map[string]any
	if err := json.Unmarshal(input, &in); err != nil {
		t.Fatal(err)
	}
	own := "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI="
	shared := "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="
	for node, key := range map[int]string{3: shared, 4: own} {
		in["network"] = append(in["network"].([]any),
			map[string]any{"path": []int{4, 4, 1, node}, "peer": map[string]any{
				"node_id": node, "underlay_address": fmt.Sprintf("10.0.0.%d", node), "wg_listen_port": 51820, "wg_public_key": key,
			}},
			map[string]any{"path": []int{5, 1, 13 + node, 5, 0, node}, "route": map[string]any{"hosting_node_id": node, "ordinal": 0, "serving": true}},
		)
	}
	input, err = json.Marshal(in)
	if err != nil {
		t.Fatal(err)
	}
	d, _, err := desired(input)
	if err != nil {
		t.Fatal(err)
	}
	net := d.Net.Value
	if len(net.Peers) != 3 || len(net.Routes) != 4 || len(d.Unreachable) != 0 {
		t.Fatalf("left out a peer or a route: %+v", net)
	}
	var keys []string
	for _, peer := range net.Peers {
		text, _ := peer.WgPublicKey.MarshalText()
		keys = append(keys, string(text))
	}
	if !slices.Equal(keys, []string{shared, shared, own}) {
		t.Fatalf("wrong peer keys: %v", keys)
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

func TestAWriteOnAnAttemptAnswersARefusalAsStaleAlone(t *testing.T) {
	r, w := io.Pipe()
	defer r.Close()
	defer w.Close()
	b := bridge{out: json.NewEncoder(w), pending: make(map[uint64]chan frame)}
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	dec := json.NewDecoder(r)
	for _, tc := range []struct {
		reply frame
		stale bool
		fails bool
	}{
		{frame{Data: json.RawMessage(`{}`)}, false, false},
		{frame{Data: json.RawMessage(`{"stale":true}`)}, true, false},
		{frame{Error: "the primary refused the write"}, false, true},
	} {
		go func() {
			var call frame
			if err := dec.Decode(&call); err != nil || call.Kind != "acme" {
				t.Errorf("the write crossed the pipe as %+v (%v)", call, err)
			}
			tc.reply.ID, tc.reply.Kind = call.ID, "reply"
			b.consume(tc.reply)
		}()
		refused, err := b.Write(ctx, &apigen.WriteRequest{Mutations: []apigen.Mutation{{}}})
		stale := refused != nil && refused.Rejection.Value.Stale != nil
		if (err != nil) != tc.fails || stale != tc.stale || refused != nil && !stale {
			t.Fatalf("the reply %s%s is answered as %+v (%v), want stale = %v and an error = %v", tc.reply.Data, tc.reply.Error, refused, err, tc.stale, tc.fails)
		}
	}
}

func TestSealedInputsSurviveOfflineBootAndRetention(t *testing.T) {
	var out bytes.Buffer
	b := bridge{out: json.NewEncoder(&out)}
	wireguard, inputs := bytes.Repeat([]byte{7}, 32), bytes.Repeat([]byte{9}, 32)
	keysFrame := func(wireguard, inputs []byte) string {
		data, err := json.Marshal(map[string][]byte{"wireguard": wireguard, "inputs": inputs})
		if err != nil {
			t.Fatal(err)
		}
		return `{"kind":"keys","data":` + string(data) + `}`
	}
	boot := func(items string) *localinputs.Store {
		dec := json.NewDecoder(strings.NewReader(keysFrame(wireguard, inputs) + "\n" + `{"kind":"inputs","data":[` + items + `]}`))
		keys, err := readKeys(dec)
		if err != nil {
			t.Fatal(err)
		}
		if !bytes.Equal(keys.WireGuard[:], wireguard) || !bytes.Equal(keys.Inputs, inputs) {
			t.Fatal("the keys of the worker did not arrive as it sent them")
		}
		cache, err := b.inputs(t.Context(), keys.Inputs, dec)
		if err != nil {
			t.Fatal(err)
		}
		return cache
	}
	for _, refused := range []string{
		`{"kind":"inputs","data":[]}`,
		keysFrame(wireguard[:31], inputs),
		keysFrame(wireguard, inputs[:31]),
		keysFrame(wireguard, nil),
	} {
		if _, err := readKeys(json.NewDecoder(strings.NewReader(refused))); err == nil {
			t.Fatalf("a first frame that is not the keys of the worker was read: %d bytes", len(refused))
		}
	}
	cache := boot("")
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
	cache = boot(string(row.Data))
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

func TestStandaloneTLSAndSingleDeploymentConstraint(t *testing.T) {
	var held nodeIngress
	if err := json.Unmarshal([]byte(`{"version":2,"ingress":{"id":8,"hostname":"db.test","config":{"tls_passthrough":{
        "host_port":8443,"target":{"deployment_id":27,"container_port":5432}
    }}}}`), &held); err != nil {
		t.Fatal(err)
	}
	group, err := held.publication()
	if err != nil || group.DeploymentID != 27 || len(group.Routes) != 1 {
		t.Fatalf("TLS publication: %+v, %v", group, err)
	}
	tls := group.Routes[0].Config.Value.TlsPassthrough
	if tls.HostPort.Value != 8443 || tls.ContainerPort != 5432 {
		t.Fatalf("lost passthrough ports: %+v", tls)
	}

	var mixed nodeIngress
	if err := json.Unmarshal([]byte(`{"version":3,"ingress":{"id":8,"hostname":"db.test","config":{"https":{"routes":[
        {"target":{"deployment_id":27,"container_port":9001}},
        {"target":{"deployment_id":28,"container_port":9002}}
    ]}}}}`), &mixed); err != nil {
		t.Fatal(err)
	}
	if _, err := mixed.publication(); err == nil {
		t.Fatal("accepted mixed deployment routes")
	}
}

func TestOldOfflineSnapshotKeepsAssignmentsWithoutPublishing(t *testing.T) {
	input, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	var raw map[string]any
	if err := json.Unmarshal(input, &raw); err != nil {
		t.Fatal(err)
	}
	state := raw["state"].(map[string]any)
	delete(state, "ingress")
	state["stored"] = true
	input, err = json.Marshal(raw)
	if err != nil {
		t.Fatal(err)
	}
	d, _, err := desired(input)
	if err != nil {
		t.Fatal(err)
	}
	if d.Ingress == nil || len(d.Ingress) != 0 || len(d.Net.Value.Publish) != 0 || d.Acme.Value.Live || len(d.Instances) != 2 {
		t.Fatal("expected a cached workload and no active publication")
	}
}

func TestProxyResumesOnlyTheHeldRelease(t *testing.T) {
	input, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	var raw map[string]any
	if err := json.Unmarshal(input, &raw); err != nil {
		t.Fatal(err)
	}
	for _, version := range []string{"v1.0.0", "v2.0.0"} {
		raw["proxy"].(map[string]any)["status"] = apigen.ProxyStatus{Version: version, Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})}
		data, err := json.Marshal(raw)
		if err != nil {
			t.Fatal(err)
		}
		state, _, err := desired(data)
		if err != nil {
			t.Fatal(err)
		}
		if state.Instances[1].Status.Value.Runner.Present != (version == "v1.0.0") {
			t.Fatalf("unexpected recovery for %s", version)
		}
	}
}

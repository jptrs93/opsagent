package main

import (
	"encoding/json"
	"net/netip"
	"os"
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"golang.org/x/sys/unix"
)

// The Rust fixture gives one draining version of a remote caller permission
// to reach the local deployment. Its peer also serves an unrelated cache.
func TestWithdrawalKeepsAnUnrelatedRouteOnTheSamePeer(t *testing.T) {
	data, err := os.ReadFile("testdata/desired.json")
	if err != nil {
		t.Fatal(err)
	}
	var input map[string]json.RawMessage
	if err := json.Unmarshal(data, &input); err != nil {
		t.Fatal(err)
	}
	var entries []networkEntry
	if err := json.Unmarshal(input["network"], &entries); err != nil {
		t.Fatal(err)
	}
	read := func(entries []networkEntry) (network.Remote, error) {
		input["network"], err = json.Marshal(entries)
		if err != nil {
			t.Fatal(err)
		}
		wire, err := json.Marshal(input)
		if err != nil {
			t.Fatal(err)
		}
		snapshot, _, err := desired(wire)
		if err != nil {
			return network.Remote{}, err
		}
		return network.RemoteOf(&snapshot.Net.Value, 2)
	}
	active, err := read(entries)
	if err != nil {
		t.Fatal(err)
	}
	prefix := active.Topology.Prefix
	target, err := prefix.InboundAddr(1, 12, 0)
	if err != nil {
		t.Fatal(err)
	}
	attachment := &network.ContainerNet{HostVeth: "od12", DeploymentID: 12, InboundAddr: target}
	permits := func(remote network.Remote, instance int32, port uint16) bool {
		state := network.RenderFilterState(prefix, true, netip.Addr{}, []*network.ContainerNet{attachment}, remote.Rules, nil)
		src, err := prefix.OutboundAddr(2, 14, 2, instance, 1)
		if err != nil {
			t.Fatal(err)
		}
		for _, rule := range state.DstChains[0].Rules {
			if rule.Saddr.Contains(src) && (rule.Protocol == 0 || rule.Protocol == unix.IPPROTO_TCP && rule.Port == port) {
				return rule.Verdict == network.FilterVerdictAccept
			}
		}
		t.Fatalf("no verdict for %v", src)
		return false
	}
	if !permits(active, 18, 5432) || permits(active, 18, 5433) || permits(active, 19, 5432) {
		t.Fatal("the grant must match the pinned placement and port only")
	}
	var withoutRoute, withdrawn []networkEntry
	for _, entry := range entries {
		if entry.Route != nil && entry.Path[1] == 2 {
			continue
		}
		withoutRoute = append(withoutRoute, entry)
		if entry.Rule == nil {
			withdrawn = append(withdrawn, entry)
		}
	}
	if _, err := read(withoutRoute); err == nil {
		t.Fatal("accepted an allow rule without its source placement")
	}
	after, err := read(withdrawn)
	if err != nil {
		t.Fatal(err)
	}
	if permits(after, 18, 5432) || len(after.Topology.Routes) != 1 || len(after.Topology.Peers) != 1 || after.Topology.Peers[0].NodeID != 1 {
		t.Fatalf("unexpected network after withdrawal: %+v", after)
	}
}

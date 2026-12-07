package core

import (
	"net/netip"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/network"
)

const (
	reportKeyA = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
	reportKeyB = "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI="
)

func reportAddr(s string) apigen.IpAddress { return apigen.AddrOf(netip.MustParseAddr(s)) }

var reportArch = apigen.Some(apigen.CpuArchitecture_CPU_ARCHITECTURE_AMD64)

var reportAgent = apigen.Some(apigen.RunningRelease{Version: "v0.0.1", Sha256: make([]byte, 32)})

func reportCapacity(cpus uint32, gpus ...string) apigen.Maybe[apigen.NodeCapacity] {
	c := apigen.NodeCapacity{CpuCount: cpus, MemoryBytes: 8 << 30, DiskBytes: 100 << 30}
	for _, id := range gpus {
		c.Devices = append(c.Devices, apigen.NodeDevice{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, ID: id, Model: "NVIDIA L4"})
	}
	return apigen.Some(c)
}

// takeReport returns the report the session stated since the last take, and
// nil when it stated none.
func takeReport(t *testing.T, out *outbox) *apigen.NodeWrite {
	t.Helper()
	var found *apigen.NodeWrite
	for {
		select {
		case msg := <-out.ch:
			if msg.Write.Present && msg.Write.Value.Write.OperationGroupID == apigen.OperationGroup_OPERATION_GROUP_NODE_REPORT {
				if found != nil {
					t.Fatalf("the session stated two reports: %+v and %+v", found, msg.Write.Value)
				}
				w := msg.Write.Value
				found = &w
			}
		default:
			return found
		}
	}
}

func TestTheNodeReportsWhatItReadsOfItselfWhenItsProjectionHoldsOtherwise(t *testing.T) {
	const nodeID uint64 = 4
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	tc.facts = apigen.NodeFacts{UnderlayAddress: apigen.Some(reportAddr("192.0.2.4")), WgPublicKey: reportKeyA,
		HostAddresses: []apigen.IpAddress{reportAddr("203.0.113.9"), reportAddr("203.0.113.4")},
		Architecture:  reportArch, Capacity: reportCapacity(4, "GPU-b", "GPU-a"), Agent: reportAgent}
	f := newTreeFixture(t, nodeID, network.GeneratePrefix())
	held := apigen.Node{Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
		Operator: apigen.NodeOperator{Name: "worker", Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}},
		Reported: apigen.NodeReported{Identifier: "machine", UnderlayAddress: reportAddr("192.0.2.4"), WgPublicKey: reportKeyB,
			HostAddresses: []apigen.IpAddress{reportAddr("203.0.113.4")}, Architecture: reportArch, Capacity: reportCapacity(4, "GPU-a", "GPU-b"), Agent: reportAgent}}
	f.setNode(held, 3)
	sess := tc.newSession()
	tc.frame(t, sess, f.snapshot())

	w := takeReport(t, sess.out)
	if w == nil || len(w.Write.Mutations) != 1 {
		t.Fatalf("the report of a node whose projection holds another key = %+v", w)
	}
	m := w.Write.Mutations[0]
	stated := m.Entity().Value.Node
	if m.Kind() != apigen.MutationKind_MUTATION_KIND_UPDATE || m.EntityID() != nodeID || m.Header.Version != 4 {
		t.Fatalf("the report is a %v of node %d at version %d, want an update of node %d at version 4", m.Kind(), m.EntityID(), m.Header.Version, nodeID)
	}
	if stated.Operator.Name != "worker" || stated.Status != held.Status || stated.Reported.Identifier != "machine" || stated.Reported.WgPublicKey != reportKeyA ||
		len(stated.Reported.HostAddresses) != 2 || stated.Reported.HostAddresses[0].Addr() != netip.MustParseAddr("203.0.113.4") {
		t.Fatalf("the report states %+v", stated)
	}
	if devices := stated.Reported.Capacity.Value.Devices; stated.Reported.Architecture != reportArch || len(devices) != 2 || devices[0].ID != "GPU-a" {
		t.Fatalf("the report states the architecture %v and the devices %+v, want amd64 and the GPUs in order", stated.Reported.Architecture, devices)
	}

	sess.reporter.observed()
	if w := takeReport(t, sess.out); w != nil {
		t.Fatalf("a second report was stated while the first is unanswered at the version: %+v", w)
	}

	sess.out.answered(&apigen.NodeWriteReply{Seq: w.Seq, Refused: apigen.Some(apigen.OperationError{})})
	for deadline := time.Now().Add(5 * time.Second); ; time.Sleep(time.Millisecond) {
		sess.reporter.mu.Lock()
		stated := sess.reporter.stated
		sess.reporter.mu.Unlock()
		if stated == 3 {
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("the refusal of the report left the version stated at %d", stated)
		}
	}
	tc.facts.HostAddresses, tc.facts.HostAddressesUnknown = nil, true
	sess.reporter.observed()
	again := takeReport(t, sess.out)
	if again == nil || again.Write.Mutations[0].Header.Version != 4 {
		t.Fatalf("the report after a refusal = %+v, want one at version 4", again)
	}
	if hosts := again.Write.Mutations[0].Entity().Value.Node.Reported.HostAddresses; len(hosts) != 1 || hosts[0].Addr() != netip.MustParseAddr("203.0.113.4") {
		t.Fatalf("a node that could not list its addresses states %v, want those its projection holds", hosts)
	}

	held.Reported.WgPublicKey = reportKeyA
	tc.facts.HostAddresses, tc.facts.HostAddressesUnknown = []apigen.IpAddress{reportAddr("203.0.113.4")}, false
	tc.frame(t, sess, f.update(f.setNode(held, 4)))
	if w := takeReport(t, sess.out); w != nil {
		t.Fatalf("a node whose projection holds what it reads stated %+v", w)
	}

	tc.facts.Capacity = reportCapacity(8, "GPU-a", "GPU-b")
	sess.reporter.observed()
	w = takeReport(t, sess.out)
	if w == nil || w.Write.Mutations[0].Entity().Value.Node.Reported.Capacity.Value.CpuCount != 8 {
		t.Fatalf("the report after the capacity changed = %+v, want one that states 8 CPUs", w)
	}
	held.Reported.Capacity = reportCapacity(8, "GPU-a", "GPU-b")
	tc.frame(t, sess, f.update(f.setNode(held, 5)))

	tc.facts.Architecture, tc.facts.Capacity = apigen.Maybe[apigen.CpuArchitecture]{}, apigen.Maybe[apigen.NodeCapacity]{}
	tc.facts.WgPublicKey = reportKeyB
	sess.reporter.observed()
	w = takeReport(t, sess.out)
	if w == nil {
		t.Fatal("a node whose key changed while its capacity did not read stated no report")
	}
	if r := w.Write.Mutations[0].Entity().Value.Node.Reported; r.Architecture != reportArch || r.Capacity.Value.CpuCount != 8 {
		t.Fatalf("a node whose capacity did not read states %v and %+v, want those its projection holds", r.Architecture, r.Capacity)
	}
	held.Reported.WgPublicKey = reportKeyB
	tc.frame(t, sess, f.update(f.setNode(held, 6)))

	upgraded := apigen.Some(apigen.RunningRelease{Version: "v0.0.2", Sha256: make([]byte, 32)})
	tc.facts.Agent = upgraded
	sess.reporter.observed()
	w = takeReport(t, sess.out)
	if w == nil || !apigen.SameRunningRelease(w.Write.Mutations[0].Entity().Value.Node.Reported.Agent, upgraded) {
		t.Fatalf("the report after an upgrade = %+v, want one that states the release of the agent it runs", w)
	}
}

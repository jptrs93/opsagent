//go:build linux

package netaudit

import (
	"net/netip"
	"os"
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
	"golang.org/x/sys/unix"
)

func requireInSync(t *testing.T, m *network.Manager, step string) {
	t.Helper()
	diff, err := collectAndCompare(m)
	if err != nil {
		t.Fatalf("%s: reading kernel state: %v", step, err)
	}
	if !diff.InSync() {
		t.Fatalf("%s: kernel diverged from desired: %+v", step, diff)
	}
}

func TestKernelRoundTrip(t *testing.T) {
	if os.Getenv("OPENDEPLOY_NETNS_TESTS") == "" || os.Geteuid() != 0 {
		t.Skip("set OPENDEPLOY_NETNS_TESTS and run as root in a disposable privileged container to exercise real network namespaces")
	}
	prefix, err := network.ParsePrefix([]byte{0xfd, 0x11, 0x22, 0x33, 0x44, 0x66})
	if err != nil {
		t.Fatal(err)
	}
	unknown := network.New(network.Prefix{}, 0)
	if err := unknown.EnsureBase(); err != nil {
		t.Fatalf("EnsureBase: %v", err)
	}
	requireInSync(t, unknown, "before the cluster prefix is known")
	unknown.SetPrefix(prefix)
	requireInSync(t, unknown, "after the cluster prefix arrived")

	m := network.New(prefix, 0)
	if err := m.EnsureBase(); err != nil {
		t.Fatalf("EnsureBase: %v", err)
	}
	requireInSync(t, m, "after EnsureBase")

	inbound, err := prefix.InboundAddr(5, 7, 0)
	if err != nil {
		t.Fatal(err)
	}
	outbound, err := prefix.OutboundAddr(5, 7, 0, 12, 1)
	if err != nil {
		t.Fatal(err)
	}
	cn, err := m.SetupContainerNet(network.ContainerNetSpec{
		ContainerID:  "opendeploy-7-kerneltest",
		DeploymentID: 7,
		InboundAddr:  inbound,
		OutboundAddr: outbound,
	})
	if err != nil {
		t.Fatalf("SetupContainerNet: %v", err)
	}
	t.Cleanup(func() { m.TeardownContainerNet(cn) })
	requireInSync(t, m, "after container setup")

	m.SetCurrentNet(7, cn)
	if err := m.Activate(cn); err != nil {
		t.Fatalf("Activate: %v", err)
	}
	if err := m.ApplyHostPorts(7, cn.ContainerID, []network.HostPortRule{{
		Protocol:     unix.IPPROTO_TCP,
		HostPort:     8443,
		TargetPort:   443,
		TargetV6:     cn.InboundAddr,
		TargetV4:     cn.V4,
		SkipLoopback: true,
		Filtered:     true,
		AllowV4:      []netip.Prefix{netip.MustParsePrefix("203.0.113.0/24")},
		AllowV6:      []netip.Prefix{netip.MustParsePrefix("2001:db8::/32")},
	}}); err != nil {
		t.Fatalf("ApplyHostPorts: %v", err)
	}
	if err := m.SetPolicyRules([]network.PolicyRule{{
		Source:      network.PolicyPeer{SpaceID: 6, DeploymentID: 9, InstanceID: 12},
		Destination: network.PolicyPeer{SpaceID: 5, DeploymentID: 7},
		Ports:       []network.PortMatch{{Protocol: unix.IPPROTO_TCP, Port: 8080}},
	}}); err != nil {
		t.Fatalf("SetPolicyRules: %v", err)
	}
	requireInSync(t, m, "after host ports and policy rules")

	restarted := network.New(prefix, 0)
	if err := restarted.EnsureBase(); err != nil {
		t.Fatalf("EnsureBase after a restart: %v", err)
	}
	diff, err := collectAndCompare(restarted)
	if err != nil {
		t.Fatal(err)
	}
	if len(diff.MissingFilter)+len(diff.UnexpectedFilter)+len(diff.MissingElements)+len(diff.UnexpectedElements)+len(diff.UnrecognizedNft) != 0 {
		t.Fatalf("after a restart, before the container is recovered: the filter diverged: %+v", diff)
	}
	if got := len(restarted.AuditSnapshot().FilterNets); got != 1 {
		t.Fatalf("the restarted manager holds %d attachments before any is recovered, want the one the kernel holds", got)
	}
	recovered, err := restarted.RecoverContainerNet(cn.ContainerID, 7, inbound, outbound)
	if err != nil {
		t.Fatalf("RecoverContainerNet: %v", err)
	}
	restarted.SetCurrentNet(7, recovered)
	requireInSync(t, restarted, "after the container is recovered")
	if got := len(restarted.AuditSnapshot().FilterNets); got != 1 {
		t.Fatalf("the restarted manager holds %d attachments after the recovery, want 1", got)
	}
}

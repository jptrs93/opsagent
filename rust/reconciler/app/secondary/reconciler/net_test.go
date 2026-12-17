package reconciler

import (
	"context"
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/netmapstate"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/network"
)

func TestApplyNetReportsWhatItApplied(t *testing.T) {
	ctx := context.Background()
	prefix := network.GeneratePrefix()
	old := network.Default
	network.SetDefault(network.New(prefix, 0))
	t.Cleanup(func() { network.SetDefault(old) })
	holder := netmapstate.NewHolder()
	var programmed []network.Remote
	program := func(remote network.Remote) error {
		programmed = append(programmed, remote)
		return nil
	}
	netAt := func(blockSeq int64, prefix network.Prefix, port uint32) *netmapstate.Snapshot {
		return &netmapstate.Snapshot{NodeNet: &apigen.NodeNet{BlockSeq: blockSeq, Prefix: prefix.Bytes(), LocalWgPort: port}}
	}

	first := netAt(1, prefix, 51833)
	if got := applyNet(ctx, 1, first, 4, holder, program); got.BlockSeq != 1 || got.Err != "" {
		t.Fatalf("a network that was programmed: %+v", got)
	}
	if holder.Get() != first || len(programmed) != 1 {
		t.Fatalf("held %+v and programmed %d, want the network of block 1 once", holder.Get(), len(programmed))
	}
	if top := programmed[0].Topology; top.Prefix != prefix || top.LocalNodeID != 4 || top.LocalWGPort != 51833 {
		t.Fatalf("programmed the topology %+v, want that of node 4 under the cluster prefix", top)
	}

	second := netAt(2, prefix, 51900)
	if got := applyNet(ctx, 2, second, 4, holder, func(network.Remote) error { return errors.New("the kernel refused") }); got.BlockSeq != 2 || got.Err != "the kernel refused" {
		t.Fatalf("a network the kernel refused: %+v", got)
	}
	if holder.Get() != second {
		t.Fatalf("held %+v after a failed programming, want the network of block 2", holder.Get())
	}

	if got := applyNet(ctx, 3, netAt(3, network.GeneratePrefix(), 51900), 4, holder, program); got.BlockSeq != 3 || got.Err == "" {
		t.Fatalf("a network under another cluster prefix: %+v", got)
	}
	if holder.Get() != second || len(programmed) != 1 {
		t.Fatalf("a network under another cluster prefix was held or programmed: held=%+v programmed=%d", holder.Get(), len(programmed))
	}
}

package apigen

import (
	"net/netip"
	"slices"
	"strings"
	"testing"
)

func lawsOf(vs Violations) []string {
	out := make([]string, len(vs))
	for i := range vs {
		out[i] = vs[i].Law.Law().String()
	}
	slices.Sort(out)
	return out
}

func entity(v CoreEntityValueOneof) *CoreEntity { return &CoreEntity{Value: v} }

func TestValueLawsOfTheSimpleEntities(t *testing.T) {
	some := func(v uint64) Maybe[uint64] { return Maybe[uint64]{Present: true, Value: v} }
	cases := []struct {
		name   string
		entity *CoreEntity
		want   []string
	}{
		{"a space", entity(CoreEntityValueOneof{Space: &Space{Name: "prod"}}), nil},
		{"a space with no name", entity(CoreEntityValueOneof{Space: &Space{}}), []string{"core.value.Label@S11.1"}},
		{"a space name with a trailing space", entity(CoreEntityValueOneof{Space: &Space{Name: "prod "}}), []string{"core.value.Label@S11.2"}},
		{"a space number of 17 bits", entity(CoreEntityValueOneof{Space: &Space{ID: 65536, Name: "x"}}), []string{"core.value.SpaceNumber@S4.1"}},
		{"a directory", entity(CoreEntityValueOneof{VaultDirectory: &VaultDirectory{SpaceID: 1, Key: "db"}}), nil},
		{"a directory in space 0 that is its own parent", entity(CoreEntityValueOneof{VaultDirectory: &VaultDirectory{ID: 7, Key: "db", ParentID: some(7)}}),
			[]string{"core.value.VaultDirectory@R10.1", "core.value.VaultDirectory@R10.5"}},
		{"an asset directory named ..", entity(CoreEntityValueOneof{AssetDirectory: &AssetDirectory{SpaceID: 1, Key: ".."}}), []string{"core.value.FileName@S7.3"}},
		{"a key with a separator and a leading space", entity(CoreEntityValueOneof{PlainValue: &PlainValue{SpaceID: 1, Fs: PlainValueFs{Key: " a/b"}}}),
			[]string{"core.value.FileName@S7.4", "core.value.FileName@S7.5"}},
		{"a key of 255 two-byte characters", entity(CoreEntityValueOneof{PlainValue: &PlainValue{SpaceID: 1, Fs: PlainValueFs{Key: strings.Repeat("é", 255)}}}), nil},
		{"a key of 256 characters", entity(CoreEntityValueOneof{PlainValue: &PlainValue{SpaceID: 1, Fs: PlainValueFs{Key: strings.Repeat("a", 256)}}}), []string{"core.value.FileName@S7.2"}},
		{"a plain value in space 0", entity(CoreEntityValueOneof{PlainValue: &PlainValue{Fs: PlainValueFs{Key: "k"}}}), []string{"core.value.PlainValue@R5.4"}},
		{"an asset with no key and no storage key", entity(CoreEntityValueOneof{Asset: &Asset{SpaceID: 1, Sha256: make([]byte, 32)}}),
			[]string{"core.value.FileName@S7.1", "core.value.NonEmptyString@S9.1"}},
		{"a draining worker", entity(CoreEntityValueOneof{Node: &Node{Status: NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING,
			Operator: NodeOperator{Name: "w1", Roles: []NodeRole{NodeRole_NODE_ROLE_SECONDARY}}}}), nil},
		{"a draining primary", entity(CoreEntityValueOneof{Node: &Node{Status: NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING,
			Operator: NodeOperator{Name: "p", Roles: []NodeRole{NodeRole_NODE_ROLE_PRIMARY}}}}), []string{"core.value.Node@R3.1"}},
		{"a service account", entity(CoreEntityValueOneof{ServiceAccount: &ServiceAccount{Name: "deployer"}}), nil},
		{"a service account with no name", entity(CoreEntityValueOneof{ServiceAccount: &ServiceAccount{}}), []string{"core.value.Label@S11.1"}},
		{"an instance session", entity(CoreEntityValueOneof{InstanceSession: &InstanceSession{ServiceAccountID: 1, InstanceID: 2, NodeID: 3, SecretHash: make([]byte, 32)}}), nil},
		{"an instance session of no instance", entity(CoreEntityValueOneof{InstanceSession: &InstanceSession{ServiceAccountID: 1, NodeID: 3, SecretHash: make([]byte, 32)}}),
			[]string{"core.value.InstanceSession@R34.1"}},
	}
	for _, c := range cases {
		if got := lawsOf(c.entity.CheckValue().Laws); !slices.Equal(got, c.want) {
			t.Errorf("%s: laws = %v, want %v", c.name, got, c.want)
		}
	}
}

func TestTheHashOfAnInstanceSessionIs32Bytes(t *testing.T) {
	c := entity(CoreEntityValueOneof{InstanceSession: &InstanceSession{ServiceAccountID: 1, InstanceID: 2, NodeID: 3, SecretHash: make([]byte, 31)}}).CheckValue()
	if c.OK() || len(c.Laws) != 0 || len(c.NotOfType) != 1 {
		t.Fatalf("a session with a hash of 31 bytes: laws %v, not of type %d places", lawsOf(c.Laws), len(c.NotOfType))
	}
}

func TestAValueLawNamesThePlaceOfTheValue(t *testing.T) {
	vs := entity(CoreEntityValueOneof{PlainValue: &PlainValue{SpaceID: 1, Fs: PlainValueFs{Key: ""}}}).CheckValue().Laws
	if len(vs) != 1 || len(vs[0].Paths) != 1 {
		t.Fatalf("violations = %+v", vs)
	}
	steps := vs[0].Paths[0].Steps
	if len(steps) != 2 || steps[0].N != 2 || steps[1].N != 1 {
		t.Fatalf("the path is not fs@2.key@1: %+v", steps)
	}
}

func TestAValueThatIsNotOfItsType(t *testing.T) {
	v4 := IpAddress{Value: IpAddressValueOneof{Ipv4: &IPv4Address{Octets: []byte{10, 0, 0, 1}}}}
	node := &Node{Status: NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, Operator: NodeOperator{Name: "w1"}, Reported: NodeReported{UnderlayAddress: v4}}
	if c := entity(CoreEntityValueOneof{Node: node}).CheckValue(); !c.OK() {
		t.Fatalf("a node of its type: %+v", c)
	}
	node.Status = 99
	node.Reported.HostAddresses = []IpAddress{v4, {}}
	c := entity(CoreEntityValueOneof{Node: node}).CheckValue()
	if len(c.Laws) != 0 || len(c.NotOfType) != 2 {
		t.Fatalf("check = %+v", c)
	}
	if steps := c.NotOfType[1].Steps; len(steps) != 3 || steps[0].N != 5 || steps[1].N != 4 || steps[2].N != 1 {
		t.Fatalf("the path is not reported@5.host_addresses@4[1]: %+v", steps)
	}
	if c := entity(CoreEntityValueOneof{Asset: &Asset{SpaceID: 1, Fs: AssetFs{Key: "k"}, StorageKey: "s", Sha256: []byte{1}}}).CheckValue(); len(c.NotOfType) != 1 {
		t.Fatalf("a hash of one byte: %+v", c)
	}
}

func TestTheCapacityOfANode(t *testing.T) {
	gpu := func(id string) NodeDevice {
		return NodeDevice{Kind: DeviceKind_DEVICE_KIND_NVIDIA_GPU, ID: id, Model: "NVIDIA A100"}
	}
	node := func(change func(*NodeReported)) *CoreEntity {
		n := &Node{Status: NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, Operator: NodeOperator{Name: "w1"},
			Reported: NodeReported{UnderlayAddress: AddrOf(netip.MustParseAddr("10.0.0.1")),
				Architecture: Some(CpuArchitecture_CPU_ARCHITECTURE_AMD64),
				Capacity:     Some(NodeCapacity{CpuCount: 8, MemoryBytes: 1 << 34, DiskBytes: 1 << 40, Devices: []NodeDevice{gpu("GPU-1"), gpu("GPU-2")}})}}
		change(&n.Reported)
		return entity(CoreEntityValueOneof{Node: n})
	}
	cases := []struct {
		name   string
		change func(*NodeReported)
		want   []string
	}{
		{"a capacity", func(*NodeReported) {}, nil},
		{"none, as a node of an earlier release holds", func(r *NodeReported) { r.Architecture, r.Capacity = Maybe[CpuArchitecture]{}, Maybe[NodeCapacity]{} }, nil},
		{"no CPU, memory or disk", func(r *NodeReported) {
			r.Capacity.Value.CpuCount, r.Capacity.Value.MemoryBytes, r.Capacity.Value.DiskBytes = 0, 0, 0
		},
			[]string{"core.value.PositiveU32@S2.1", "core.value.PositiveU64@S3.1"}},
		{"devices out of order", func(r *NodeReported) { r.Capacity.Value.Devices = []NodeDevice{gpu("GPU-2"), gpu("GPU-1")} },
			[]string{"core.value.NodeCapacity@C56.1"}},
		{"a device twice", func(r *NodeReported) { r.Capacity.Value.Devices = []NodeDevice{gpu("GPU-1"), gpu("GPU-1")} },
			[]string{"core.value.NodeCapacity@C56.1"}},
		{"a device with no id and no model", func(r *NodeReported) {
			r.Capacity.Value.Devices = []NodeDevice{{Kind: DeviceKind_DEVICE_KIND_NVIDIA_GPU}}
		},
			[]string{"core.value.NonEmptyString@S9.1"}},
		{"a device memory of 0", func(r *NodeReported) { r.Capacity.Value.Devices[0].MemoryBytes = Some[uint64](0) },
			[]string{"core.value.PositiveU64@S3.1"}},
	}
	for _, c := range cases {
		check := node(c.change).CheckValue()
		if got := slices.Compact(lawsOf(check.Laws)); !slices.Equal(got, c.want) || len(check.NotOfType) != 0 {
			t.Errorf("%s: laws = %v, not of type %v, want %v", c.name, got, check.NotOfType, c.want)
		}
	}
	for name, change := range map[string]func(*NodeReported){
		"an architecture of 0":   func(r *NodeReported) { r.Architecture = Some(CpuArchitecture(0)) },
		"a device of no kind":    func(r *NodeReported) { r.Capacity.Value.Devices[0].Kind = 0 },
		"a device of a new kind": func(r *NodeReported) { r.Capacity.Value.Devices[1].Kind = 2 },
	} {
		if check := node(change).CheckValue(); len(check.NotOfType) != 1 {
			t.Errorf("%s: check = %+v, want one value not of its type", name, check)
		}
	}
}

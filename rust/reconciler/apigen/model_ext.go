package apigen

import (
	"encoding/base64"
	"fmt"
	"net/netip"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/ainit"
)

// WantsRunning reports whether a node should be running this placement. The
// three RUN_* states are deliberately indistinguishable here: they differ only
// in what cross-node routing derives from them, never in what the operator
// does. Every target-state check in the engine must go through this rather than
// comparing against RUN_SERVING, or a standby placement silently never starts.
func (t InstanceTarget) WantsRunning() bool {
	switch t {
	case InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
		InstanceTarget_INSTANCE_TARGET_RUN_STANDBY,
		InstanceTarget_INSTANCE_TARGET_RUN_DRAINING:
		return true
	default:
		return false
	}
}

// BumpUpdatedAt advances the observation clock past both wall time and the
// previous persisted observation, including a restored tombstone.
func (s *InstanceStatus) BumpUpdatedAt() {
	s.UpdatedAt = Maybe[time.Time]{Value: nextObservationTime(s.UpdatedAt.Value), Present: true}
}

func nextObservationTime(previous time.Time) time.Time {
	now := time.Now().Round(0)
	previous = previous.Round(0)
	if now.After(previous) {
		return now
	}
	return previous.Add(time.Nanosecond)
}

func prepareOutputFile(deploymentID uint64, version uint32) string {
	return filepath.Join(ainit.StaticConfig.PrepareOutputDir, fmt.Sprintf("%d", deploymentID), fmt.Sprintf("v%d.log", version))
}

func LogWALDeploymentDir(deploymentID uint64) string {
	return filepath.Join(ainit.StaticConfig.LogWALDir, fmt.Sprintf("%d", deploymentID))
}

// Version is the version of the deployment the record holds.
func (d *DeploymentRecord) Version() uint32 {
	return d.Metadata.Authorship.Version
}

func (d *DeploymentRecord) PrepareOutputPath() string {
	return prepareOutputFile(d.Deployment.ID, d.Version())
}

func (d *DeploymentRecord) WorkloadVersion() string {
	return d.Deployment.Spec.WorkloadVersion()
}

func (d *DeploymentRecord) EffectiveUpgradeStrategy() ContainerUpgradeStrategy {
	container := d.Deployment.Spec.Container()
	if container == nil || container.UpgradeStrategy == ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_UNSPECIFIED {
		return ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE
	}
	return container.UpgradeStrategy
}

// PlacementNodeID is the single dedicated node a deployment runs on, or zero
// while it has none. Multi-node placements will need callers to iterate the
// node list instead.
func (d *Deployment) PlacementNodeID() uint64 {
	nodes := d.Scheduling.Placement.Value.DedicatedNodes
	if nodes == nil || len(nodes.Nodes) == 0 {
		return 0
	}
	return nodes.Nodes[0]
}

// ResolvedVolumeID is the volume of the deployment. Read it and not the
// VolumeID field, which is absent when the volume is named by the deployment's
// own id. It needs ID to be set.
func (d *Deployment) ResolvedVolumeID() uint64 {
	if d.VolumeID.Present {
		return d.VolumeID.Value
	}
	return d.ID
}

func DedicatedScheduling(running bool, nodes ...uint64) Scheduling {
	return Scheduling{Running: running, Placement: Placement{Value: PlacementValueOneof{DedicatedNodes: &DedicatedNodesScheduling{Nodes: nodes}}}}
}

func (s *DeploymentSpec) Container() *ContainerSpec {
	return s.Workload.Value.Container
}

func (s *DeploymentSpec) WorkloadVersion() string {
	if container := s.Container(); container != nil {
		return container.Version
	}
	return ""
}

func (s RunningStatus) String() string {
	switch s {
	case RunningStatus_RUNNING_STATUS_UNSPECIFIED:
		return "UNKNOWN"
	case RunningStatus_RUNNING_STATUS_NO_DEPLOYMENT:
		return "NO_DEPLOYMENT"
	case RunningStatus_RUNNING_STATUS_RUNNING:
		return "RUNNING"
	case RunningStatus_RUNNING_STATUS_STOPPED:
		return "STOPPED"
	case RunningStatus_RUNNING_STATUS_STARTING:
		return "STARTING"
	case RunningStatus_RUNNING_STATUS_CRASHED:
		return "CRASHED"
	default:
		return fmt.Sprintf("RunningStatus(%d)", int32(s))
	}
}

func (s PreparationStatus) String() string {
	switch s {
	case PreparationStatus_PREPARATION_STATUS_UNSPECIFIED:
		return "UNKNOWN"
	case PreparationStatus_PREPARATION_STATUS_PREPARING:
		return "PREPARING"
	case PreparationStatus_PREPARATION_STATUS_DOWNLOADING:
		return "DOWNLOADING"
	case PreparationStatus_PREPARATION_STATUS_READY:
		return "READY"
	case PreparationStatus_PREPARATION_STATUS_FAILED:
		return "FAILED"
	case PreparationStatus_PREPARATION_STATUS_PULLING:
		return "PULLING"
	default:
		return fmt.Sprintf("PreparationStatus(%d)", int32(s))
	}
}

// Rollup collapses the two preparation stages into the single status that gates
// runner start, holds a prepare-log stream open, and marks an instance
// quiescent. It is derived rather than stored, so the stages can never disagree
// with it.
//
// Note the ordering: an image that is already READY wins over an inputs stage
// that is merely resolving. That is what keeps an input retry on an
// already-prepared instance from demoting its rollup and stopping its runner:
// the artifact is built, only input distribution failed.
func (p PreparerStatus) Rollup() PreparationStatus {
	image := p.Image.Value
	if !p.Image.Present {
		image = ImageStatus_IMAGE_STATUS_UNSPECIFIED
	}
	if p.Inputs == InputsStatus_INPUTS_STATUS_FAILED || image == ImageStatus_IMAGE_STATUS_FAILED {
		return PreparationStatus_PREPARATION_STATUS_FAILED
	}
	switch image {
	case ImageStatus_IMAGE_STATUS_READY:
		return PreparationStatus_PREPARATION_STATUS_READY
	case ImageStatus_IMAGE_STATUS_PULLING:
		return PreparationStatus_PREPARATION_STATUS_PULLING
	case ImageStatus_IMAGE_STATUS_DOWNLOADING:
		return PreparationStatus_PREPARATION_STATUS_DOWNLOADING
	case ImageStatus_IMAGE_STATUS_BUILDING:
		return PreparationStatus_PREPARATION_STATUS_PREPARING
	}
	if p.Inputs != InputsStatus_INPUTS_STATUS_UNSPECIFIED {
		return PreparationStatus_PREPARATION_STATUS_PREPARING
	}
	return PreparationStatus_PREPARATION_STATUS_UNSPECIFIED
}

// ImageStage is the image stage with absence read as unspecified.
func (p PreparerStatus) ImageStage() ImageStatus {
	if !p.Image.Present {
		return ImageStatus_IMAGE_STATUS_UNSPECIFIED
	}
	return p.Image.Value
}

func (p *PreparerStatus) SetImage(s ImageStatus) {
	p.Image = Maybe[ImageStatus]{Value: s, Present: true}
}

func (s InputsStatus) String() string {
	switch s {
	case InputsStatus_INPUTS_STATUS_UNSPECIFIED:
		return "UNKNOWN"
	case InputsStatus_INPUTS_STATUS_RESOLVING:
		return "RESOLVING"
	case InputsStatus_INPUTS_STATUS_READY:
		return "READY"
	case InputsStatus_INPUTS_STATUS_FAILED:
		return "FAILED"
	default:
		return fmt.Sprintf("InputsStatus(%d)", int32(s))
	}
}

func (s ImageStatus) String() string {
	switch s {
	case ImageStatus_IMAGE_STATUS_UNSPECIFIED:
		return "UNKNOWN"
	case ImageStatus_IMAGE_STATUS_BUILDING:
		return "BUILDING"
	case ImageStatus_IMAGE_STATUS_PULLING:
		return "PULLING"
	case ImageStatus_IMAGE_STATUS_DOWNLOADING:
		return "DOWNLOADING"
	case ImageStatus_IMAGE_STATUS_READY:
		return "READY"
	case ImageStatus_IMAGE_STATUS_FAILED:
		return "FAILED"
	default:
		return fmt.Sprintf("ImageStatus(%d)", int32(s))
	}
}

func mutationOf(kind MutationKind, t CoreEntityType, id, source uint64, entity CoreEntity) Mutation {
	return Mutation{
		Header: MutationHeader{EntityType: t, Kind: kind, EntityID: id, SourceID: source},
		Body:   MutationBody{Payload: Some(entity)},
	}
}

func CreateMutationOf(t CoreEntityType, id uint64, entity CoreEntity) Mutation {
	return mutationOf(MutationKind_MUTATION_KIND_CREATE, t, id, 0, entity)
}

// AcmeIssuanceAttemptUpdateOf is the mutation that states an ACME issuance
// attempt at a version: an update of the attempt as a whole.
func AcmeIssuanceAttemptUpdateOf(version uint32, attempt AcmeIssuanceAttempt) Mutation {
	m := mutationOf(MutationKind_MUTATION_KIND_UPDATE, CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, attempt.ID, 0, CoreEntity{Value: CoreEntityValueOneof{AcmeIssuanceAttempt: &attempt}})
	m.Header.Version = version
	return m
}

// SecretValueMutationOf is the mutation that states a secret at a version:
// a create for a secret the write makes, which states no id, and an update
// otherwise.
func SecretValueMutationOf(kind MutationKind, version uint32, secret Secret) Mutation {
	m := mutationOf(kind, CoreEntityType_CORE_ENTITY_SECRET, secret.ID, 0, CoreEntity{Value: CoreEntityValueOneof{Secret: &secret}})
	m.Header.Version = version
	return m
}

// WgPublicKey is the WireGuard public key of a node. It crosses the pipe to
// the worker as the base64 text of its 32 bytes.
type WgPublicKey [32]byte

func (k WgPublicKey) MarshalText() ([]byte, error) {
	return base64.StdEncoding.AppendEncode(nil, k[:]), nil
}

func (k *WgPublicKey) UnmarshalText(text []byte) error {
	raw, err := base64.StdEncoding.AppendDecode(nil, text)
	if err != nil {
		return fmt.Errorf("WireGuard public key: %w", err)
	}
	if len(raw) != len(k) {
		return fmt.Errorf("WireGuard public key has %d bytes", len(raw))
	}
	copy(k[:], raw)
	return nil
}

// CanonicalAddresses is the addresses in the one form a node states its host
// addresses in: each valid, without a zone and unmapped, none twice, in the
// order of their text.
func CanonicalAddresses(addresses []IpAddress) []IpAddress {
	addrs := make([]netip.Addr, 0, len(addresses))
	seen := make(map[netip.Addr]struct{}, len(addresses))
	for _, raw := range addresses {
		addr := raw.Addr()
		if !addr.IsValid() || addr.Zone() != "" {
			continue
		}
		addr = addr.Unmap()
		if _, dup := seen[addr]; dup {
			continue
		}
		seen[addr] = struct{}{}
		addrs = append(addrs, addr)
	}
	slices.SortFunc(addrs, func(a, b netip.Addr) int { return strings.Compare(a.String(), b.String()) })
	out := make([]IpAddress, 0, len(addrs))
	for _, addr := range addrs {
		out = append(out, AddrOf(addr))
	}
	return out
}

func Some[T any](v T) Maybe[T] { return Maybe[T]{Value: v, Present: true} }

func (s AcmeIssuanceState) Open() bool {
	switch s {
	case AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED, AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED, AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY:
		return true
	}
	return false
}

var acmeRetryDelays = []time.Duration{time.Minute, 5 * time.Minute, 30 * time.Minute, 2 * time.Hour, 6 * time.Hour, 24 * time.Hour}

// AcmeRetryDelay is the wait after the failure of the attempt numbered
// attempt.
func AcmeRetryDelay(attempt uint32) time.Duration {
	if attempt < 1 {
		attempt = 1
	}
	if int(attempt) > len(acmeRetryDelays) {
		return acmeRetryDelays[len(acmeRetryDelays)-1]
	}
	return acmeRetryDelays[attempt-1]
}

func (s AcmeIssuanceState) ServesAnswer() bool {
	return s == AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED || s == AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY
}

// PlaceholderID names, in a write, the entity that the create at position of
// the same write makes: the create states no id, and a mutation of the write
// that refers to what it makes names this id.
func PlaceholderID(position int) uint64 { return 1<<52 + uint64(position) }

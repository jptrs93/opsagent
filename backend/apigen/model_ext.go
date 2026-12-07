package apigen

import (
	"fmt"
	"iter"
	"net/netip"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/ainit"
)

// Bumped to 13 when the api-contract was rewritten from the data model: every
// wire shape changed, so an older node must be refused at the hello. Bumped
// to 16 when NodeProjection lost its instances, net_map and deployments
// sections: a node on 15 reads a projection with none of them as a node with
// no instances. Bumped to 17 when the live leaf of a node's branch became a
// list of deployment and volume pairs: a node on 16 reads it as an empty list
// and removes every volume. Bumped to 19 when a deployment record came to
// carry the metadata of its write in place of the former meta: a node on 18
// reads every assignment as version 0.
const ClusterProtocolVersion uint32 = 21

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

// IsFinal reports whether the primary has accepted that this placement is gone.
func (t InstanceTarget) IsFinal() bool {
	return t == InstanceTarget_INSTANCE_TARGET_FINALIZED
}

// BumpUpdatedAt advances the observation clock past both wall time and the
// previous persisted observation, including a restored tombstone.
func (s *InstanceStatus) BumpUpdatedAt() {
	s.UpdatedAt = Maybe[time.Time]{Value: nextObservationTime(s.UpdatedAt.Value), Present: true}
}

func (s *NodeObservedStatus) BumpUpdatedAt() {
	s.UpdatedAt = Maybe[time.Time]{Value: nextObservationTime(s.UpdatedAt.Value), Present: true}
}

func (s *InstanceStatus) UpdatedAtTime() time.Time     { return s.UpdatedAt.Value }
func (s *NodeObservedStatus) UpdatedAtTime() time.Time { return s.UpdatedAt.Value }

func nextObservationTime(previous time.Time) time.Time {
	now := time.Now().Round(0)
	previous = previous.Round(0)
	if now.After(previous) {
		return now
	}
	return previous.Add(time.Nanosecond)
}

// The v prefix keeps a file apart from the files of releases up to v0.0.635,
// which are named by a spec version and stay on disk.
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

// BlockSeq is the block that wrote the version.
func (d *DeploymentRecord) BlockSeq() int64 {
	return d.Metadata.Acceptance.BlockSeq
}

func (d *DeploymentRecord) PrepareOutputPath() string {
	return prepareOutputFile(d.Deployment.ID, d.Version())
}

func (d *DeploymentRecord) WorkloadVersion() string {
	return d.Deployment.Spec.WorkloadVersion()
}

func (d *DeploymentRecord) WorkloadRunning() bool {
	return d.Deployment.Scheduling.Running
}

func (d *DeploymentRecord) EffectiveUpgradeStrategy() ContainerUpgradeStrategy {
	container := d.Deployment.Spec.Container()
	if container == nil || container.UpgradeStrategy == ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_UNSPECIFIED {
		return ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE
	}
	return container.UpgradeStrategy
}

func (d *DeploymentRecord) SetWorkloadState(version string, running bool) error {
	if err := d.Deployment.Spec.SetWorkloadVersion(version); err != nil {
		return err
	}
	d.Deployment.Scheduling.Running = running
	return nil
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

func (d *Deployment) Running() bool {
	return d.Scheduling.Running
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

func (s *DeploymentSpec) SetWorkloadVersion(version string) error {
	if container := s.Container(); container != nil {
		container.Version = version
		return nil
	}
	return fmt.Errorf("deployment spec has no supported workload")
}

func (r *PrepareOutputRequest) OutputPath() string {
	return prepareOutputFile(r.DeploymentID, r.Version)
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

// InProgress reports whether preparation is still running for this status, and
// is what holds a prepare-log stream open.
//
// It reads the rollup rather than the two stages on purpose: an input retry on
// an already-prepared instance leaves Inputs resolving while writing nothing to
// the prepare log, and the rollup gets that case right.
func (p PreparerStatus) InProgress() bool {
	switch p.Rollup() {
	case PreparationStatus_PREPARATION_STATUS_PREPARING,
		PreparationStatus_PREPARATION_STATUS_DOWNLOADING,
		PreparationStatus_PREPARATION_STATUS_PULLING:
		return true
	}
	return false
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

func (s AccessPolicyType) String() string {
	switch s {
	case AccessPolicyType_ACCESS_POLICY_TYPE_UNSPECIFIED:
		return "UNSPECIFIED"
	case AccessPolicyType_NO_AUTH:
		return "NO_AUTH"
	case AccessPolicyType_OPTIONAL_AUTH:
		return "OPTIONAL_AUTH"
	case AccessPolicyType_ANY_OF:
		return "ANY_OF"
	default:
		return fmt.Sprintf("AccessPolicyType(%d)", int32(s))
	}
}

// Kind returns the kind the header states. A mutation that states none has
// no kind.
func (m *Mutation) Kind() MutationKind {
	if m == nil {
		return MutationKind_MUTATION_KIND_UNSPECIFIED
	}
	return m.Header.Kind
}

// Verb returns the kind as the matching AuthzVerb. A clone is a create.
func (m *Mutation) Verb() AuthzVerb {
	switch m.Kind() {
	case MutationKind_MUTATION_KIND_CREATE, MutationKind_MUTATION_KIND_CLONE:
		return AuthzVerb_AUTHZ_VERB_CREATE
	case MutationKind_MUTATION_KIND_UPDATE:
		return AuthzVerb_AUTHZ_VERB_UPDATE
	case MutationKind_MUTATION_KIND_DELETE:
		return AuthzVerb_AUTHZ_VERB_DELETE
	}
	return AuthzVerb_AUTHZ_VERB_UNSPECIFIED
}

func (m *Mutation) Type() CoreEntityType {
	if m == nil {
		return CoreEntityType_CORE_ENTITY_UNSPECIFIED
	}
	return m.Header.EntityType
}

func (m *Mutation) EntityID() uint64 {
	if m == nil {
		return 0
	}
	return m.Header.EntityID
}

func (m *Mutation) SourceID() (id uint64, ok bool) {
	if m.Kind() != MutationKind_MUTATION_KIND_CLONE {
		return 0, false
	}
	return m.Header.SourceID, true
}

// Entity returns the payload of a create, clone or update, and nil for a
// delete.
func (m *Mutation) Entity() *CoreEntity {
	if m == nil || !m.Body.Payload.Present {
		return nil
	}
	return &m.Body.Payload.Value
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

func CloneMutationOf(t CoreEntityType, id, source uint64, entity CoreEntity) Mutation {
	return mutationOf(MutationKind_MUTATION_KIND_CLONE, t, id, source, entity)
}

func UpdateMutationOf(t CoreEntityType, id uint64, entity CoreEntity) Mutation {
	return mutationOf(MutationKind_MUTATION_KIND_UPDATE, t, id, 0, entity)
}

// InstanceStatusMutationOf is the mutation that states a version of the
// status of an instance: a create for the first version and an update for a
// later one, of the entity the instance names.
func InstanceStatusMutationOf(version uint32, st InstanceStatus) Mutation {
	kind := MutationKind_MUTATION_KIND_UPDATE
	if version == 1 {
		kind = MutationKind_MUTATION_KIND_CREATE
	}
	m := mutationOf(kind, CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, st.InstanceID, 0, CoreEntity{Value: CoreEntityValueOneof{InstanceStatus: &st}})
	m.Header.Version = version
	return m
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

// NodeEnrollmentMutationOf is the mutation that states the request of a
// machine for enrolment: the create of its node, which states no id.
func NodeEnrollmentMutationOf(node Node) Mutation {
	node.ID = 0
	m := mutationOf(MutationKind_MUTATION_KIND_CREATE, CoreEntityType_CORE_ENTITY_NODE, 0, 0, CoreEntity{Value: CoreEntityValueOneof{Node: &node}})
	m.Header.Version = 1
	return m
}

// NodeReportMutationOf is the mutation that states the report of a node at a
// version: an update of the node as a whole.
func NodeReportMutationOf(version uint32, node Node) Mutation {
	m := mutationOf(MutationKind_MUTATION_KIND_UPDATE, CoreEntityType_CORE_ENTITY_NODE, node.ID, 0, CoreEntity{Value: CoreEntityValueOneof{Node: &node}})
	m.Header.Version = version
	return m
}

// NodeReportedStatusMutationOf is the mutation that states a version of the
// status a node states of its reconciliation: a create for the first version
// and an update for a later one.
func NodeReportedStatusMutationOf(version uint32, st NodeReportedStatus) Mutation {
	kind := MutationKind_MUTATION_KIND_UPDATE
	if version == 1 {
		kind = MutationKind_MUTATION_KIND_CREATE
	}
	m := mutationOf(kind, CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS, st.NodeID, 0, CoreEntity{Value: CoreEntityValueOneof{NodeReportedStatus: &st}})
	m.Header.Version = version
	return m
}

func DeleteMutationOf(t CoreEntityType, id uint64) Mutation {
	return Mutation{Header: MutationHeader{EntityType: t, Kind: MutationKind_MUTATION_KIND_DELETE, EntityID: id}}
}

// Author is who states a write: a user, a node, a service account or the
// root key, and for a user and a service account the session the write was
// made in. A node covers the primary.
type Author struct {
	Kind    AuthorKind
	ID      uint64
	Session Maybe[EventSession]
}

func UserAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_USER, ID: id}
}

func NodeAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_NODE, ID: id}
}

// RootKeyAuthor is the author of a write a request made with the root key
// of that id. The genesis block states id 0: it precedes the first root key.
func RootKeyAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_ROOT_KEY, ID: id}
}

// UserInviteAuthor is the author of the create of a user that follows the
// invite.
func UserInviteAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_USER_INVITE, ID: id}
}

// UserRecoveryAuthor is the author of the write that sets the new
// credentials of the user the recovery names.
func UserRecoveryAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_USER_RECOVERY, ID: id}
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

// NodeInviteAuthor is the author of the create of a node whose request for
// enrolment follows the invite.
func NodeInviteAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_NODE_INVITE, ID: id}
}

// AgentSessionInviteAuthor is the author of the create of an agent session
// that an agent requests with the invite.
func AgentSessionInviteAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_AGENT_SESSION_INVITE, ID: id}
}

// Open reports whether an agent requests another session with the invite
// at at: it is not revoked, at is before its expiry and it has made fewer
// requests than it may make.
func (i *AgentSessionInvite) Open(at time.Time) bool {
	return !i.RevokedAt.Present && at.Before(i.ExpiresAt) && (!i.MaxUses.Present || i.Uses < i.MaxUses.Value)
}

// ServiceAccountAuthor is the author of a write a workload makes as the
// service account its deployment runs as.
func ServiceAccountAuthor(id uint64) Author {
	return Author{Kind: AuthorKind_AUTHOR_KIND_SERVICE_ACCOUNT, ID: id}
}

func (a Author) InInstanceSession(id uint64) Author {
	a.Session = Some(EventSession{Value: EventSessionValueOneof{InstanceSession: &id}})
	return a
}

func (a Author) InUserSession(id uint64) Author {
	a.Session = Some(EventSession{Value: EventSessionValueOneof{UserSession: &id}})
	return a
}

func (a Author) InAgentSession(id uint64) Author {
	a.Session = Some(EventSession{Value: EventSessionValueOneof{AgentSession: &id}})
	return a
}

// User is the id of the user who wrote, or 0 when the author is not a user.
func (a Author) User() uint64 {
	if a.Kind != AuthorKind_AUTHOR_KIND_USER {
		return 0
	}
	return a.ID
}

// Header is the header of an event the author writes in a block of that
// time. No author states a time of its own yet: it is the time of the block.
func (a Author) Header(time int64) EventHeader {
	return EventHeader{AuthorKind: a.Kind, Author: a.ID, Session: a.Session, AuthorTime: time}
}

// Meta is the block without its events.
func (b *Block) Meta() BlockMeta {
	return BlockMeta{BlockSeq: b.BlockSeq, Epoch: b.Epoch, Time: b.Time, Seal: b.Seal}
}

func (h *EventHeader) AuthorOf() Author {
	return Author{Kind: h.AuthorKind, ID: h.Author, Session: h.Session}
}

func (a *WriteAuthorship) AuthorOf() Author {
	return Author{Kind: a.AuthorKind, ID: a.Author, Session: a.Session}
}

// User is the id of the user who made the write, or 0 when the author is
// not a user.
func (a *WriteAuthorship) User() uint64 {
	if a.AuthorKind != AuthorKind_AUTHOR_KIND_USER {
		return 0
	}
	return a.Author
}

// Events is the events of a block: those of the core stream, then those of
// the reported stream.
func (b *Block) Events() iter.Seq[*WriteEvent] {
	return func(yield func(*WriteEvent) bool) {
		for _, stream := range []*Maybe[StreamBlock]{&b.Core, &b.Reported} {
			for i := range stream.Value.Events {
				if !yield(&stream.Value.Events[i]) {
					return
				}
			}
		}
	}
}

// Mutations is every mutation of a block: those of the core stream, then
// those of the reported stream, each stream in the order it was written.
func (b *Block) Mutations() iter.Seq[*Mutation] {
	return func(yield func(*Mutation) bool) {
		for event := range b.Events() {
			for i := range event.Mutations {
				if !yield(&event.Mutations[i]) {
					return
				}
			}
		}
	}
}

// Has reports whether the block carries a mutation of the given type.
func (b *Block) Has(t CoreEntityType) bool {
	for m := range b.Mutations() {
		if m.Type() == t {
			return true
		}
	}
	return false
}

func Some[T any](v T) Maybe[T] { return Maybe[T]{Value: v, Present: true} }

// FromPtr is the value v points to, and absent for nil.
func FromPtr[T any](v *T) Maybe[T] {
	if v == nil {
		return Maybe[T]{}
	}
	return Some(*v)
}

func TimeOf(t time.Time) Maybe[time.Time] {
	if t.IsZero() {
		return Maybe[time.Time]{}
	}
	return Maybe[time.Time]{Value: t, Present: true}
}

// FillClusterSettingDefaults selects the literal default for every setting
// a stored document predates, so a document written before the setting
// existed still encodes. Every decode of a stored SystemConfig goes
// through it.
func FillClusterSettingDefaults(s *ClusterSettings) {
	fillBool := func(v *BoolSetting, def bool) {
		if v.Value.Value.Literal == nil && v.Value.Value.PlainValueRef == nil {
			d := def
			v.Value.Value.Literal = &d
		}
	}
	fillString := func(v *StringSetting, def string) {
		if v.Value.Value.Literal == nil && v.Value.Value.PlainValueRef == nil {
			d := def
			v.Value.Value.Literal = &d
		}
	}
	fillBool(&s.Auth.PasswordLoginEnabled, false)
	fillBool(&s.Auth.RequirePasskey, false)
	fillBool(&s.Archive.Enabled, false)
	fillString(&s.Archive.S3Path, DefaultArchiveS3Path)
}

const DefaultArchiveS3Path = "opendeploy/archive"

func (s AcmeIssuanceState) Open() bool {
	switch s {
	case AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED, AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED, AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY:
		return true
	}
	return false
}

// AcmeAttemptDeadline is how long an open ACME issuance attempt may go
// without a write before the primary fails it.
const AcmeAttemptDeadline = 5 * time.Minute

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

// Follows reports whether the transitions of the state let an attempt in
// the state s go to next.
func (s AcmeIssuanceState) Follows(next AcmeIssuanceState) bool {
	switch s {
	case AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED:
		return next == AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED || next == AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED || next == AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
	case AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED:
		return next == AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY || next == AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
	case AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY:
		return next == AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED || next == AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
	}
	return false
}

func (s AcmeIssuanceState) ServesAnswer() bool {
	return s == AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED || s == AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY
}

// SettingSecretRef is a secret a cluster setting names.
type SettingSecretRef struct {
	Field string
	Ref   Maybe[SecretRef]
}

func (s *ClusterSettings) SecretRefs() []SettingSecretRef {
	return []SettingSecretRef{
		{"HTTPS web TLS certificate", s.HttpsWeb.TlsCertPem},
		{"GitHub token", s.Repo.GithubToken},
		{"backup S3 secret access key", s.Backup.S3SecretAccessKey},
		{"large-assets S3 secret access key", s.LargeAssets.S3SecretAccessKey},
	}
}

// SettingPlainValueRef is a plain value a cluster setting names.
type SettingPlainValueRef struct {
	Field string
	Ref   *PlainValueRef
}

func (s *ClusterSettings) PlainValueRefs() []SettingPlainValueRef {
	return []SettingPlainValueRef{
		{"HTTP web enabled", s.HttpWeb.Enabled.Value.Value.PlainValueRef},
		{"HTTP web listen", s.HttpWeb.Listen.Value.Value.PlainValueRef},
		{"HTTPS web enabled", s.HttpsWeb.Enabled.Value.Value.PlainValueRef},
		{"HTTPS web listen", s.HttpsWeb.Listen.Value.Value.PlainValueRef},
		{"HTTPS web self-managed TLS", s.HttpsWeb.TlsSelfManaged.Value.Value.PlainValueRef},
		{"HTTPS web ACME hosts", s.HttpsWeb.AcmeHosts.Value.Value.PlainValueRef},
		{"HTTPS web ACME email", s.HttpsWeb.AcmeEmail.Value.Value.PlainValueRef},
		{"password login enabled", s.Auth.PasswordLoginEnabled.Value.Value.PlainValueRef},
		{"require passkey sign-in", s.Auth.RequirePasskey.Value.Value.PlainValueRef},
		{"cluster listen", s.Cluster.Listen.Value.Value.PlainValueRef},
		{"backup enabled", s.Backup.Enabled.Value.Value.PlainValueRef},
		{"backup S3 access key id", s.Backup.S3AccessKeyID.Value.Value.PlainValueRef},
		{"backup S3 bucket", s.Backup.S3Bucket.Value.Value.PlainValueRef},
		{"backup S3 path", s.Backup.S3Path.Value.Value.PlainValueRef},
		{"backup S3 region", s.Backup.S3Region.Value.Value.PlainValueRef},
		{"backup S3 endpoint", s.Backup.S3Endpoint.Value.Value.PlainValueRef},
		{"large-assets separate S3", s.LargeAssets.UseSeparateS3.Value.Value.PlainValueRef},
		{"large-assets S3 access key id", s.LargeAssets.S3AccessKeyID.Value.Value.PlainValueRef},
		{"large-assets S3 bucket", s.LargeAssets.S3Bucket.Value.Value.PlainValueRef},
		{"large-assets S3 path", s.LargeAssets.S3Path.Value.Value.PlainValueRef},
		{"large-assets S3 region", s.LargeAssets.S3Region.Value.Value.PlainValueRef},
		{"large-assets S3 endpoint", s.LargeAssets.S3Endpoint.Value.Value.PlainValueRef},
		{"large-assets keep local copy", s.LargeAssets.KeepLocalCopy.Value.Value.PlainValueRef},
		{"archive logs and metrics", s.Archive.Enabled.Value.Value.PlainValueRef},
		{"archive S3 path", s.Archive.S3Path.Value.Value.PlainValueRef},
	}
}

// Applied is a mutation as the store applied it, with the metadata the
// entity holds after it. The metadata of a delete is that of the write that
// deleted the entity.
type Applied struct {
	Mutation Mutation
	Metadata WriteMetadata
}

// BlockSeq is the number of the block that wrote the entity: what a write
// names as its expected_block_seq.
func (m *WriteMetadata) BlockSeq() int64 { return m.Acceptance.BlockSeq }

// DeploymentRecord is the version a write to a deployment made. The version
// that deletes a deployment holds no document.
func (a *Applied) DeploymentRecord() *DeploymentRecord {
	r := &DeploymentRecord{Metadata: a.Metadata, Deleted: a.Mutation.Kind() == MutationKind_MUTATION_KIND_DELETE}
	if e := a.Mutation.Entity(); e != nil && e.Value.Deployment != nil {
		r.Deployment = *e.Value.Deployment
	}
	r.Deployment.ID = a.Mutation.EntityID()
	return r
}

// EntityRow is an entity as a table holds it: the document and the metadata
// of the write that made it. ValueVersion is the version of the value a row
// of a secret, a plain value or an asset holds, and 0 for every other
// entity. Deleted marks the version that deletes a deployment, which holds
// no document.
type EntityRow struct {
	Type         CoreEntityType
	ID           uint64
	Entity       CoreEntity
	Metadata     WriteMetadata
	ValueVersion uint32
	Deleted      bool
}

// PlaceholderID names, in a write, the entity that the create at position of
// the same write makes: the create states no id, and a mutation of the write
// that refers to what it makes names this id.
func PlaceholderID(position int) uint64 { return 1<<52 + uint64(position) }

// DropRemovedFields drops the bytes a stored deployment holds of a field
// that a release removed: the key of an asset environment variable.
func (d *Deployment) DropRemovedFields() {
	container := d.Spec.Container()
	if container == nil {
		return
	}
	for _, v := range container.Runtime.EnvVars {
		if v.Value.Asset != nil {
			v.Value.Asset.unknownFields = nil
		}
	}
}

// DropRemovedFields drops the bytes a stored node holds of the fields that
// releases up to v0.0.643 wrote: the times of a request for enrolment, and
// whether the host addresses of the node were unknown.
func (n *Node) DropRemovedFields() {
	n.unknownFields = nil
	n.Reported.unknownFields = nil
}

// DropRemovedFields drops the bytes a stored node status holds of the
// version of the agent and of the runtime versions, which releases up to
// v0.0.643 wrote.
func (s *NodeObservedStatus) DropRemovedFields() {
	s.unknownFields = nil
}

// DropRemovedFields drops the bytes stored settings hold of the address of
// the enrolment listener, which releases up to v0.0.643 wrote.
func (c *SystemConfig) DropRemovedFields() {
	c.Settings.Cluster.unknownFields = nil
}

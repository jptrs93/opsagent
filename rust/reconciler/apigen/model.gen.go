// Forked from cleanproto output. Maintained locally for the reconciler.

package apigen

import (
	"encoding/json"
	"time"
)

type FilePermission int32

const (
	FilePermission_FILE_PERMISSION_UNSPECIFIED  FilePermission = 0
	FilePermission_FILE_PERMISSION_READ_WRITE   FilePermission = 1
	FilePermission_FILE_PERMISSION_READ_ONLY    FilePermission = 2
	FilePermission_FILE_PERMISSION_READ_EXECUTE FilePermission = 3
)

type ContainerUpgradeStrategy int32

const (
	ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_UNSPECIFIED ContainerUpgradeStrategy = 0
	ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE    ContainerUpgradeStrategy = 1
	ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER    ContainerUpgradeStrategy = 2
)

type NetworkingMode int32

const (
	NetworkingMode_NETWORKING_MODE_UNSPECIFIED NetworkingMode = 0
	NetworkingMode_NETWORKING_MODE_VIRTUAL     NetworkingMode = 1
	NetworkingMode_NETWORKING_MODE_HOST        NetworkingMode = 2
)

type PortForwardProtocol int32

const (
	PortForwardProtocol_PORT_FORWARD_PROTOCOL_UNSPECIFIED PortForwardProtocol = 0
	PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP         PortForwardProtocol = 1
	PortForwardProtocol_PORT_FORWARD_PROTOCOL_UDP         PortForwardProtocol = 2
)

type IpFilterMode int32

const (
	IpFilterMode_IP_FILTER_MODE_UNSPECIFIED IpFilterMode = 0
	IpFilterMode_IP_FILTER_MODE_ALLOW       IpFilterMode = 1
	IpFilterMode_IP_FILTER_MODE_DENY        IpFilterMode = 2
)

type HttpBackendProtocol int32

const (
	HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_UNSPECIFIED HttpBackendProtocol = 0
	HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_H2C         HttpBackendProtocol = 1
	HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1       HttpBackendProtocol = 2
)

type AcmeChallenge int32

const (
	AcmeChallenge_ACME_CHALLENGE_UNSPECIFIED AcmeChallenge = 0
	AcmeChallenge_ACME_CHALLENGE_HTTP_01     AcmeChallenge = 1
	AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01 AcmeChallenge = 2
)

type RunningStatus int32

const (
	RunningStatus_RUNNING_STATUS_UNSPECIFIED   RunningStatus = 0
	RunningStatus_RUNNING_STATUS_NO_DEPLOYMENT RunningStatus = 1
	RunningStatus_RUNNING_STATUS_RUNNING       RunningStatus = 2
	RunningStatus_RUNNING_STATUS_STOPPED       RunningStatus = 3
	RunningStatus_RUNNING_STATUS_STARTING      RunningStatus = 4
	RunningStatus_RUNNING_STATUS_CRASHED       RunningStatus = 5
)

// CrashReason is set on a CRASHED status the agent caused, by ending the
// container itself or by failing to start it, and on one the kernel caused by
// an OOM kill. A container that exited on its own has none: its exit_code
// says how it ended.
type CrashReason int32

const (
	CrashReason_CRASH_REASON_UNSPECIFIED               CrashReason = 0
	CrashReason_CRASH_REASON_NETWORK_RECOVERY_FAILED   CrashReason = 1
	CrashReason_CRASH_REASON_NETWORK_PUBLISH_FAILED    CrashReason = 2
	CrashReason_CRASH_REASON_READINESS_LISTENER_FAILED CrashReason = 3
	CrashReason_CRASH_REASON_READINESS_TIMED_OUT       CrashReason = 4
	CrashReason_CRASH_REASON_START_FAILED              CrashReason = 5
	CrashReason_CRASH_REASON_OOM_KILLED                CrashReason = 6
	CrashReason_CRASH_REASON_NODE_OUT_OF_MEMORY        CrashReason = 7
	CrashReason_CRASH_REASON_DEVICE_UNAVAILABLE        CrashReason = 8
)

// PreparationStatus is the rollup across both preparation stages and gates
// runner start. It is derived from InputsStatus and ImageStatus by
// PreparerStatus.Rollup() and never stored or sent.
type PreparationStatus int32

const (
	PreparationStatus_PREPARATION_STATUS_UNSPECIFIED PreparationStatus = 0
	PreparationStatus_PREPARATION_STATUS_PREPARING   PreparationStatus = 1
	PreparationStatus_PREPARATION_STATUS_DOWNLOADING PreparationStatus = 2
	PreparationStatus_PREPARATION_STATUS_READY       PreparationStatus = 3
	PreparationStatus_PREPARATION_STATUS_FAILED      PreparationStatus = 4
	PreparationStatus_PREPARATION_STATUS_PULLING     PreparationStatus = 5
)

// InputsStatus is stage 1: resolving the assets, secrets, and plain values the
// workload needs at spawn.
type InputsStatus int32

const (
	InputsStatus_INPUTS_STATUS_UNSPECIFIED InputsStatus = 0
	InputsStatus_INPUTS_STATUS_RESOLVING   InputsStatus = 1
	InputsStatus_INPUTS_STATUS_READY       InputsStatus = 2
	InputsStatus_INPUTS_STATUS_FAILED      InputsStatus = 3
)

// ImageStatus is stage 2: producing the runtime artifact. The self-deployment
// reaches DOWNLOADING and READY for an executable rather than an image.
type ImageStatus int32

const (
	ImageStatus_IMAGE_STATUS_UNSPECIFIED ImageStatus = 0
	ImageStatus_IMAGE_STATUS_BUILDING    ImageStatus = 1
	ImageStatus_IMAGE_STATUS_PULLING     ImageStatus = 2
	ImageStatus_IMAGE_STATUS_DOWNLOADING ImageStatus = 3
	ImageStatus_IMAGE_STATUS_READY       ImageStatus = 4
	ImageStatus_IMAGE_STATUS_FAILED      ImageStatus = 5
)

// InstanceTarget is the primary-controlled desired state of one
// placement. The three RUN_* states are identical to the node: all three mean
// run this placement. They differ only in what the network state derives from
// them. Exactly one placement per (deployment, ordinal) is RUN_SERVING.
// PENDING is an instance its node has no room for: it holds nothing, no node
// receives it, and the scheduler gives it a RUN_* state once it fits.
type InstanceTarget int32

const (
	InstanceTarget_INSTANCE_TARGET_RUN_SERVING  InstanceTarget = 0
	InstanceTarget_INSTANCE_TARGET_TERMINATE    InstanceTarget = 1
	InstanceTarget_INSTANCE_TARGET_FINALIZED    InstanceTarget = 2
	InstanceTarget_INSTANCE_TARGET_RUN_STANDBY  InstanceTarget = 3
	InstanceTarget_INSTANCE_TARGET_RUN_DRAINING InstanceTarget = 4
	InstanceTarget_INSTANCE_TARGET_PENDING      InstanceTarget = 5
)

// PendingResource is the resource a PENDING instance waits for.
type PendingResource int32

// InstanceEnding is how a FINALIZED instance ended.
type InstanceEnding int32

type CertificateCheckResult int32

const (
	CertificateCheckResult_CERTIFICATE_CHECK_RESULT_UNSPECIFIED CertificateCheckResult = 0
	CertificateCheckResult_CERTIFICATE_CHECK_RESULT_OK          CertificateCheckResult = 1
	// The value is not a PEM certificate followed or preceded by its key.
	CertificateCheckResult_CERTIFICATE_CHECK_RESULT_NOT_A_CERTIFICATE_AND_KEY CertificateCheckResult = 2
	CertificateCheckResult_CERTIFICATE_CHECK_RESULT_HOSTNAME_NOT_COVERED      CertificateCheckResult = 3
	CertificateCheckResult_CERTIFICATE_CHECK_RESULT_EXPIRED                   CertificateCheckResult = 4
)

// LawLevel is what a law reads, which is part of its identity.
type LawLevel int32

// LawOwnerKind is the kind of what declares a law: the letter of its tag in
// the data model.
type LawOwnerKind int32

// LawKind tells a written law from the laws a key, a reference and a
// transitions block imply.
type LawKind int32

type PathStepKind int32

type MalformedReason int32

// GroupRule is a rule of an operation group: what the group allows beyond
// the laws of the state. Rules 1 to 19 are of the group of entity writes,
// rules from 20 are of the move groups, and each later group has a range of
// its own.
type GroupRule int32

// The requested action in a refusal. Rules use the permission enum of their resource.
type AuthzVerb int32

type AuthzEntityKind int32

type CpuArchitecture int32

const (
	CpuArchitecture_CPU_ARCHITECTURE_UNSPECIFIED CpuArchitecture = 0
	CpuArchitecture_CPU_ARCHITECTURE_AMD64       CpuArchitecture = 1
	CpuArchitecture_CPU_ARCHITECTURE_ARM64       CpuArchitecture = 2
)

type DeviceKind int32

const (
	DeviceKind_DEVICE_KIND_UNSPECIFIED DeviceKind = 0
	DeviceKind_DEVICE_KIND_NVIDIA_GPU  DeviceKind = 1
)

type EndpointState int32

const (
	EndpointState_ENDPOINT_STATE_UNSPECIFIED EndpointState = 0
	EndpointState_ENDPOINT_STATE_READY       EndpointState = 1
	EndpointState_ENDPOINT_STATE_DRAINING    EndpointState = 2
	EndpointState_ENDPOINT_STATE_DOWN        EndpointState = 3
)

type IngressKind int32

const (
	IngressKind_INGRESS_KIND_UNSPECIFIED     IngressKind = 0
	IngressKind_INGRESS_KIND_TLS_PASSTHROUGH IngressKind = 1
	IngressKind_INGRESS_KIND_HTTPS           IngressKind = 2
)

type NetProtocol int32

const (
	NetProtocol_NET_PROTOCOL_UNSPECIFIED NetProtocol = 0
	NetProtocol_NET_PROTOCOL_TCP         NetProtocol = 1
	NetProtocol_NET_PROTOCOL_UDP         NetProtocol = 2
)

// SshKeysMode is how the keys of a profile stand beside the keys an account
// holds in its own ~/.ssh/authorized_keys.
type SshKeysMode int32

const (
	SshKeysMode_SSH_KEYS_MODE_UNSPECIFIED SshKeysMode = 0
	// The keys of the profile are accepted beside the account's own keys.
	SshKeysMode_SSH_KEYS_MODE_ADDED SshKeysMode = 1
	// The keys of the profile are the only keys sshd accepts, and an account
	// the profile does not list accepts none.
	SshKeysMode_SSH_KEYS_MODE_EXACT SshKeysMode = 2
)

type AcmeIssuanceState int32

const (
	AcmeIssuanceState_ACME_ISSUANCE_STATE_UNSPECIFIED      AcmeIssuanceState = 0
	AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED        AcmeIssuanceState = 1
	AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_POSTED AcmeIssuanceState = 2
	AcmeIssuanceState_ACME_ISSUANCE_STATE_CHALLENGE_READY  AcmeIssuanceState = 3
	AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED           AcmeIssuanceState = 4
	AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED           AcmeIssuanceState = 5
)

// AuthorKind is who can author a write. A node covers the primary. An invite
// authors the create of the user that follows it, and a recovery the write
// that sets the new credentials of its user. A node invite authors the
// create of the node whose request for enrolment follows it. An agent
// session invite authors the create of the agent session an agent requests
// with it.
type AuthorKind int32

// OperationGroup names the pathway of a write. A group is a definition of
// the combinations of mutations it allows, and one implementation that
// checks a write against it. Its number is an input of the hash of an event,
// so it does not change.
type OperationGroup int32

const (
	// No group is stated: a write of an endpoint that is not a group, a write
	// the primary authors, and every write before groups.
	OperationGroup_OPERATION_GROUP_UNSPECIFIED OperationGroup = 0
	// Any number of creates, updates and deletes of separate entities, each of
	// an entity type and a kind the group takes.
	OperationGroup_OPERATION_GROUP_ENTITY_WRITES OperationGroup = 1
	// The move of a deployment to another space: the clone, the update of
	// every deployment and network policy that names the source, and the
	// delete of the source.
	OperationGroup_OPERATION_GROUP_DEPLOYMENT_MOVE OperationGroup = 2
	// The move of a plain value to another space: the clone, the update of
	// every deployment that pins the source, and the delete of the source.
	OperationGroup_OPERATION_GROUP_PLAIN_VALUE_MOVE OperationGroup = 3
	// The move of an asset to another space, as the move of a plain value.
	OperationGroup_OPERATION_GROUP_ASSET_MOVE OperationGroup = 4
	// The statuses a node states of instances it runs: any number of versions
	// of the status of any number of instances, those of one instance in order
	// of version.
	OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES OperationGroup = 5
	// The failure of an ACME issuance attempt on the primary's decision: one
	// update of the attempt that closes it as failed.
	OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_FAILURE OperationGroup = 6
	// A report a node states of an ACME issuance attempt that names it: one
	// update of the attempt that posts its challenge, adds the ready entry of
	// the node, or closes it as failed.
	OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT OperationGroup = 7
	// The certificate the initiator of an ACME issuance attempt obtained: the
	// internal secret of the hostname, created or given another value, and an
	// update of the attempt that closes it as issued with that certificate.
	OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_CERTIFICATE OperationGroup = 8
	// The request of a machine for enrolment, which a node invite authors:
	// one create of a node in the status enrolment requested. The primary
	// counts the node against the invite in its own event of the same block.
	OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST OperationGroup = 9
	// A secret with a value its author states: one create or one update of a
	// secret that states its value, which the primary seals, and any updates
	// of deployments made with it, which can pin the value version the write
	// makes.
	OperationGroup_OPERATION_GROUP_SECRET_VALUE OperationGroup = 10
	// The place of secrets: updates of secrets that state no value. Each
	// changes the key or the directory of its secret, and the secret keeps
	// the value it has.
	OperationGroup_OPERATION_GROUP_SECRET_PLACEMENT OperationGroup = 11
	// The move of a secret to another space: the clone of the secret, which
	// states no value and no sealed value, the update of each deployment that
	// names the secret, and the delete of the secret. The primary seals the
	// value again for the clone.
	OperationGroup_OPERATION_GROUP_SECRET_MOVE OperationGroup = 12
	// Updates of entities stated as a viewer holds them: without the fields
	// that no viewer receives, which the primary carries from the entity it
	// holds. It takes the update of a user, a user invite, a user recovery, a
	// node invite, an agent session invite, a user session and an agent
	// session, and each changes what its type lets its author change.
	OperationGroup_OPERATION_GROUP_VIEWED_UPDATES OperationGroup = 13
	// The approval or the rejection of a user. An approval is the update of
	// one locked user, stated as a viewer holds it, that makes the user
	// active, and the creates of the grants given with the approval, each of
	// which selects that user alone. A rejection is the update of one user
	// who followed an invite and was not approved, to the rejected status,
	// and nothing else.
	OperationGroup_OPERATION_GROUP_USER_APPROVAL OperationGroup = 14
	// The report of a node: one update of the node of its author that states
	// what the node reads of itself, its underlay address, its WireGuard
	// public key, its host addresses, its architecture, its capacity and the
	// release of its agent, and changes nothing else.
	OperationGroup_OPERATION_GROUP_NODE_REPORT OperationGroup = 15
	// The status a node states of its reconciliation: one create or one
	// update of the reported status of the node of its author.
	OperationGroup_OPERATION_GROUP_NODE_STATUS OperationGroup = 16
	// The session of an instance that runs as a service account: one create
	// of an instance session, which the node of the instance states.
	OperationGroup_OPERATION_GROUP_INSTANCE_SESSION OperationGroup = 17
	// The request of an agent for a session of a user, which an agent session
	// invite of that user authors: one create of an agent session in the
	// status pending. The primary counts the request against the invite, and
	// rejects the requests of the user that have expired, in its own event of
	// the same block.
	OperationGroup_OPERATION_GROUP_AGENT_SESSION_REQUEST OperationGroup = 18
)

type MutationKind int32

const (
	MutationKind_MUTATION_KIND_UNSPECIFIED MutationKind = 0
	MutationKind_MUTATION_KIND_CREATE      MutationKind = 1
	MutationKind_MUTATION_KIND_UPDATE      MutationKind = 2
	MutationKind_MUTATION_KIND_DELETE      MutationKind = 3
	MutationKind_MUTATION_KIND_CLONE       MutationKind = 5
)

type CoreEntityType int32

const (
	CoreEntityType_CORE_ENTITY_SECRET CoreEntityType = 4
	// 14 was the global rule.
	CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT CoreEntityType = 27
	CoreEntityType_CORE_ENTITY_INSTANCE_SESSION      CoreEntityType = 34
)

type IPv4Address struct {
	unknownFields []byte
	Octets        []byte `json:"octets"`
}

type IPv6Address struct {
	unknownFields []byte
	Octets        []byte `json:"octets"`
}

type IpAddress struct {
	unknownFields []byte
	Value         IpAddressValueOneof `json:"value"`
}

type IPv4Prefix struct {
	unknownFields []byte
	Address       IPv4Address `json:"address"`
	PrefixLength  uint32      `json:"prefix_length"`
}

type IPv6Prefix struct {
	unknownFields []byte
	Address       IPv6Address `json:"address"`
	PrefixLength  uint32      `json:"prefix_length"`
}

type IpPrefix struct {
	unknownFields []byte
	Value         IpPrefixValueOneof `json:"value"`
}

// SecretRef pins one immutable value of a secret: the entity id and the value
// version of the write that set it. PlainValueRef and AssetRef do the same.
type SecretRef struct {
	unknownFields []byte
	SecretID      uint64 `json:"secret_id"`
	Version       uint32 `json:"version"`
}

type PlainValueRef struct {
	unknownFields []byte
	PlainValueID  uint64 `json:"plain_value_id"`
	Version       uint32 `json:"version"`
}

type AssetRef struct {
	unknownFields []byte
	AssetID       uint64 `json:"asset_id"`
	Version       uint32 `json:"version"`
}

type Deployment struct {
	unknownFields []byte
	ID            uint64         `json:"id"`
	Name          string         `json:"name,omitempty"`
	SpaceID       uint64         `json:"space_id"`
	Spec          DeploymentSpec `json:"spec"`
	Scheduling    Scheduling     `json:"scheduling"`
	VolumeID      Maybe[uint64]  `json:"volume_id,omitzero"`
}

type DeploymentSpec struct {
	unknownFields []byte
	Workload      Workload         `json:"workload"`
	Networking    NetworkingConfig `json:"networking"`
	// The service account the workload acts on the cluster as. Absent: the
	// workload is given no session.
	ServiceAccount Maybe[uint64] `json:"service_account,omitzero"`
}

type Workload struct {
	unknownFields []byte
	Value         WorkloadValueOneof `json:"value"`
}

type ContainerSpec struct {
	unknownFields   []byte
	Source          ContainerSource                 `json:"source"`
	Runtime         ContainerRuntime                `json:"runtime"`
	Version         string                          `json:"version,omitempty"`
	UpgradeStrategy ContainerUpgradeStrategy        `json:"upgrade_strategy"`
	ReadinessSignal Maybe[ContainerReadinessSignal] `json:"readiness_signal,omitzero"`
}

type ContainerSource struct {
	unknownFields []byte
	Value         ContainerSourceValueOneof `json:"value"`
}

type NixImageBuild struct {
	unknownFields []byte
	Repo          string `json:"repo,omitempty"`
	Flake         string `json:"flake,omitempty"`
	Target        string `json:"target,omitempty"`
}

type RemoteImage struct {
	unknownFields []byte
	Image         string `json:"image,omitempty"`
}

type ContainerRuntime struct {
	unknownFields         []byte
	User                  string                    `json:"user,omitempty"`
	EnvVars               map[string]EnvVar         `json:"env_vars,omitempty"`
	OverrideCommand       []string                  `json:"override_command,omitempty"`
	OverrideWorkingDir    string                    `json:"override_working_dir,omitempty"`
	DefaultVolume         DefaultVolumeMount        `json:"default_volume"`
	CrossDeploymentMounts []CrossDeploymentMount    `json:"cross_deployment_mounts,omitempty"`
	Mounts                []HostMount               `json:"mounts,omitempty"`
	AssetMounts           []AssetMount              `json:"asset_mounts,omitempty"`
	DevShmSizeKb          Maybe[uint32]             `json:"dev_shm_size_kb,omitzero"`
	FileDescriptorLimit   Maybe[uint32]             `json:"file_descriptor_limit,omitzero"`
	Resources             Maybe[ContainerResources] `json:"resources,omitzero"`
}

// ContainerResources is what an instance reserves and is limited to. Each
// field is optional, and a runtime with no field states no resources message.
type ContainerResources struct {
	unknownFields  []byte
	MemoryBytes    Maybe[uint64]   `json:"memory_bytes,omitzero"`
	CpuMillis      Maybe[uint32]   `json:"cpu_millis,omitzero"`
	CpuLimitMillis Maybe[uint32]   `json:"cpu_limit_millis,omitzero"`
	Devices        []DeviceRequest `json:"devices,omitempty"`
}

type DeviceRequest struct {
	unknownFields []byte
	Kind          DeviceKind `json:"kind"`
	Count         uint32     `json:"count"`
}

type EnvVar struct {
	unknownFields []byte
	Value         EnvVarValueOneof `json:"value"`
}

type LiteralEnv struct {
	unknownFields []byte
	Value         string `json:"value,omitempty"`
}

type SecretEnv struct {
	unknownFields []byte
	Secret        SecretRef `json:"secret"`
}

type PlainValueEnv struct {
	unknownFields []byte
	PlainValue    PlainValueRef `json:"plain_value"`
}

type AssetEnv struct {
	unknownFields []byte
	Asset         AssetRef `json:"asset"`
}

// AddressEnv resolves to a virtual deployment's ordinal-zero stable inbound
// address. Both fields are set so a node derives it without deployment state.
type AddressEnv struct {
	unknownFields []byte
	DeploymentID  uint64 `json:"deployment_id"`
	SpaceID       uint64 `json:"space_id"`
}

type DefaultVolumeMount struct {
	unknownFields []byte
	ContainerPath string `json:"container_path,omitempty"`
	Disabled      bool   `json:"disabled"`
}

type CrossDeploymentMount struct {
	unknownFields []byte
	DeploymentID  uint64         `json:"deployment_id"`
	ContainerPath string         `json:"container_path,omitempty"`
	Permission    FilePermission `json:"permission"`
}

type HostMount struct {
	unknownFields []byte
	HostPath      string         `json:"host_path,omitempty"`
	ContainerPath string         `json:"container_path,omitempty"`
	Permission    FilePermission `json:"permission"`
}

type AssetMount struct {
	unknownFields []byte
	Asset         AssetRef       `json:"asset"`
	ContainerPath string         `json:"container_path,omitempty"`
	Permission    FilePermission `json:"permission"`
}

type ContainerReadinessSignal struct {
	unknownFields  []byte
	TimeoutSeconds Maybe[uint32] `json:"timeout_seconds,omitzero"`
}

type NetworkingConfig struct {
	unknownFields  []byte
	Mode           NetworkingMode `json:"mode"`
	PortForwarding []PortForward  `json:"port_forwarding,omitempty"`
	Ingress        []Ingress      `json:"ingress,omitempty"`
}

type PortForward struct {
	unknownFields []byte
	Protocol      PortForwardProtocol `json:"protocol"`
	HostPort      uint32              `json:"host_port"`
	ContainerPort uint32              `json:"container_port"`
	IpFilter      []IpFilter          `json:"ip_filter,omitempty"`
}

type IpFilter struct {
	unknownFields []byte
	Mode          IpFilterMode `json:"mode"`
	Prefix        IpPrefix     `json:"prefix"`
}

// Ingress is a public route declared by a workload. listen says where it is
// published; empty publishes on every host address of the scheduled node.
type Ingress struct {
	unknownFields []byte
	Hostname      string          `json:"hostname,omitempty"`
	Listen        []IngressListen `json:"listen,omitempty"`
	Config        IngressConfig   `json:"config"`
}

// IngressListen selects (node, host address) pairs. An absent node means the
// scheduled node; an empty address list means every address of any family.
type IngressListen struct {
	unknownFields []byte
	Node          Maybe[IngressNode] `json:"node,omitzero"`
	Addresses     []IpPrefix         `json:"addresses,omitempty"`
}

type IngressNode struct {
	unknownFields []byte
	Value         IngressNodeValueOneof `json:"value"`
}

type AnyNode struct {
	unknownFields []byte
}

type SpecificNode struct {
	unknownFields []byte
	NodeID        uint64 `json:"node_id"`
}

type IngressConfig struct {
	unknownFields []byte
	Value         IngressConfigValueOneof `json:"value"`
}

// TlsPassthroughConfig forwards a TLS connection by SNI without terminating
// it. An absent host_port is 443.
type TlsPassthroughConfig struct {
	unknownFields []byte
	HostPort      Maybe[uint32] `json:"host_port,omitzero"`
	ContainerPort uint32        `json:"container_port"`
}

type HttpsConfig struct {
	unknownFields       []byte
	ContainerPort       uint32              `json:"container_port"`
	PathPrefix          string              `json:"path_prefix,omitempty"`
	StripPrefix         bool                `json:"strip_prefix"`
	BackendProtocol     HttpBackendProtocol `json:"backend_protocol"`
	MaxRequestBodyBytes Maybe[uint64]       `json:"max_request_body_bytes,omitzero"`
	FlushIntervalMs     Maybe[uint32]       `json:"flush_interval_ms,omitzero"`
	CertSource          Maybe[CertSource]   `json:"cert_source,omitzero"`
}

type CertSource struct {
	unknownFields []byte
	Value         CertSourceValueOneof `json:"value"`
}

type AcmeCertSource struct {
	unknownFields []byte
	Challenge     AcmeChallenge `json:"challenge"`
}

type SecretCertSource struct {
	unknownFields []byte
	Secret        SecretRef `json:"secret"`
}

// Scheduling is where and whether a deployment runs. restart_generation
// counts operator restarts: a restart is a write that bumps it and changes
// nothing else.
type Scheduling struct {
	unknownFields     []byte
	Running           bool      `json:"running"`
	Placement         Placement `json:"placement"`
	RestartGeneration uint32    `json:"restart_generation"`
}

type Placement struct {
	unknownFields []byte
	Value         PlacementValueOneof `json:"value"`
}

// DedicatedNodesScheduling runs one instance on each hand-picked node. One
// node is accepted until multi-node deployments land.
type DedicatedNodesScheduling struct {
	unknownFields []byte
	Nodes         []uint64 `json:"nodes,omitempty"`
}

// Instance is one placement of a deployment ordinal on a node,
// pinned to one deployment version.
type Instance struct {
	unknownFields   []byte
	ID              uint64          `json:"id"`
	NodeID          uint64          `json:"node_id"`
	InstanceOrdinal uint32          `json:"instance_ordinal"`
	State           InstanceTarget  `json:"state"`
	Deployment      DeploymentRef   `json:"deployment"`
	PendingResource PendingResource `json:"pending_resource"`
	Ending          InstanceEnding  `json:"ending"`
}

type DeploymentRef struct {
	unknownFields []byte
	DeploymentID  uint64 `json:"deployment_id"`
	Version       uint32 `json:"version"`
}

// InstanceStatus is the newest observation of one placement.
// updated_at is the time the owning node observed it: max(now, prev + 1ns).
// It orders nothing. A status is a version of the statuses of its instance.
// A half that nothing has reported yet is absent.
type InstanceStatus struct {
	unknownFields []byte
	InstanceID    uint64                `json:"instance_id"`
	UpdatedAt     Maybe[time.Time]      `json:"updated_at,omitzero"`
	Preparer      Maybe[PreparerStatus] `json:"preparer,omitzero"`
	Runner        Maybe[RunnerStatus]   `json:"runner,omitzero"`
}

type PreparerStatus struct {
	unknownFields []byte
	Artifact      string             `json:"artifact,omitempty"`
	Inputs        InputsStatus       `json:"inputs"`
	Image         Maybe[ImageStatus] `json:"image,omitzero"`
}

type RunnerStatus struct {
	unknownFields    []byte
	RunningPid       Maybe[uint32]    `json:"running_pid,omitzero"`
	RunningArtifact  string           `json:"running_artifact,omitempty"`
	Status           RunningStatus    `json:"status"`
	NumberOfRestarts uint32           `json:"number_of_restarts"`
	LastRestartAt    Maybe[time.Time] `json:"last_restart_at,omitzero"`
	ExitCode         Maybe[int32]     `json:"exit_code,omitzero"`
	CrashReason      CrashReason      `json:"crash_reason"`
	Devices          []string         `json:"devices,omitempty"`
}

// DeploymentRecord is one version of a deployment with the metadata of the
// write that made it. It stays inside the primary and in the assignment a
// node receives; a response carries a DeploymentWrapper. The version that
// deletes a deployment is deleted and holds the id alone.
type DeploymentRecord struct {
	unknownFields []byte
	Deployment    Deployment    `json:"deployment"`
	Metadata      WriteMetadata `json:"metadata"`
	Deleted       bool          `json:"deleted"`
}

// Secret is one stored version. sealed reaches only the replica class of the
// event stream.
type Secret struct {
	unknownFields []byte
	ID            uint64              `json:"id"`
	Fs            SecretFs            `json:"fs"`
	SpaceID       uint64              `json:"space_id"`
	Sealed        Maybe[SealedSecret] `json:"sealed,omitzero"`
	// value is the value a write states. The primary seals it into sealed
	// before the write is logged, so no stored secret holds it. A write of
	// the group of secret values states it, and so does a write of the
	// certificate of an ACME attempt.
	Value []byte `json:"value"`
}

type SecretFs struct {
	unknownFields []byte
	Key           string        `json:"key,omitempty"`
	DirectoryID   Maybe[uint64] `json:"directory_id,omitzero"`
}

type SealedSecret struct {
	unknownFields []byte
	SmkVersion    uint32 `json:"smk_version"`
	Ciphertext    []byte `json:"ciphertext"`
	Nonce         []byte `json:"nonce"`
}

// EntityRef names one entity by its type and id.
type EntityRef struct {
	unknownFields []byte
	EntityType    CoreEntityType `json:"entity_type"`
	EntityID      uint64         `json:"entity_id"`
}

// WriteRequest is one write: the mutations are applied in one event of the
// caller, all of them or none. The operation group names the pathway that
// checks the write, and the mutations are a combination the group allows.
// Each mutation states the whole entity it leaves and the version it makes,
// which is the one after the version the entity is at. A create states id 0
// and version 1. A mutation that names an entity the same write creates
// names it by the placeholder of the create: 2^52 plus the position of the
// create in the write.
type WriteRequest struct {
	unknownFields    []byte
	Mutations        []Mutation     `json:"mutations,omitempty"`
	OperationGroupID OperationGroup `json:"operation_group_id"`
}

// LawIdentity is the identity of a law of the data model, as numbers:
// <module>.<level>.<Owner>@<owner tag>.<law tag>. n is the tag of a written
// law, the tag of the field for an exists law, and 0 for a key or a
// transitions law.
type LawIdentity struct {
	unknownFields []byte
	Module        uint32       `json:"module"`
	Level         LawLevel     `json:"level"`
	Owner         LawOwnerKind `json:"owner"`
	OwnerN        uint32       `json:"owner_n"`
	Kind          LawKind      `json:"kind"`
	N             uint32       `json:"n"`
}

type PathStep struct {
	unknownFields []byte
	Kind          PathStepKind `json:"kind"`
	N             uint64       `json:"n"`
	Key           []byte       `json:"key"`
}

// Path is where a value sits in the entity of a mutation, as the data model
// states the entity. It names nothing in stored state.
type Path struct {
	unknownFields []byte
	Steps         []PathStep `json:"steps,omitempty"`
}

// Violation is a law that a write breaks, with the paths to the values that
// break it. A law that failed because of a mutation it does not bind has no
// path.
type Violation struct {
	unknownFields []byte
	Law           LawIdentity `json:"law"`
	Paths         []Path      `json:"paths,omitempty"`
}

type MutationViolations struct {
	unknownFields []byte
	Violations    []Violation `json:"violations,omitempty"`
}

// OperationError is why a write was refused. It is of one class: the first
// of the order below that has anything.
type OperationError struct {
	unknownFields []byte
	Rejection     OperationRejection `json:"rejection"`
}

type OperationRejection struct {
	unknownFields []byte
	Value         OperationRejectionValueOneof `json:"value"`
}

// MutationPaths names a mutation of the write by its position, and paths
// into its entity.
type MutationPaths struct {
	unknownFields []byte
	Mutation      uint32 `json:"mutation"`
	Paths         []Path `json:"paths,omitempty"`
}

// Malformed: the request is not an operation.
type Malformed struct {
	unknownFields []byte
	Reason        MalformedReason `json:"reason"`
	At            []MutationPaths `json:"at,omitempty"`
}

// GroupRejection: the write is not an operation its group allows. entities
// is the stored entities that stand in the way, which no other class names.
type GroupRejection struct {
	unknownFields []byte
	Group         OperationGroup `json:"group"`
	Rule          GroupRule      `json:"rule"`
	Mutations     []uint32       `json:"mutations,omitempty"`
	Entities      []EntityRef    `json:"entities,omitempty"`
}

// AccessRejection: the author does not hold a permission, or an entity that
// the write names or adds a reference to does not exist. It does not say
// which of the two.
type AccessRejection struct {
	unknownFields []byte
	Items         []AccessRejectionItem `json:"items,omitempty"`
}

type AccessRejectionItem struct {
	unknownFields []byte
	Mutation      uint32          `json:"mutation"`
	Paths         []Path          `json:"paths,omitempty"`
	Verb          AuthzVerb       `json:"verb"`
	Kind          AuthzEntityKind `json:"kind"`
}

// Stale: an entity is not at the version before the one stated.
type Stale struct {
	unknownFields []byte
	Mutations     []uint32 `json:"mutations,omitempty"`
}

// LawViolations: the laws the write breaks, a list for each mutation in the
// order of the write. truncated says the check stopped before every law
// was checked: the entity and global laws are checked only when no value
// and no instance law is broken.
type LawViolations struct {
	unknownFields []byte
	Mutations     []MutationViolations `json:"mutations,omitempty"`
	Truncated     bool                 `json:"truncated"`
}

// NodeCapacity is what a machine has, as the node reads it.
type NodeCapacity struct {
	unknownFields []byte
	CpuCount      uint32       `json:"cpu_count"`
	MemoryBytes   uint64       `json:"memory_bytes"`
	DiskBytes     uint64       `json:"disk_bytes"`
	Devices       []NodeDevice `json:"devices,omitempty"`
}

type NodeDevice struct {
	unknownFields []byte
	Kind          DeviceKind    `json:"kind"`
	ID            string        `json:"id,omitempty"`
	Model         string        `json:"model,omitempty"`
	MemoryBytes   Maybe[uint64] `json:"memory_bytes,omitzero"`
}

// NodeReportedStatus is what a node states of its reconciliation. The node
// writes it once every part has an outcome, applied or failed, and writes
// none while a part is in progress.
type NodeReportedStatus struct {
	unknownFields []byte
	NodeID        uint64 `json:"node_id"`
	// The version of its Node the node finished reconciling.
	NodeVersion uint32 `json:"node_version"`
	// The profile the node applied to its machine. Absent while it applies
	// none.
	Profile Maybe[AppliedProfile] `json:"profile,omitzero"`
	// The parts that failed at those versions.
	Failures ReconcileFailures `json:"failures,omitzero"`
	// The proxy of the node. Absent on a node that is to run none.
	Proxy Maybe[ProxyStatus] `json:"proxy,omitzero"`
	// The versions of containerd and runc the node holds.
	RuntimeVersions RuntimeVersions `json:"runtime_versions,omitzero"`
	// The version of the NVIDIA kernel driver the machine has loaded and of
	// the NVIDIA Container Toolkit it has installed, for information. Each is
	// empty on a machine without it. The node reads them at its start and
	// every ten minutes.
	NvidiaDriverVersion           string `json:"nvidia_driver_version,omitempty"`
	NvidiaContainerToolkitVersion string `json:"nvidia_container_toolkit_version,omitempty"`
}

// ReconcileFailures is the cause of each part that failed, as the value of
// the enum of that part in the specification. Zero is a part that did not
// fail.
type ReconcileFailures struct {
	Release      uint32 `json:"release,omitempty"`
	Proxy        uint32 `json:"proxy,omitempty"`
	ProfileSsh   uint32 `json:"profile_ssh,omitempty"`
	ProfileSudo  uint32 `json:"profile_sudo,omitempty"`
	Dependencies uint32 `json:"dependencies,omitempty"`
}

// RuntimeVersions is the version of each container runtime of the machine,
// empty for one that is not installed.
type RuntimeVersions struct {
	Containerd string `json:"containerd,omitempty"`
	Runc       string `json:"runc,omitempty"`
}

// ProxyStatus is the proxy of a node as the node runs it: the release of
// its instance, and the status of that instance.
type ProxyStatus struct {
	unknownFields []byte
	Version       string                `json:"version,omitempty"`
	Preparer      Maybe[PreparerStatus] `json:"preparer,omitzero"`
	Runner        Maybe[RunnerStatus]   `json:"runner,omitzero"`
}

// ProjectionDnsService is a dns leaf of the projection tree: one service a
// node may resolve, with the ordinals that serve it.
type ProjectionDnsService struct {
	unknownFields []byte
	Name          string                 `json:"name,omitempty"`
	SpaceID       uint64                 `json:"space_id"`
	DeploymentID  uint64                 `json:"deployment_id"`
	Ordinals      []ProjectionDnsOrdinal `json:"ordinals,omitempty"`
}

type ProjectionDnsOrdinal struct {
	unknownFields []byte
	Ordinal       uint32 `json:"ordinal"`
}

// NetPolicyRule is one allow rule rendered from the policy table: the source
// peer may initiate connections toward the destination peer.
type NetPolicyRule struct {
	unknownFields []byte
	Source        NetPolicyPeer  `json:"source"`
	Destination   NetPolicyPeer  `json:"destination"`
	Ports         []NetPortMatch `json:"ports,omitempty"`
}

type NetPolicyPeer struct {
	unknownFields []byte
	SpaceID       uint64 `json:"space_id"`
	DeploymentID  uint64 `json:"deployment_id"`
}

// ProjectionPeer is a peers leaf of the projection tree and the self leaf of
// a node: the transport of one node, and for the self leaf its publish set.
type ProjectionPeer struct {
	unknownFields   []byte
	NodeID          uint64           `json:"node_id"`
	UnderlayAddress string           `json:"underlay_address,omitempty"`
	WgPublicKey     WgPublicKey      `json:"wg_public_key"`
	WgListenPort    uint32           `json:"wg_listen_port"`
	IngressPublish  []IngressPublish `json:"ingress_publish,omitempty"`
}

// IngressPublish is one (host address, TCP port) the node forwards to its
// netproxy. An empty address publishes on every local address.
type IngressPublish struct {
	unknownFields []byte
	Address       string `json:"address,omitempty"`
	Port          uint32 `json:"port"`
}

// ProjectionRoute is a routes leaf of the projection tree. A placement leaf
// names the node that hosts one placement and its ordinal. A serving leaf
// names a node that the prefix of a (deployment, ordinal) routes to. The
// routed prefixes are a function of the path, the ordinal and the cluster
// prefix.
type ProjectionRoute struct {
	unknownFields []byte
	HostingNodeID uint64 `json:"hosting_node_id"`
	Ordinal       uint32 `json:"ordinal"`
	Serving       bool   `json:"serving"`
}

// WorkerLocalNetState is the file the agent writes for the per-node dataplane
// deployment (DNS and ingress proxy). Every tag is kept: the file outlives
// an agent upgrade.
type WorkerLocalNetState struct {
	unknownFields     []byte
	Seq               int64               `json:"seq"`
	UlaPrefix         []byte              `json:"ula_prefix"`
	NodeIdentifier    string              `json:"node_identifier,omitempty"`
	DnsServices       []DnsService        `json:"dns_services,omitempty"`
	UpstreamResolvers []string            `json:"upstream_resolvers,omitempty"`
	Ingress           []NetIngress        `json:"ingress,omitempty"`
	AcmeChallenges    []AcmeHttpChallenge `json:"acme_challenges,omitempty"`
}

// AcmeHttpChallenge is the answer of one open ACME attempt that the proxy
// serves: the body of the HTTP-01 response, or the key authorisation the
// certificate of the TLS-ALPN-01 handshake is built from.
type AcmeHttpChallenge struct {
	unknownFields    []byte
	Token            string        `json:"token,omitempty"`
	KeyAuthorization string        `json:"key_authorization,omitempty"`
	Hostname         string        `json:"hostname,omitempty"`
	Method           AcmeChallenge `json:"method"`
}

// DnsService is one deployment's discovery record set:
// {name}.{environment}.internal -> established instance addresses.
type DnsService struct {
	unknownFields []byte
	Name          string     `json:"name,omitempty"`
	Environment   string     `json:"environment,omitempty"`
	Endpoints     []Endpoint `json:"endpoints,omitempty"`
}

type Endpoint struct {
	unknownFields []byte
	Ordinal       uint32        `json:"ordinal"`
	Address       string        `json:"address,omitempty"`
	State         EndpointState `json:"state"`
}

// NetIngress is a node-local, rendered ingress route consumed by netproxy.
type NetIngress struct {
	unknownFields  []byte
	Kind           IngressKind                     `json:"kind"`
	Hostname       string                          `json:"hostname,omitempty"`
	TlsPassthrough Maybe[TlsPassthroughNetIngress] `json:"tls_passthrough,omitzero"`
	Https          Maybe[HttpsNetIngress]          `json:"https,omitzero"`
}

type HttpsNetIngress struct {
	unknownFields       []byte
	PathPrefix          string              `json:"path_prefix,omitempty"`
	StripPrefix         bool                `json:"strip_prefix"`
	BackendProtocol     HttpBackendProtocol `json:"backend_protocol"`
	MaxRequestBodyBytes uint64              `json:"max_request_body_bytes"`
	FlushIntervalMs     uint32              `json:"flush_interval_ms"`
	CertID              string              `json:"cert_id,omitempty"`
	Backends            []IngressBackend    `json:"backends,omitempty"`
}

// CertBundle is the certificate file beside WorkerLocalNetState. Every tag is kept.
type CertBundle struct {
	unknownFields []byte
	Seq           int64             `json:"seq"`
	Certs         []CertBundleEntry `json:"certs,omitempty"`
}

type CertBundleEntry struct {
	unknownFields []byte
	CertID        string `json:"cert_id,omitempty"`
	Pem           []byte `json:"pem"`
}

type TlsPassthroughNetIngress struct {
	unknownFields []byte
	HostPort      uint32           `json:"host_port"`
	Backends      []IngressBackend `json:"backends,omitempty"`
}

type IngressBackend struct {
	unknownFields []byte
	Address       string `json:"address,omitempty"`
	Port          uint32 `json:"port"`
}

type NetPortMatch struct {
	unknownFields []byte
	Protocol      NetProtocol `json:"protocol"`
	Range         PortRange   `json:"range"`
}

type PortRange struct {
	unknownFields []byte
	Start         uint32 `json:"start"`
	End           uint32 `json:"end"`
}

// NodeProfile is the configuration of the machine that a node applies when
// the node references the profile. A profile is in no space, and a cluster
// admin writes it. A section that is absent is not managed: the node leaves
// that part of the machine as it is. A section that is present is owned
// whole by the node.
type NodeProfile struct {
	unknownFields []byte
	ID            uint64           `json:"id"`
	Name          string           `json:"name,omitempty"`
	Ssh           Maybe[SshServer] `json:"ssh,omitzero"`
	Sudo          Maybe[Sudo]      `json:"sudo,omitzero"`
}

// SshServer is the OpenSSH server of the machine: whether it accepts
// passwords, and the keys its accounts accept. The profile creates no
// account.
type SshServer struct {
	unknownFields          []byte
	PasswordAuthentication bool        `json:"password_authentication"`
	Mode                   SshKeysMode `json:"mode"`
	Access                 []SshAccess `json:"access,omitempty"`
}

// SshAccess is a group of keys and the accounts of the machine that accept
// them. An account that several groups list accepts the keys of each.
//
// A logged profile may state one name in field 1. A list of one name is the
// same bytes, so it reads as one group for each account.
type SshAccess struct {
	unknownFields  []byte
	Users          []string        `json:"users,omitempty"`
	AuthorizedKeys []AuthorizedKey `json:"authorized_keys,omitempty"`
}

type AuthorizedKey struct {
	unknownFields []byte
	// An OpenSSH public key line: the type and the key.
	Key     string `json:"key,omitempty"`
	Comment string `json:"comment,omitempty"`
}

// Sudo is the accounts of the machine that run any command with sudo
// without a password. It takes nothing from an account that another file of
// the machine gives it to.
type Sudo struct {
	unknownFields     []byte
	PasswordlessUsers []string `json:"passwordless_users,omitempty"`
}

// AppliedProfile is the profile a node applied to its machine, or failed to
// apply a section of: the profile and the version of it. The profile may be
// deleted since, so the id is no reference.
type AppliedProfile struct {
	unknownFields []byte
	ProfileID     uint64 `json:"profile_id"`
	Version       uint64 `json:"version"`
	// The accounts the profile lists that the machine does not have, in
	// ascending order. What the profile states of them is written and gives
	// nothing until the account exists.
	MissingAccounts []string `json:"missing_accounts,omitempty"`
}

// InstanceSession is a session of a service account that an instance holds.
// The node of the instance creates it, on the request of the container, with
// the SHA-256 of a secret the container made. The bearer token is
// "s_<id>.<secret>". The session is valid for 12 hours from its creation,
// while the instance is on its node and is not final, and while the version
// of the deployment the instance runs names the account.
type InstanceSession struct {
	unknownFields    []byte
	ID               uint64 `json:"id"`
	ServiceAccountID uint64 `json:"service_account_id"`
	InstanceID       uint64 `json:"instance_id"`
	NodeID           uint64 `json:"node_id"`
	// The SHA-256 of the secret of the token. Never sent to a browser.
	SecretHash       []byte `json:"secret_hash"`
	SigningPublicKey []byte `json:"signing_public_key,omitempty"`
}

// InstanceSessionRequest is what a container sends the core of its node, as
// the body of an HTTP POST over the socket of its instance, to be given a
// session of the service account its deployment runs as. The listener names
// the instance and the state names the account.
type InstanceSessionRequest struct {
	unknownFields []byte
	// The SHA-256 of a secret the container made, which the core never holds.
	SecretSha256     []byte `json:"secret_sha256"`
	SigningPublicKey []byte `json:"signing_public_key,omitempty"`
}

// InstanceSessionReply answers an InstanceSessionRequest.
type InstanceSessionReply struct {
	unknownFields []byte
	Result        InstanceSessionReplyResultOneof `json:"result"`
}

// InstanceSessionGranted is the session a container was given. Its bearer
// token is "s_<session_id>.<secret>", with the secret whose hash the request
// stated.
type InstanceSessionGranted struct {
	unknownFields []byte
	SessionID     uint64 `json:"session_id"`
	// How long the container waits before it asks for the next session.
	RenewAfterSeconds uint32 `json:"renew_after_seconds"`
	// The origin of the API of the primary, as "https://host:port". Empty
	// when the node does not know it.
	ApiOrigin string `json:"api_origin,omitempty"`
	// The CA of the certificate of that origin, as PEM, when the primary
	// signs it with a CA of its own. Empty for a certificate a public CA or
	// the operator issued.
	ApiCaPem string `json:"api_ca_pem,omitempty"`
	Tenant   []byte `json:"tenant,omitempty"`
}

type InstanceSessionError struct {
	unknownFields []byte
	// For a log.
	Message string                        `json:"message,omitempty"`
	Kind    InstanceSessionErrorKindOneof `json:"kind"`
}

type InstanceSessionTemporary struct {
	unknownFields     []byte
	RetryAfterSeconds uint32 `json:"retry_after_seconds"`
}

type InstanceSessionRefused struct {
	unknownFields []byte
}

// ApiEndpoint is where a workload reaches the API of the primary, as the
// primary states it to a node at the head of a session.
type ApiEndpoint struct {
	unknownFields []byte
	// "https" or "http".
	Scheme string `json:"scheme,omitempty"`
	// The first hostname of the Web UI listener, and the underlay address of
	// the primary when the settings state none.
	Host  string `json:"host,omitempty"`
	Port  uint32 `json:"port"`
	CaPem string `json:"ca_pem,omitempty"`
}

// AcmeIssuanceAttempt is one try to obtain a certificate for one hostname.
// Every field but state, challenge, ready_reports, certificate and failure is
// fixed at creation.
type AcmeIssuanceAttempt struct {
	unknownFields  []byte
	ID             uint64                       `json:"id"`
	Hostname       string                       `json:"hostname,omitempty"`
	Attempt        uint32                       `json:"attempt"`
	Method         AcmeChallenge                `json:"method"`
	Initiator      uint64                       `json:"initiator"`
	AnsweringNodes []uint64                     `json:"answering_nodes,omitempty"`
	State          AcmeIssuanceState            `json:"state"`
	Challenge      Maybe[AcmeChallengeAnswer]   `json:"challenge,omitzero"`
	Certificate    Maybe[AcmeIssuedCertificate] `json:"certificate,omitzero"`
	Failure        Maybe[AcmeIssuanceFailure]   `json:"failure,omitzero"`
	ReadyReports   []AcmeChallengeReadyReport   `json:"ready_reports,omitempty"`
}

type AcmeChallengeAnswer struct {
	unknownFields    []byte
	Token            string `json:"token,omitempty"`
	KeyAuthorization string `json:"key_authorization,omitempty"`
}

type AcmeIssuedCertificate struct {
	unknownFields []byte
	Secret        SecretRef `json:"secret"`
	NotAfter      time.Time `json:"not_after"`
	NotBefore     time.Time `json:"not_before"`
}

// AcmeIssuanceFailure states its reason as the value of AcmeFailureReason
// in the specification.
type AcmeIssuanceFailure struct {
	unknownFields []byte
	Reason        uint32    `json:"reason"`
	RetryAfter    time.Time `json:"retry_after"`
}

type AcmeChallengeReadyReport struct {
	unknownFields []byte
	Node          uint64    `json:"node"`
	Time          time.Time `json:"time"`
}

type NixStoreResetItem struct {
	unknownFields []byte
	Repo          string    `json:"repo,omitempty"`
	RequestedAt   time.Time `json:"requested_at"`
}

type NodeInstance struct {
	unknownFields []byte
	Instance      Instance         `json:"instance"`
	Config        DeploymentRecord `json:"config"`
	StatusVersion uint32           `json:"status_version"`
}

// LiveDeployment names the volume a live deployment holds: its volume_id, or
// its own id when it has none.
type LiveDeployment struct {
	unknownFields []byte
	DeploymentID  uint64 `json:"deployment_id"`
	VolumeID      uint64 `json:"volume_id"`
}

// NodeDeployments lists every deployment placed on the node that has not been
// deleted, running or stopped, with the volume it holds. The node removes any
// volume no deployment in it holds.
type NodeDeployments struct {
	unknownFields []byte
	Live          []LiveDeployment `json:"live,omitempty"`
}

// The four reports of a node on an ACME issuance attempt. The first, the
// third and the fourth come from the initiator of the attempt, the second
// from an answering node.
// NodeAcmeAttempt is the leaf of an ACME issuance attempt in the projection
// of a node: the attempt and the version the state holds it at, which a
// report of the node states the next of.
type NodeAcmeAttempt struct {
	unknownFields []byte
	Attempt       AcmeIssuanceAttempt `json:"attempt"`
	Version       uint32              `json:"version"`
}

// DesiredState is what the core wants the machine to run. The reconciler
// does nothing on the machine before its first snapshot.
type DesiredState struct {
	unknownFields []byte
	// The block of the projection the state was read from.
	BlockSeq int64 `json:"block_seq"`
	// A snapshot carries every instance of the node. Otherwise instances holds
	// the instances that changed, with an instance the node no longer runs as
	// FINALIZED.
	Snapshot bool `json:"snapshot"`
	// A snapshot the core read from the tree it stored, because the boot
	// timeout passed with no snapshot from the primary. It gives no live
	// deployments, and its ACME attempts run no order.
	Stored bool `json:"stored"`
	// Set on a snapshot.
	NodeID uint64 `json:"node_id"`
	Prefix []byte `json:"prefix"`
	// Each with the latest status the core holds of it. The reconciler takes
	// that status for an instance it holds none of.
	Instances []InstanceState `json:"instances,omitempty"`
	// Every deployment of the node with its volume, when the frame changed it.
	Live Maybe[NodeDeployments] `json:"live,omitzero"`
	// The network of the node, when the frame changed it.
	Net Maybe[NodeNet] `json:"net,omitzero"`
	// Every ACME attempt the node holds, when the frame changed one.
	Acme Maybe[DesiredAcme] `json:"acme,omitzero"`
	// The session that delivered the attempts ended.
	SessionEnded bool `json:"session_ended"`
	// The resets of Nix stores the primary requested.
	NixStoreResets []NixStoreResetItem `json:"nix_store_resets,omitempty"`
	// The cluster evicted the node. The reconciler stops every workload,
	// removes the containers and wipes the state it holds on the machine.
	Evicted bool `json:"evicted"`
	// The profile the node applies to its machine, with its version. Every
	// desired state carries it, and it is absent when the node references
	// none.
	Profile Maybe[DesiredProfile] `json:"profile,omitzero"`
	// The version of the node's own entity, which states the software and
	// references the profile. Every desired state carries it, and it is 0
	// while the state holds no entity of the node.
	NodeVersion uint32 `json:"node_version"`
}

// DesiredProfile is the profile of the node as the desired state carries
// it. With no profile the node manages nothing of its machine.
type DesiredProfile struct {
	unknownFields []byte
	Profile       NodeProfile `json:"profile"`
	Version       uint64      `json:"version"`
}

// InstanceState is an instance of the desired state: the instance, the
// deployment version it pins, and the latest status the core holds of it.
type InstanceState struct {
	unknownFields []byte
	Instance      Instance              `json:"instance"`
	Config        DeploymentRecord      `json:"config"`
	Status        Maybe[InstanceStatus] `json:"status,omitzero"`
}

type DesiredAcme struct {
	unknownFields []byte
	Attempts      []NodeAcmeAttempt `json:"attempts,omitempty"`
	// The attempts came over an open session. The node runs their orders and
	// reports on them.
	Live bool `json:"live"`
}

// NodeNet is the network of a node as its core derives it from the
// projection: the peers it routes to, the routes, the policy rules, the
// addresses it publishes ingress on and the DNS services. Each list is in a
// fixed order, so two networks that are the same are equal.
type NodeNet struct {
	unknownFields []byte
	BlockSeq      int64                  `json:"block_seq"`
	Prefix        []byte                 `json:"prefix"`
	LocalWgPort   uint32                 `json:"local_wg_port"`
	Peers         []NodeNetPeer          `json:"peers,omitempty"`
	Routes        []NodeNetRoute         `json:"routes,omitempty"`
	Rules         []NetPolicyRule        `json:"rules,omitempty"`
	Publish       []NodeNetPublish       `json:"publish,omitempty"`
	Services      []ProjectionDnsService `json:"services,omitempty"`
}

type NodeNetPeer struct {
	unknownFields   []byte
	NodeID          uint64      `json:"node_id"`
	UnderlayAddress IpAddress   `json:"underlay_address"`
	WgPublicKey     WgPublicKey `json:"wg_public_key"`
	WgListenPort    uint32      `json:"wg_listen_port"`
}

// NodeNetRoute sends a logical prefix, a whole instance or a whole
// placement, to the node that hosts it.
type NodeNetRoute struct {
	unknownFields []byte
	Prefix        IpPrefix `json:"prefix"`
	NodeID        uint64   `json:"node_id"`
}

// NodeNetPublish is one host address and TCP port the node forwards to its
// ingress. An absent address is every address of the host.
type NodeNetPublish struct {
	unknownFields []byte
	Address       Maybe[IpAddress] `json:"address,omitzero"`
	Port          uint32           `json:"port"`
}

// ReconcilerStatus is what the reconciler reports to the core.
type ReconcilerStatus struct {
	unknownFields []byte
	Value         ReconcilerStatusValueOneof `json:"value"`
}

type NetApplied struct {
	unknownFields []byte
	BlockSeq      int64  `json:"block_seq"`
	Err           string `json:"err,omitempty"`
}

// NodeFacts is what the node reads of itself. A fact the reconciler fails to
// read keeps the value it last read, and is absent until it has read one.
type NodeFacts struct {
	unknownFields []byte
	// The address peers reach the node on. Absent while the route to the
	// primary has never resolved.
	UnderlayAddress      Maybe[IpAddress]       `json:"underlay_address,omitzero"`
	WgPublicKey          WgPublicKey            `json:"wg_public_key"`
	HostAddresses        []IpAddress            `json:"host_addresses,omitempty"`
	HostAddressesUnknown bool                   `json:"host_addresses_unknown"`
	Architecture         Maybe[CpuArchitecture] `json:"architecture,omitzero"`
	Capacity             Maybe[NodeCapacity]    `json:"capacity,omitzero"`
}

// EventSession names the session an event of a user or of a service account
// was made in. A service account writes in the session of an instance.
type EventSession struct {
	unknownFields []byte
	Value         EventSessionValueOneof `json:"value"`
}

// Mutation is one write to one entity: a header that names the entity and
// the change, and a body that holds the entity. The one union is in the
// entity of the body.
type Mutation struct {
	unknownFields []byte
	Header        MutationHeader `json:"header"`
	Body          MutationBody   `json:"body"`
}

type MutationHeader struct {
	unknownFields []byte
	EntityType    CoreEntityType `json:"entity_type"`
	Kind          MutationKind   `json:"kind"`
	EntityID      uint64         `json:"entity_id"`
	// The version the write makes: 1 in a create or a clone, and the one after
	// the current version in an update or a delete.
	Version  uint32 `json:"version"`
	SourceID uint64 `json:"source_id"`
}

type MutationBody struct {
	unknownFields []byte
	Payload       Maybe[CoreEntity] `json:"payload,omitzero"`
}

type CoreEntity struct {
	unknownFields []byte
	Value         CoreEntityValueOneof `json:"value"`
}

// WriteMetadata is what is stated about the write that produced an entity.
// It is beside the entity in its leaf and is not a field of it.
type WriteMetadata struct {
	unknownFields []byte
	Acceptance    WriteAcceptance `json:"acceptance"`
	Authorship    WriteAuthorship `json:"authorship"`
	// The leader's clock at the first write of the entity. For a version of a
	// deployment, a secret, a plain value or an asset it is the first write of
	// the identity, so it is the same on every version.
	CreatedTime int64 `json:"created_time"`
}

// WriteAcceptance is stated by the primary.
type WriteAcceptance struct {
	unknownFields []byte
	// The block that wrote the entity. A write names it as expected_block_seq.
	BlockSeq int64 `json:"block_seq"`
	// The number of the event of the write in the stream of the entity.
	WriteSeq uint64 `json:"write_seq"`
	Time     int64  `json:"time"`
}

// WriteAuthorship is stated by the author.
type WriteAuthorship struct {
	unknownFields []byte
	Author        uint64 `json:"author"`
	// Counts the writes of the entity. Version 1 is the create.
	Version    uint32     `json:"version"`
	Time       int64      `json:"time"`
	AuthorKind AuthorKind `json:"author_kind"`
	// The session the write was made in, for a user alone. An agent is a user
	// whose session is an agent session.
	Session Maybe[EventSession] `json:"session,omitzero"`
}

type IpAddressValueOneof struct {
	Ipv4 *IPv4Address `json:"ipv4,omitempty"`
	Ipv6 *IPv6Address `json:"ipv6,omitempty"`
}

func (v IpAddressValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Ipv4 != nil {
		if err := v.Ipv4.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Ipv6 != nil {
		if err := v.Ipv6.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue IpAddressValueOneof
	return json.Marshal(jsonValue(v))
}
func (v IpAddressValueOneof) Validate() error {
	selected := 0
	if v.Ipv4 != nil {
		selected++
	}
	if v.Ipv6 != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type IpPrefixValueOneof struct {
	Ipv4 *IPv4Prefix `json:"ipv4,omitempty"`
	Ipv6 *IPv6Prefix `json:"ipv6,omitempty"`
}

func (v IpPrefixValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Ipv4 != nil {
		if err := v.Ipv4.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Ipv6 != nil {
		if err := v.Ipv6.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue IpPrefixValueOneof
	return json.Marshal(jsonValue(v))
}
func (v IpPrefixValueOneof) Validate() error {
	selected := 0
	if v.Ipv4 != nil {
		selected++
	}
	if v.Ipv6 != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type WorkloadValueOneof struct {
	Container *ContainerSpec `json:"container,omitempty"`
}

func (v WorkloadValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Container != nil {
		if err := v.Container.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue WorkloadValueOneof
	return json.Marshal(jsonValue(v))
}
func (v WorkloadValueOneof) Validate() error {
	selected := 0
	if v.Container != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type ContainerSourceValueOneof struct {
	NixImageBuild *NixImageBuild `json:"nix_image_build,omitempty"`
	RemoteImage   *RemoteImage   `json:"remote_image,omitempty"`
}

func (v ContainerSourceValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.NixImageBuild != nil {
		if err := v.NixImageBuild.Validate(); err != nil {
			return nil, err
		}
	}
	if v.RemoteImage != nil {
		if err := v.RemoteImage.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue ContainerSourceValueOneof
	return json.Marshal(jsonValue(v))
}
func (v ContainerSourceValueOneof) Validate() error {
	selected := 0
	if v.NixImageBuild != nil {
		selected++
	}
	if v.RemoteImage != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type EnvVarValueOneof struct {
	Literal    *LiteralEnv    `json:"literal,omitempty"`
	Secret     *SecretEnv     `json:"secret,omitempty"`
	PlainValue *PlainValueEnv `json:"plain_value,omitempty"`
	Asset      *AssetEnv      `json:"asset,omitempty"`
	Address    *AddressEnv    `json:"address,omitempty"`
}

func (v EnvVarValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Literal != nil {
		if err := v.Literal.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Secret != nil {
		if err := v.Secret.Validate(); err != nil {
			return nil, err
		}
	}
	if v.PlainValue != nil {
		if err := v.PlainValue.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Asset != nil {
		if err := v.Asset.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Address != nil {
		if err := v.Address.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue EnvVarValueOneof
	return json.Marshal(jsonValue(v))
}
func (v EnvVarValueOneof) Validate() error {
	selected := 0
	if v.Literal != nil {
		selected++
	}
	if v.Secret != nil {
		selected++
	}
	if v.PlainValue != nil {
		selected++
	}
	if v.Asset != nil {
		selected++
	}
	if v.Address != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type IngressNodeValueOneof struct {
	Any      *AnyNode      `json:"any,omitempty"`
	Specific *SpecificNode `json:"specific,omitempty"`
}

func (v IngressNodeValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Any != nil {
		if err := v.Any.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Specific != nil {
		if err := v.Specific.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue IngressNodeValueOneof
	return json.Marshal(jsonValue(v))
}
func (v IngressNodeValueOneof) Validate() error {
	selected := 0
	if v.Any != nil {
		selected++
	}
	if v.Specific != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type IngressConfigValueOneof struct {
	TlsPassthrough *TlsPassthroughConfig `json:"tls_passthrough,omitempty"`
	Https          *HttpsConfig          `json:"https,omitempty"`
}

func (v IngressConfigValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.TlsPassthrough != nil {
		if err := v.TlsPassthrough.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Https != nil {
		if err := v.Https.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue IngressConfigValueOneof
	return json.Marshal(jsonValue(v))
}
func (v IngressConfigValueOneof) Validate() error {
	selected := 0
	if v.TlsPassthrough != nil {
		selected++
	}
	if v.Https != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type CertSourceValueOneof struct {
	Acme   *AcmeCertSource   `json:"acme,omitempty"`
	Secret *SecretCertSource `json:"secret,omitempty"`
}

func (v CertSourceValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Acme != nil {
		if err := v.Acme.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Secret != nil {
		if err := v.Secret.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue CertSourceValueOneof
	return json.Marshal(jsonValue(v))
}
func (v CertSourceValueOneof) Validate() error {
	selected := 0
	if v.Acme != nil {
		selected++
	}
	if v.Secret != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type PlacementValueOneof struct {
	DedicatedNodes *DedicatedNodesScheduling `json:"dedicated_nodes,omitempty"`
}

func (v PlacementValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.DedicatedNodes != nil {
		if err := v.DedicatedNodes.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue PlacementValueOneof
	return json.Marshal(jsonValue(v))
}
func (v PlacementValueOneof) Validate() error {
	selected := 0
	if v.DedicatedNodes != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type OperationRejectionValueOneof struct {
	Malformed *Malformed       `json:"malformed,omitempty"`
	Group     *GroupRejection  `json:"group,omitempty"`
	Access    *AccessRejection `json:"access,omitempty"`
	Stale     *Stale           `json:"stale,omitempty"`
	Laws      *LawViolations   `json:"laws,omitempty"`
}

func (v OperationRejectionValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Malformed != nil {
		if err := v.Malformed.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Group != nil {
		if err := v.Group.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Access != nil {
		if err := v.Access.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Stale != nil {
		if err := v.Stale.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Laws != nil {
		if err := v.Laws.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue OperationRejectionValueOneof
	return json.Marshal(jsonValue(v))
}
func (v OperationRejectionValueOneof) Validate() error {
	selected := 0
	if v.Malformed != nil {
		selected++
	}
	if v.Group != nil {
		selected++
	}
	if v.Access != nil {
		selected++
	}
	if v.Stale != nil {
		selected++
	}
	if v.Laws != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type InstanceSessionReplyResultOneof struct {
	Session *InstanceSessionGranted `json:"session,omitempty"`
	Error   *InstanceSessionError   `json:"error,omitempty"`
}

func (v InstanceSessionReplyResultOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Session != nil {
		if err := v.Session.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Error != nil {
		if err := v.Error.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue InstanceSessionReplyResultOneof
	return json.Marshal(jsonValue(v))
}
func (v InstanceSessionReplyResultOneof) Validate() error {
	selected := 0
	if v.Session != nil {
		selected++
	}
	if v.Error != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type InstanceSessionErrorKindOneof struct {
	// Ask again after the wait: the node has no session with the primary,
	// or the instance asks too often.
	Temporary *InstanceSessionTemporary `json:"temporary,omitempty"`
	// No request succeeds until the state of the cluster changes.
	Refused *InstanceSessionRefused `json:"refused,omitempty"`
}

func (v InstanceSessionErrorKindOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Temporary != nil {
		if err := v.Temporary.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Refused != nil {
		if err := v.Refused.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue InstanceSessionErrorKindOneof
	return json.Marshal(jsonValue(v))
}
func (v InstanceSessionErrorKindOneof) Validate() error {
	selected := 0
	if v.Temporary != nil {
		selected++
	}
	if v.Refused != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type ReconcilerStatusValueOneof struct {
	// The latest status of an instance. The core numbers it, stores it and
	// states it.
	Instance *InstanceStatus `json:"instance,omitempty"`
	// The outcome of programming the network of a desired state.
	Net *NetApplied `json:"net,omitempty"`
	// What the node reads of itself.
	Node *NodeFacts `json:"node,omitempty"`
	// The outcome of reconciling the node at a version, once every part has
	// one. node_id is not set.
	NodeStatus *NodeReportedStatus `json:"node_status,omitempty"`
}

func (v ReconcilerStatusValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Instance != nil {
		if err := v.Instance.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Net != nil {
		if err := v.Net.Validate(); err != nil {
			return nil, err
		}
	}
	if v.Node != nil {
		if err := v.Node.Validate(); err != nil {
			return nil, err
		}
	}
	if v.NodeStatus != nil {
		if err := v.NodeStatus.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue ReconcilerStatusValueOneof
	return json.Marshal(jsonValue(v))
}
func (v ReconcilerStatusValueOneof) Validate() error {
	selected := 0
	if v.Instance != nil {
		selected++
	}
	if v.Net != nil {
		selected++
	}
	if v.Node != nil {
		selected++
	}
	if v.NodeStatus != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type EventSessionValueOneof struct {
	UserSession     *uint64 `json:"user_session,omitempty"`
	AgentSession    *uint64 `json:"agent_session,omitempty"`
	InstanceSession *uint64 `json:"instance_session,omitempty"`
}

func (v EventSessionValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	type jsonValue EventSessionValueOneof
	return json.Marshal(jsonValue(v))
}
func (v EventSessionValueOneof) Validate() error {
	selected := 0
	if v.UserSession != nil {
		selected++
	}
	if v.AgentSession != nil {
		selected++
	}
	if v.InstanceSession != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

type CoreEntityValueOneof struct {
	Secret              *Secret              `json:"secret,omitempty"`
	AcmeIssuanceAttempt *AcmeIssuanceAttempt `json:"acme_issuance_attempt,omitempty"`
	InstanceSession     *InstanceSession     `json:"instance_session,omitempty"`
}

func (v CoreEntityValueOneof) MarshalJSON() ([]byte, error) {
	if err := v.Validate(); err != nil {
		return nil, err
	}
	if v.Secret != nil {
		if err := v.Secret.Validate(); err != nil {
			return nil, err
		}
	}
	if v.AcmeIssuanceAttempt != nil {
		if err := v.AcmeIssuanceAttempt.Validate(); err != nil {
			return nil, err
		}
	}
	if v.InstanceSession != nil {
		if err := v.InstanceSession.Validate(); err != nil {
			return nil, err
		}
	}
	type jsonValue CoreEntityValueOneof
	return json.Marshal(jsonValue(v))
}
func (v CoreEntityValueOneof) Validate() error {
	selected := 0
	if v.Secret != nil {
		selected++
	}
	if v.AcmeIssuanceAttempt != nil {
		selected++
	}
	if v.InstanceSession != nil {
		selected++
	}
	if selected != 1 {
		return newValidationError(nil, "exactly one alternative must be selected")
	}
	return nil
}

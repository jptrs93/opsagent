// @generated from datamodel/model.root by generate_operations.py. Do not edit.
use crate::{
    Record,
    codec::Malformed,
    entities::{core::*, reported::*},
};

/// Typed submission only. The log uses block::Mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    Create(Entity),
    Update {
        entity: Entity,
        version: u32,
    },
    Delete {
        entity_type: EntityType,
        id: u64,
        version: u32,
    },
    Clone {
        entity: Entity,
        source_id: u64,
    },
}

pub trait EntityRecord: Record + Clone + Into<Entity> {
    const TYPE: EntityType;
    fn borrow(entity: &Entity) -> &Self;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum EntityType {
    Deployment = 1,
    Instance = 2,
    Node = 3,
    Secret = 4,
    PlainValue = 5,
    Asset = 6,
    NetworkPolicy = 7,
    Space = 8,
    User = 9,
    VaultDirectory = 10,
    AssetDirectory = 11,
    AuthzGrantTemplate = 12,
    AuthzGrant = 13,
    SystemConfig = 14,
    InstanceStatus = 15,
    NodeObservedStatus = 16,
    AgentSession = 17,
    UserSession = 18,
    NixStoreGeneration = 19,
    SecretKeyslot = 20,
    SpaceDomainPolicy = 21,
    NodeAccessPolicy = 22,
    LogChunk = 23,
    DeploymentMetricsChunk = 24,
    NodeMetricsChunk = 25,
    AcmeIssuanceAttempt = 26,
    UserInvite = 27,
    UserRecovery = 28,
    NodeInvite = 29,
    NodeProfile = 30,
    NodeReportedStatus = 31,
    ServiceAccount = 32,
    InstanceSession = 33,
    RootKey = 34,
    AgentSessionInvite = 35,
    AssetContent = 36,
    CustodialKey = 37,
    CustodialKeyRecovery = 38,
    CustodyAssignment = 39,
    CustodianPair = 40,
    CustodianContribution = 41,
    ControlRecord = 42,
    Ingress = 43,
    UserKey = 44,
    UserSigningKey = 45,
    AgentSigningKey = 46,
    UserInviteKey = 47,
    UserRecoveryKey = 48,
    NodeInviteKey = 49,
}
impl EntityType {
    pub const ALL: [Self; 49] = [
        Self::Deployment,
        Self::Instance,
        Self::Node,
        Self::Secret,
        Self::PlainValue,
        Self::Asset,
        Self::NetworkPolicy,
        Self::Space,
        Self::User,
        Self::VaultDirectory,
        Self::AssetDirectory,
        Self::AuthzGrantTemplate,
        Self::AuthzGrant,
        Self::SystemConfig,
        Self::InstanceStatus,
        Self::NodeObservedStatus,
        Self::AgentSession,
        Self::UserSession,
        Self::NixStoreGeneration,
        Self::SecretKeyslot,
        Self::SpaceDomainPolicy,
        Self::NodeAccessPolicy,
        Self::LogChunk,
        Self::DeploymentMetricsChunk,
        Self::NodeMetricsChunk,
        Self::AcmeIssuanceAttempt,
        Self::UserInvite,
        Self::UserRecovery,
        Self::NodeInvite,
        Self::NodeProfile,
        Self::NodeReportedStatus,
        Self::ServiceAccount,
        Self::InstanceSession,
        Self::RootKey,
        Self::AgentSessionInvite,
        Self::AssetContent,
        Self::CustodialKey,
        Self::CustodialKeyRecovery,
        Self::CustodyAssignment,
        Self::CustodianPair,
        Self::CustodianContribution,
        Self::ControlRecord,
        Self::Ingress,
        Self::UserKey,
        Self::UserSigningKey,
        Self::AgentSigningKey,
        Self::UserInviteKey,
        Self::UserRecoveryKey,
        Self::NodeInviteKey,
    ];
    pub fn from_tag(tag: u32) -> Option<Self> {
        match tag {
            1 => Some(Self::Deployment),
            2 => Some(Self::Instance),
            3 => Some(Self::Node),
            4 => Some(Self::Secret),
            5 => Some(Self::PlainValue),
            6 => Some(Self::Asset),
            7 => Some(Self::NetworkPolicy),
            8 => Some(Self::Space),
            9 => Some(Self::User),
            10 => Some(Self::VaultDirectory),
            11 => Some(Self::AssetDirectory),
            12 => Some(Self::AuthzGrantTemplate),
            13 => Some(Self::AuthzGrant),
            14 => Some(Self::SystemConfig),
            15 => Some(Self::InstanceStatus),
            16 => Some(Self::NodeObservedStatus),
            17 => Some(Self::AgentSession),
            18 => Some(Self::UserSession),
            19 => Some(Self::NixStoreGeneration),
            20 => Some(Self::SecretKeyslot),
            21 => Some(Self::SpaceDomainPolicy),
            22 => Some(Self::NodeAccessPolicy),
            23 => Some(Self::LogChunk),
            24 => Some(Self::DeploymentMetricsChunk),
            25 => Some(Self::NodeMetricsChunk),
            26 => Some(Self::AcmeIssuanceAttempt),
            27 => Some(Self::UserInvite),
            28 => Some(Self::UserRecovery),
            29 => Some(Self::NodeInvite),
            30 => Some(Self::NodeProfile),
            31 => Some(Self::NodeReportedStatus),
            32 => Some(Self::ServiceAccount),
            33 => Some(Self::InstanceSession),
            34 => Some(Self::RootKey),
            35 => Some(Self::AgentSessionInvite),
            36 => Some(Self::AssetContent),
            37 => Some(Self::CustodialKey),
            38 => Some(Self::CustodialKeyRecovery),
            39 => Some(Self::CustodyAssignment),
            40 => Some(Self::CustodianPair),
            41 => Some(Self::CustodianContribution),
            42 => Some(Self::ControlRecord),
            43 => Some(Self::Ingress),
            44 => Some(Self::UserKey),
            45 => Some(Self::UserSigningKey),
            46 => Some(Self::AgentSigningKey),
            47 => Some(Self::UserInviteKey),
            48 => Some(Self::UserRecoveryKey),
            49 => Some(Self::NodeInviteKey),
            _ => None,
        }
    }
    pub fn is_reported(tag: u32) -> bool {
        matches!(tag, 15 | 16 | 17 | 18 | 23 | 24 | 25 | 31)
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entity {
    Deployment(Box<Deployment>),
    Instance(Box<Instance>),
    Node(Box<Node>),
    Secret(Box<Secret>),
    PlainValue(Box<PlainValue>),
    Asset(Box<Asset>),
    NetworkPolicy(Box<NetworkPolicy>),
    Space(Box<Space>),
    User(Box<User>),
    VaultDirectory(Box<VaultDirectory>),
    AssetDirectory(Box<AssetDirectory>),
    AuthzGrantTemplate(Box<AuthzGrantTemplate>),
    AuthzGrant(Box<AuthzGrant>),
    SystemConfig(Box<SystemConfig>),
    InstanceStatus(Box<InstanceStatus>),
    NodeObservedStatus(Box<NodeObservedStatus>),
    AgentSession(Box<AgentSession>),
    UserSession(Box<UserSession>),
    NixStoreGeneration(Box<NixStoreGeneration>),
    SecretKeyslot(Box<SecretKeyslot>),
    SpaceDomainPolicy(Box<SpaceDomainPolicy>),
    NodeAccessPolicy(Box<NodeAccessPolicy>),
    LogChunk(Box<LogChunk>),
    DeploymentMetricsChunk(Box<DeploymentMetricsChunk>),
    NodeMetricsChunk(Box<NodeMetricsChunk>),
    AcmeIssuanceAttempt(Box<AcmeIssuanceAttempt>),
    UserInvite(Box<UserInvite>),
    UserRecovery(Box<UserRecovery>),
    NodeInvite(Box<NodeInvite>),
    NodeProfile(Box<NodeProfile>),
    NodeReportedStatus(Box<NodeReportedStatus>),
    ServiceAccount(Box<ServiceAccount>),
    InstanceSession(Box<InstanceSession>),
    RootKey(Box<RootKey>),
    AgentSessionInvite(Box<AgentSessionInvite>),
    AssetContent(Box<AssetContent>),
    CustodialKey(Box<CustodialKey>),
    CustodialKeyRecovery(Box<CustodialKeyRecovery>),
    CustodyAssignment(Box<CustodyAssignment>),
    CustodianPair(Box<CustodianPair>),
    CustodianContribution(Box<CustodianContribution>),
    ControlRecord(Box<ControlRecord>),
    Ingress(Box<Ingress>),
    UserKey(Box<UserKey>),
    UserSigningKey(Box<UserSigningKey>),
    AgentSigningKey(Box<AgentSigningKey>),
    UserInviteKey(Box<UserInviteKey>),
    UserRecoveryKey(Box<UserRecoveryKey>),
    NodeInviteKey(Box<NodeInviteKey>),
}
impl Entity {
    pub fn validate_partitions(&self) -> Result<(), Malformed> {
        match self {
            Self::Deployment(v) => v.validate_partitions(),
            Self::Node(v) => v.validate_partitions(),
            Self::Secret(v) => v.validate_partitions(),
            Self::PlainValue(v) => v.validate_partitions(),
            Self::Asset(v) => v.validate_partitions(),
            Self::User(v) => v.validate_partitions(),
            Self::VaultDirectory(v) => v.validate_partitions(),
            Self::AssetDirectory(v) => v.validate_partitions(),
            Self::SystemConfig(v) => v.validate_partitions(),
            Self::InstanceStatus(v) => v.validate_partitions(),
            Self::NodeObservedStatus(v) => v.validate_partitions(),
            Self::AgentSession(v) => v.validate_partitions(),
            Self::UserSession(v) => v.validate_partitions(),
            Self::SecretKeyslot(v) => v.validate_partitions(),
            Self::LogChunk(v) => v.validate_partitions(),
            Self::DeploymentMetricsChunk(v) => v.validate_partitions(),
            Self::NodeMetricsChunk(v) => v.validate_partitions(),
            Self::UserInvite(v) => v.validate_partitions(),
            Self::UserRecovery(v) => v.validate_partitions(),
            Self::NodeInvite(v) => v.validate_partitions(),
            Self::NodeProfile(v) => v.validate_partitions(),
            Self::NodeReportedStatus(v) => v.validate_partitions(),
            Self::InstanceSession(v) => v.validate_partitions(),
            Self::AgentSessionInvite(v) => v.validate_partitions(),
            Self::AssetContent(v) => v.validate_partitions(),
            Self::CustodialKeyRecovery(v) => v.validate_partitions(),
            _ => Ok(()),
        }
    }
    pub fn series(&self) -> u32 {
        self.entity_type() as u32
    }
    pub fn entity_type(&self) -> EntityType {
        match self {
            Self::Deployment(_) => EntityType::Deployment,
            Self::Instance(_) => EntityType::Instance,
            Self::Node(_) => EntityType::Node,
            Self::Secret(_) => EntityType::Secret,
            Self::PlainValue(_) => EntityType::PlainValue,
            Self::Asset(_) => EntityType::Asset,
            Self::NetworkPolicy(_) => EntityType::NetworkPolicy,
            Self::Space(_) => EntityType::Space,
            Self::User(_) => EntityType::User,
            Self::VaultDirectory(_) => EntityType::VaultDirectory,
            Self::AssetDirectory(_) => EntityType::AssetDirectory,
            Self::AuthzGrantTemplate(_) => EntityType::AuthzGrantTemplate,
            Self::AuthzGrant(_) => EntityType::AuthzGrant,
            Self::SystemConfig(_) => EntityType::SystemConfig,
            Self::InstanceStatus(_) => EntityType::InstanceStatus,
            Self::NodeObservedStatus(_) => EntityType::NodeObservedStatus,
            Self::AgentSession(_) => EntityType::AgentSession,
            Self::UserSession(_) => EntityType::UserSession,
            Self::NixStoreGeneration(_) => EntityType::NixStoreGeneration,
            Self::SecretKeyslot(_) => EntityType::SecretKeyslot,
            Self::SpaceDomainPolicy(_) => EntityType::SpaceDomainPolicy,
            Self::NodeAccessPolicy(_) => EntityType::NodeAccessPolicy,
            Self::LogChunk(_) => EntityType::LogChunk,
            Self::DeploymentMetricsChunk(_) => EntityType::DeploymentMetricsChunk,
            Self::NodeMetricsChunk(_) => EntityType::NodeMetricsChunk,
            Self::AcmeIssuanceAttempt(_) => EntityType::AcmeIssuanceAttempt,
            Self::UserInvite(_) => EntityType::UserInvite,
            Self::UserRecovery(_) => EntityType::UserRecovery,
            Self::NodeInvite(_) => EntityType::NodeInvite,
            Self::NodeProfile(_) => EntityType::NodeProfile,
            Self::NodeReportedStatus(_) => EntityType::NodeReportedStatus,
            Self::ServiceAccount(_) => EntityType::ServiceAccount,
            Self::InstanceSession(_) => EntityType::InstanceSession,
            Self::RootKey(_) => EntityType::RootKey,
            Self::AgentSessionInvite(_) => EntityType::AgentSessionInvite,
            Self::AssetContent(_) => EntityType::AssetContent,
            Self::CustodialKey(_) => EntityType::CustodialKey,
            Self::CustodialKeyRecovery(_) => EntityType::CustodialKeyRecovery,
            Self::CustodyAssignment(_) => EntityType::CustodyAssignment,
            Self::CustodianPair(_) => EntityType::CustodianPair,
            Self::CustodianContribution(_) => EntityType::CustodianContribution,
            Self::ControlRecord(_) => EntityType::ControlRecord,
            Self::Ingress(_) => EntityType::Ingress,
            Self::UserKey(_) => EntityType::UserKey,
            Self::UserSigningKey(_) => EntityType::UserSigningKey,
            Self::AgentSigningKey(_) => EntityType::AgentSigningKey,
            Self::UserInviteKey(_) => EntityType::UserInviteKey,
            Self::UserRecoveryKey(_) => EntityType::UserRecoveryKey,
            Self::NodeInviteKey(_) => EntityType::NodeInviteKey,
        }
    }
    pub fn id(&self) -> u64 {
        match self {
            Self::Deployment(v) => v.unredacted.id,
            Self::Instance(v) => v.id,
            Self::Node(v) => v.unredacted.id,
            Self::Secret(v) => v.unredacted.id,
            Self::PlainValue(v) => v.unredacted.id,
            Self::Asset(v) => v.unredacted.id,
            Self::NetworkPolicy(v) => v.id,
            Self::Space(v) => v.id.0,
            Self::User(v) => v.unredacted.id,
            Self::VaultDirectory(v) => v.unredacted.id,
            Self::AssetDirectory(v) => v.unredacted.id,
            Self::AuthzGrantTemplate(v) => v.id,
            Self::AuthzGrant(v) => v.id,
            Self::SystemConfig(v) => u64::from(v.unredacted.id.0),
            Self::InstanceStatus(v) => v.unredacted.instance_id,
            Self::NodeObservedStatus(v) => v.unredacted.node_id,
            Self::AgentSession(v) => v.unredacted.id,
            Self::UserSession(v) => v.unredacted.id,
            Self::NixStoreGeneration(v) => v.id,
            Self::SecretKeyslot(v) => v.unredacted.id,
            Self::SpaceDomainPolicy(v) => v.id,
            Self::NodeAccessPolicy(v) => v.id,
            Self::LogChunk(v) => v.unredacted.id,
            Self::DeploymentMetricsChunk(v) => v.unredacted.id,
            Self::NodeMetricsChunk(v) => v.unredacted.id,
            Self::AcmeIssuanceAttempt(v) => v.id,
            Self::UserInvite(v) => v.unredacted.id,
            Self::UserRecovery(v) => v.unredacted.id,
            Self::NodeInvite(v) => v.unredacted.id,
            Self::NodeProfile(v) => v.unredacted.id,
            Self::NodeReportedStatus(v) => v.unredacted.node_id,
            Self::ServiceAccount(v) => v.id,
            Self::InstanceSession(v) => v.unredacted.id,
            Self::RootKey(v) => v.id,
            Self::AgentSessionInvite(v) => v.unredacted.id,
            Self::AssetContent(v) => v.unredacted.id,
            Self::CustodialKey(v) => v.id,
            Self::CustodialKeyRecovery(v) => v.unredacted.id,
            Self::CustodyAssignment(v) => v.id,
            Self::CustodianPair(v) => v.id,
            Self::CustodianContribution(v) => v.id,
            Self::ControlRecord(v) => v.id,
            Self::Ingress(v) => v.id,
            Self::UserKey(v) => v.id,
            Self::UserSigningKey(v) => v.id,
            Self::AgentSigningKey(v) => v.id,
            Self::UserInviteKey(v) => v.id,
            Self::UserRecoveryKey(v) => v.id,
            Self::NodeInviteKey(v) => v.id,
        }
    }
    pub fn assign(&mut self, id: u64) -> Result<(), Malformed> {
        match self {
            Self::Deployment(v) => v.unredacted.id = id,
            Self::Instance(v) => v.id = id,
            Self::Node(v) => v.unredacted.id = id,
            Self::Secret(v) => v.unredacted.id = id,
            Self::PlainValue(v) => v.unredacted.id = id,
            Self::Asset(v) => v.unredacted.id = id,
            Self::NetworkPolicy(v) => v.id = id,
            Self::Space(v) => v.id.0 = id,
            Self::User(v) => v.unredacted.id = id,
            Self::VaultDirectory(v) => v.unredacted.id = id,
            Self::AssetDirectory(v) => v.unredacted.id = id,
            Self::AuthzGrantTemplate(v) => v.id = id,
            Self::AuthzGrant(v) => v.id = id,
            Self::SystemConfig(v) => v.unredacted.id.0 = u8::try_from(id).map_err(|_| Malformed)?,
            Self::InstanceStatus(v) => v.unredacted.instance_id = id,
            Self::NodeObservedStatus(v) => v.unredacted.node_id = id,
            Self::AgentSession(v) => v.unredacted.id = id,
            Self::UserSession(v) => v.unredacted.id = id,
            Self::NixStoreGeneration(v) => v.id = id,
            Self::SecretKeyslot(v) => v.unredacted.id = id,
            Self::SpaceDomainPolicy(v) => v.id = id,
            Self::NodeAccessPolicy(v) => v.id = id,
            Self::LogChunk(v) => v.unredacted.id = id,
            Self::DeploymentMetricsChunk(v) => v.unredacted.id = id,
            Self::NodeMetricsChunk(v) => v.unredacted.id = id,
            Self::AcmeIssuanceAttempt(v) => v.id = id,
            Self::UserInvite(v) => v.unredacted.id = id,
            Self::UserRecovery(v) => v.unredacted.id = id,
            Self::NodeInvite(v) => v.unredacted.id = id,
            Self::NodeProfile(v) => v.unredacted.id = id,
            Self::NodeReportedStatus(v) => v.unredacted.node_id = id,
            Self::ServiceAccount(v) => v.id = id,
            Self::InstanceSession(v) => v.unredacted.id = id,
            Self::RootKey(v) => v.id = id,
            Self::AgentSessionInvite(v) => v.unredacted.id = id,
            Self::AssetContent(v) => v.unredacted.id = id,
            Self::CustodialKey(v) => v.id = id,
            Self::CustodialKeyRecovery(v) => v.unredacted.id = id,
            Self::CustodyAssignment(v) => v.id = id,
            Self::CustodianPair(v) => v.id = id,
            Self::CustodianContribution(v) => v.id = id,
            Self::ControlRecord(v) => v.id = id,
            Self::Ingress(v) => v.id = id,
            Self::UserKey(v) => v.id = id,
            Self::UserSigningKey(v) => v.id = id,
            Self::AgentSigningKey(v) => v.id = id,
            Self::UserInviteKey(v) => v.id = id,
            Self::UserRecoveryKey(v) => v.id = id,
            Self::NodeInviteKey(v) => v.id = id,
        }
        Ok(())
    }
    pub fn encoded(&self) -> Vec<u8> {
        match self {
            Self::Deployment(v) => v.encoded(),
            Self::Instance(v) => v.encoded(),
            Self::Node(v) => v.encoded(),
            Self::Secret(v) => v.encoded(),
            Self::PlainValue(v) => v.encoded(),
            Self::Asset(v) => v.encoded(),
            Self::NetworkPolicy(v) => v.encoded(),
            Self::Space(v) => v.encoded(),
            Self::User(v) => v.encoded(),
            Self::VaultDirectory(v) => v.encoded(),
            Self::AssetDirectory(v) => v.encoded(),
            Self::AuthzGrantTemplate(v) => v.encoded(),
            Self::AuthzGrant(v) => v.encoded(),
            Self::SystemConfig(v) => v.encoded(),
            Self::InstanceStatus(v) => v.encoded(),
            Self::NodeObservedStatus(v) => v.encoded(),
            Self::AgentSession(v) => v.encoded(),
            Self::UserSession(v) => v.encoded(),
            Self::NixStoreGeneration(v) => v.encoded(),
            Self::SecretKeyslot(v) => v.encoded(),
            Self::SpaceDomainPolicy(v) => v.encoded(),
            Self::NodeAccessPolicy(v) => v.encoded(),
            Self::LogChunk(v) => v.encoded(),
            Self::DeploymentMetricsChunk(v) => v.encoded(),
            Self::NodeMetricsChunk(v) => v.encoded(),
            Self::AcmeIssuanceAttempt(v) => v.encoded(),
            Self::UserInvite(v) => v.encoded(),
            Self::UserRecovery(v) => v.encoded(),
            Self::NodeInvite(v) => v.encoded(),
            Self::NodeProfile(v) => v.encoded(),
            Self::NodeReportedStatus(v) => v.encoded(),
            Self::ServiceAccount(v) => v.encoded(),
            Self::InstanceSession(v) => v.encoded(),
            Self::RootKey(v) => v.encoded(),
            Self::AgentSessionInvite(v) => v.encoded(),
            Self::AssetContent(v) => v.encoded(),
            Self::CustodialKey(v) => v.encoded(),
            Self::CustodialKeyRecovery(v) => v.encoded(),
            Self::CustodyAssignment(v) => v.encoded(),
            Self::CustodianPair(v) => v.encoded(),
            Self::CustodianContribution(v) => v.encoded(),
            Self::ControlRecord(v) => v.encoded(),
            Self::Ingress(v) => v.encoded(),
            Self::UserKey(v) => v.encoded(),
            Self::UserSigningKey(v) => v.encoded(),
            Self::AgentSigningKey(v) => v.encoded(),
            Self::UserInviteKey(v) => v.encoded(),
            Self::UserRecoveryKey(v) => v.encoded(),
            Self::NodeInviteKey(v) => v.encoded(),
        }
    }
    pub fn decode(series: u32, bytes: &[u8]) -> Result<Self, Malformed> {
        match series {
            1 => Ok(Deployment::decode(bytes)?.into()),
            2 => Ok(Instance::decode(bytes)?.into()),
            3 => Ok(Node::decode(bytes)?.into()),
            4 => Ok(Secret::decode(bytes)?.into()),
            5 => Ok(PlainValue::decode(bytes)?.into()),
            6 => Ok(Asset::decode(bytes)?.into()),
            7 => Ok(NetworkPolicy::decode(bytes)?.into()),
            8 => Ok(Space::decode(bytes)?.into()),
            9 => Ok(User::decode(bytes)?.into()),
            10 => Ok(VaultDirectory::decode(bytes)?.into()),
            11 => Ok(AssetDirectory::decode(bytes)?.into()),
            12 => Ok(AuthzGrantTemplate::decode(bytes)?.into()),
            13 => Ok(AuthzGrant::decode(bytes)?.into()),
            14 => Ok(SystemConfig::decode(bytes)?.into()),
            15 => Ok(InstanceStatus::decode(bytes)?.into()),
            16 => Ok(NodeObservedStatus::decode(bytes)?.into()),
            17 => Ok(AgentSession::decode(bytes)?.into()),
            18 => Ok(UserSession::decode(bytes)?.into()),
            19 => Ok(NixStoreGeneration::decode(bytes)?.into()),
            20 => Ok(SecretKeyslot::decode(bytes)?.into()),
            21 => Ok(SpaceDomainPolicy::decode(bytes)?.into()),
            22 => Ok(NodeAccessPolicy::decode(bytes)?.into()),
            23 => Ok(LogChunk::decode(bytes)?.into()),
            24 => Ok(DeploymentMetricsChunk::decode(bytes)?.into()),
            25 => Ok(NodeMetricsChunk::decode(bytes)?.into()),
            26 => Ok(AcmeIssuanceAttempt::decode(bytes)?.into()),
            27 => Ok(UserInvite::decode(bytes)?.into()),
            28 => Ok(UserRecovery::decode(bytes)?.into()),
            29 => Ok(NodeInvite::decode(bytes)?.into()),
            30 => Ok(NodeProfile::decode(bytes)?.into()),
            31 => Ok(NodeReportedStatus::decode(bytes)?.into()),
            32 => Ok(ServiceAccount::decode(bytes)?.into()),
            33 => Ok(InstanceSession::decode(bytes)?.into()),
            34 => Ok(RootKey::decode(bytes)?.into()),
            35 => Ok(AgentSessionInvite::decode(bytes)?.into()),
            36 => Ok(AssetContent::decode(bytes)?.into()),
            37 => Ok(CustodialKey::decode(bytes)?.into()),
            38 => Ok(CustodialKeyRecovery::decode(bytes)?.into()),
            39 => Ok(CustodyAssignment::decode(bytes)?.into()),
            40 => Ok(CustodianPair::decode(bytes)?.into()),
            41 => Ok(CustodianContribution::decode(bytes)?.into()),
            42 => Ok(ControlRecord::decode(bytes)?.into()),
            43 => Ok(Ingress::decode(bytes)?.into()),
            44 => Ok(UserKey::decode(bytes)?.into()),
            45 => Ok(UserSigningKey::decode(bytes)?.into()),
            46 => Ok(AgentSigningKey::decode(bytes)?.into()),
            47 => Ok(UserInviteKey::decode(bytes)?.into()),
            48 => Ok(UserRecoveryKey::decode(bytes)?.into()),
            49 => Ok(NodeInviteKey::decode(bytes)?.into()),
            _ => Err(Malformed),
        }
    }
}

impl From<Deployment> for Entity {
    fn from(v: Deployment) -> Self {
        Self::Deployment(Box::new(v))
    }
}
impl EntityRecord for Deployment {
    const TYPE: EntityType = EntityType::Deployment;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Deployment(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<Instance> for Entity {
    fn from(v: Instance) -> Self {
        Self::Instance(Box::new(v))
    }
}
impl EntityRecord for Instance {
    const TYPE: EntityType = EntityType::Instance;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Instance(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<Node> for Entity {
    fn from(v: Node) -> Self {
        Self::Node(Box::new(v))
    }
}
impl EntityRecord for Node {
    const TYPE: EntityType = EntityType::Node;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Node(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<Secret> for Entity {
    fn from(v: Secret) -> Self {
        Self::Secret(Box::new(v))
    }
}
impl EntityRecord for Secret {
    const TYPE: EntityType = EntityType::Secret;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Secret(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<PlainValue> for Entity {
    fn from(v: PlainValue) -> Self {
        Self::PlainValue(Box::new(v))
    }
}
impl EntityRecord for PlainValue {
    const TYPE: EntityType = EntityType::PlainValue;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::PlainValue(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<Asset> for Entity {
    fn from(v: Asset) -> Self {
        Self::Asset(Box::new(v))
    }
}
impl EntityRecord for Asset {
    const TYPE: EntityType = EntityType::Asset;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Asset(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NetworkPolicy> for Entity {
    fn from(v: NetworkPolicy) -> Self {
        Self::NetworkPolicy(Box::new(v))
    }
}
impl EntityRecord for NetworkPolicy {
    const TYPE: EntityType = EntityType::NetworkPolicy;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NetworkPolicy(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<Space> for Entity {
    fn from(v: Space) -> Self {
        Self::Space(Box::new(v))
    }
}
impl EntityRecord for Space {
    const TYPE: EntityType = EntityType::Space;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Space(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<User> for Entity {
    fn from(v: User) -> Self {
        Self::User(Box::new(v))
    }
}
impl EntityRecord for User {
    const TYPE: EntityType = EntityType::User;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::User(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<VaultDirectory> for Entity {
    fn from(v: VaultDirectory) -> Self {
        Self::VaultDirectory(Box::new(v))
    }
}
impl EntityRecord for VaultDirectory {
    const TYPE: EntityType = EntityType::VaultDirectory;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::VaultDirectory(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AssetDirectory> for Entity {
    fn from(v: AssetDirectory) -> Self {
        Self::AssetDirectory(Box::new(v))
    }
}
impl EntityRecord for AssetDirectory {
    const TYPE: EntityType = EntityType::AssetDirectory;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AssetDirectory(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AuthzGrantTemplate> for Entity {
    fn from(v: AuthzGrantTemplate) -> Self {
        Self::AuthzGrantTemplate(Box::new(v))
    }
}
impl EntityRecord for AuthzGrantTemplate {
    const TYPE: EntityType = EntityType::AuthzGrantTemplate;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AuthzGrantTemplate(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AuthzGrant> for Entity {
    fn from(v: AuthzGrant) -> Self {
        Self::AuthzGrant(Box::new(v))
    }
}
impl EntityRecord for AuthzGrant {
    const TYPE: EntityType = EntityType::AuthzGrant;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AuthzGrant(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<SystemConfig> for Entity {
    fn from(v: SystemConfig) -> Self {
        Self::SystemConfig(Box::new(v))
    }
}
impl EntityRecord for SystemConfig {
    const TYPE: EntityType = EntityType::SystemConfig;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::SystemConfig(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<InstanceStatus> for Entity {
    fn from(v: InstanceStatus) -> Self {
        Self::InstanceStatus(Box::new(v))
    }
}
impl EntityRecord for InstanceStatus {
    const TYPE: EntityType = EntityType::InstanceStatus;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::InstanceStatus(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NodeObservedStatus> for Entity {
    fn from(v: NodeObservedStatus) -> Self {
        Self::NodeObservedStatus(Box::new(v))
    }
}
impl EntityRecord for NodeObservedStatus {
    const TYPE: EntityType = EntityType::NodeObservedStatus;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NodeObservedStatus(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AgentSession> for Entity {
    fn from(v: AgentSession) -> Self {
        Self::AgentSession(Box::new(v))
    }
}
impl EntityRecord for AgentSession {
    const TYPE: EntityType = EntityType::AgentSession;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AgentSession(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserSession> for Entity {
    fn from(v: UserSession) -> Self {
        Self::UserSession(Box::new(v))
    }
}
impl EntityRecord for UserSession {
    const TYPE: EntityType = EntityType::UserSession;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserSession(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NixStoreGeneration> for Entity {
    fn from(v: NixStoreGeneration) -> Self {
        Self::NixStoreGeneration(Box::new(v))
    }
}
impl EntityRecord for NixStoreGeneration {
    const TYPE: EntityType = EntityType::NixStoreGeneration;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NixStoreGeneration(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<SecretKeyslot> for Entity {
    fn from(v: SecretKeyslot) -> Self {
        Self::SecretKeyslot(Box::new(v))
    }
}
impl EntityRecord for SecretKeyslot {
    const TYPE: EntityType = EntityType::SecretKeyslot;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::SecretKeyslot(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<SpaceDomainPolicy> for Entity {
    fn from(v: SpaceDomainPolicy) -> Self {
        Self::SpaceDomainPolicy(Box::new(v))
    }
}
impl EntityRecord for SpaceDomainPolicy {
    const TYPE: EntityType = EntityType::SpaceDomainPolicy;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::SpaceDomainPolicy(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NodeAccessPolicy> for Entity {
    fn from(v: NodeAccessPolicy) -> Self {
        Self::NodeAccessPolicy(Box::new(v))
    }
}
impl EntityRecord for NodeAccessPolicy {
    const TYPE: EntityType = EntityType::NodeAccessPolicy;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NodeAccessPolicy(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<LogChunk> for Entity {
    fn from(v: LogChunk) -> Self {
        Self::LogChunk(Box::new(v))
    }
}
impl EntityRecord for LogChunk {
    const TYPE: EntityType = EntityType::LogChunk;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::LogChunk(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<DeploymentMetricsChunk> for Entity {
    fn from(v: DeploymentMetricsChunk) -> Self {
        Self::DeploymentMetricsChunk(Box::new(v))
    }
}
impl EntityRecord for DeploymentMetricsChunk {
    const TYPE: EntityType = EntityType::DeploymentMetricsChunk;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::DeploymentMetricsChunk(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NodeMetricsChunk> for Entity {
    fn from(v: NodeMetricsChunk) -> Self {
        Self::NodeMetricsChunk(Box::new(v))
    }
}
impl EntityRecord for NodeMetricsChunk {
    const TYPE: EntityType = EntityType::NodeMetricsChunk;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NodeMetricsChunk(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AcmeIssuanceAttempt> for Entity {
    fn from(v: AcmeIssuanceAttempt) -> Self {
        Self::AcmeIssuanceAttempt(Box::new(v))
    }
}
impl EntityRecord for AcmeIssuanceAttempt {
    const TYPE: EntityType = EntityType::AcmeIssuanceAttempt;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AcmeIssuanceAttempt(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserInvite> for Entity {
    fn from(v: UserInvite) -> Self {
        Self::UserInvite(Box::new(v))
    }
}
impl EntityRecord for UserInvite {
    const TYPE: EntityType = EntityType::UserInvite;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserInvite(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserRecovery> for Entity {
    fn from(v: UserRecovery) -> Self {
        Self::UserRecovery(Box::new(v))
    }
}
impl EntityRecord for UserRecovery {
    const TYPE: EntityType = EntityType::UserRecovery;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserRecovery(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NodeInvite> for Entity {
    fn from(v: NodeInvite) -> Self {
        Self::NodeInvite(Box::new(v))
    }
}
impl EntityRecord for NodeInvite {
    const TYPE: EntityType = EntityType::NodeInvite;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NodeInvite(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NodeProfile> for Entity {
    fn from(v: NodeProfile) -> Self {
        Self::NodeProfile(Box::new(v))
    }
}
impl EntityRecord for NodeProfile {
    const TYPE: EntityType = EntityType::NodeProfile;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NodeProfile(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NodeReportedStatus> for Entity {
    fn from(v: NodeReportedStatus) -> Self {
        Self::NodeReportedStatus(Box::new(v))
    }
}
impl EntityRecord for NodeReportedStatus {
    const TYPE: EntityType = EntityType::NodeReportedStatus;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NodeReportedStatus(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<ServiceAccount> for Entity {
    fn from(v: ServiceAccount) -> Self {
        Self::ServiceAccount(Box::new(v))
    }
}
impl EntityRecord for ServiceAccount {
    const TYPE: EntityType = EntityType::ServiceAccount;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::ServiceAccount(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<InstanceSession> for Entity {
    fn from(v: InstanceSession) -> Self {
        Self::InstanceSession(Box::new(v))
    }
}
impl EntityRecord for InstanceSession {
    const TYPE: EntityType = EntityType::InstanceSession;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::InstanceSession(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<RootKey> for Entity {
    fn from(v: RootKey) -> Self {
        Self::RootKey(Box::new(v))
    }
}
impl EntityRecord for RootKey {
    const TYPE: EntityType = EntityType::RootKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::RootKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AgentSessionInvite> for Entity {
    fn from(v: AgentSessionInvite) -> Self {
        Self::AgentSessionInvite(Box::new(v))
    }
}
impl EntityRecord for AgentSessionInvite {
    const TYPE: EntityType = EntityType::AgentSessionInvite;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AgentSessionInvite(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AssetContent> for Entity {
    fn from(v: AssetContent) -> Self {
        Self::AssetContent(Box::new(v))
    }
}
impl EntityRecord for AssetContent {
    const TYPE: EntityType = EntityType::AssetContent;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AssetContent(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<CustodialKey> for Entity {
    fn from(v: CustodialKey) -> Self {
        Self::CustodialKey(Box::new(v))
    }
}
impl EntityRecord for CustodialKey {
    const TYPE: EntityType = EntityType::CustodialKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::CustodialKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<CustodialKeyRecovery> for Entity {
    fn from(v: CustodialKeyRecovery) -> Self {
        Self::CustodialKeyRecovery(Box::new(v))
    }
}
impl EntityRecord for CustodialKeyRecovery {
    const TYPE: EntityType = EntityType::CustodialKeyRecovery;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::CustodialKeyRecovery(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<CustodyAssignment> for Entity {
    fn from(v: CustodyAssignment) -> Self {
        Self::CustodyAssignment(Box::new(v))
    }
}
impl EntityRecord for CustodyAssignment {
    const TYPE: EntityType = EntityType::CustodyAssignment;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::CustodyAssignment(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<CustodianPair> for Entity {
    fn from(v: CustodianPair) -> Self {
        Self::CustodianPair(Box::new(v))
    }
}
impl EntityRecord for CustodianPair {
    const TYPE: EntityType = EntityType::CustodianPair;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::CustodianPair(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<CustodianContribution> for Entity {
    fn from(v: CustodianContribution) -> Self {
        Self::CustodianContribution(Box::new(v))
    }
}
impl EntityRecord for CustodianContribution {
    const TYPE: EntityType = EntityType::CustodianContribution;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::CustodianContribution(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<ControlRecord> for Entity {
    fn from(v: ControlRecord) -> Self {
        Self::ControlRecord(Box::new(v))
    }
}
impl EntityRecord for ControlRecord {
    const TYPE: EntityType = EntityType::ControlRecord;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::ControlRecord(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<Ingress> for Entity {
    fn from(v: Ingress) -> Self {
        Self::Ingress(Box::new(v))
    }
}
impl EntityRecord for Ingress {
    const TYPE: EntityType = EntityType::Ingress;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Ingress(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserKey> for Entity {
    fn from(v: UserKey) -> Self {
        Self::UserKey(Box::new(v))
    }
}
impl EntityRecord for UserKey {
    const TYPE: EntityType = EntityType::UserKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserSigningKey> for Entity {
    fn from(v: UserSigningKey) -> Self {
        Self::UserSigningKey(Box::new(v))
    }
}
impl EntityRecord for UserSigningKey {
    const TYPE: EntityType = EntityType::UserSigningKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserSigningKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AgentSigningKey> for Entity {
    fn from(v: AgentSigningKey) -> Self {
        Self::AgentSigningKey(Box::new(v))
    }
}
impl EntityRecord for AgentSigningKey {
    const TYPE: EntityType = EntityType::AgentSigningKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AgentSigningKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserInviteKey> for Entity {
    fn from(v: UserInviteKey) -> Self {
        Self::UserInviteKey(Box::new(v))
    }
}
impl EntityRecord for UserInviteKey {
    const TYPE: EntityType = EntityType::UserInviteKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserInviteKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserRecoveryKey> for Entity {
    fn from(v: UserRecoveryKey) -> Self {
        Self::UserRecoveryKey(Box::new(v))
    }
}
impl EntityRecord for UserRecoveryKey {
    const TYPE: EntityType = EntityType::UserRecoveryKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserRecoveryKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<NodeInviteKey> for Entity {
    fn from(v: NodeInviteKey) -> Self {
        Self::NodeInviteKey(Box::new(v))
    }
}
impl EntityRecord for NodeInviteKey {
    const TYPE: EntityType = EntityType::NodeInviteKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NodeInviteKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

/// The value decoded from `CoreMutation.unredacted`. Never synthesize redacted fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreValue {
    Whole(Entity),

    Deployment(Box<crate::partitions::unredacted::Deployment>),
    Node(Box<crate::partitions::unredacted::Node>),
    Secret(Box<crate::partitions::unredacted::Secret>),
    PlainValue(Box<crate::partitions::unredacted::PlainValue>),
    Asset(Box<crate::partitions::unredacted::Asset>),
    User(Box<crate::partitions::unredacted::User>),
    VaultDirectory(Box<crate::partitions::unredacted::VaultDirectory>),
    AssetDirectory(Box<crate::partitions::unredacted::AssetDirectory>),
    SystemConfig(Box<crate::partitions::unredacted::SystemConfig>),
    SecretKeyslot(Box<crate::partitions::unredacted::SecretKeyslot>),
    UserInvite(Box<crate::partitions::unredacted::UserInvite>),
    UserRecovery(Box<crate::partitions::unredacted::UserRecovery>),
    NodeInvite(Box<crate::partitions::unredacted::NodeInvite>),
    NodeProfile(Box<crate::partitions::unredacted::NodeProfile>),
    InstanceSession(Box<crate::partitions::unredacted::InstanceSession>),
    AgentSessionInvite(Box<crate::partitions::unredacted::AgentSessionInvite>),
    AssetContent(Box<crate::partitions::unredacted::AssetContent>),
    CustodialKeyRecovery(Box<crate::partitions::unredacted::CustodialKeyRecovery>),
}
impl CoreValue {
    pub fn id(&self) -> u64 {
        match self {
            Self::Whole(v) => v.id(),
            Self::Deployment(v) => v.id,
            Self::Node(v) => v.id,
            Self::Secret(v) => v.id,
            Self::PlainValue(v) => v.id,
            Self::Asset(v) => v.id,
            Self::User(v) => v.id,
            Self::VaultDirectory(v) => v.id,
            Self::AssetDirectory(v) => v.id,
            Self::SystemConfig(v) => u64::from(v.id.0),
            Self::SecretKeyslot(v) => v.id,
            Self::UserInvite(v) => v.id,
            Self::UserRecovery(v) => v.id,
            Self::NodeInvite(v) => v.id,
            Self::NodeProfile(v) => v.id,
            Self::InstanceSession(v) => v.id,
            Self::AgentSessionInvite(v) => v.id,
            Self::AssetContent(v) => v.id,
            Self::CustodialKeyRecovery(v) => v.id,
        }
    }
    pub(crate) fn unassigned(&mut self) -> Result<Vec<u8>, Malformed> {
        match self {
            Self::Whole(e) => {
                e.assign(0)?;
                Ok(e.encoded())
            }
            Self::Deployment(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::Node(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::Secret(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::PlainValue(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::Asset(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::User(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::VaultDirectory(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::AssetDirectory(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::SystemConfig(v) => {
                v.id.0 = 0;
                Ok(v.encoded())
            }
            Self::SecretKeyslot(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::UserInvite(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::UserRecovery(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::NodeInvite(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::NodeProfile(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::InstanceSession(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::AgentSessionInvite(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::AssetContent(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
            Self::CustodialKeyRecovery(v) => {
                v.id = 0;
                Ok(v.encoded())
            }
        }
    }
    pub fn decode(series: u32, bytes: &[u8]) -> Result<Self, Malformed> {
        match series {
            1 => Ok(Self::Deployment(Box::new(
                crate::partitions::unredacted::Deployment::decode(bytes)?,
            ))),
            3 => Ok(Self::Node(Box::new(
                crate::partitions::unredacted::Node::decode(bytes)?,
            ))),
            4 => Ok(Self::Secret(Box::new(
                crate::partitions::unredacted::Secret::decode(bytes)?,
            ))),
            5 => Ok(Self::PlainValue(Box::new(
                crate::partitions::unredacted::PlainValue::decode(bytes)?,
            ))),
            6 => Ok(Self::Asset(Box::new(
                crate::partitions::unredacted::Asset::decode(bytes)?,
            ))),
            9 => Ok(Self::User(Box::new(
                crate::partitions::unredacted::User::decode(bytes)?,
            ))),
            10 => Ok(Self::VaultDirectory(Box::new(
                crate::partitions::unredacted::VaultDirectory::decode(bytes)?,
            ))),
            11 => Ok(Self::AssetDirectory(Box::new(
                crate::partitions::unredacted::AssetDirectory::decode(bytes)?,
            ))),
            14 => Ok(Self::SystemConfig(Box::new(
                crate::partitions::unredacted::SystemConfig::decode(bytes)?,
            ))),
            20 => Ok(Self::SecretKeyslot(Box::new(
                crate::partitions::unredacted::SecretKeyslot::decode(bytes)?,
            ))),
            27 => Ok(Self::UserInvite(Box::new(
                crate::partitions::unredacted::UserInvite::decode(bytes)?,
            ))),
            28 => Ok(Self::UserRecovery(Box::new(
                crate::partitions::unredacted::UserRecovery::decode(bytes)?,
            ))),
            29 => Ok(Self::NodeInvite(Box::new(
                crate::partitions::unredacted::NodeInvite::decode(bytes)?,
            ))),
            30 => Ok(Self::NodeProfile(Box::new(
                crate::partitions::unredacted::NodeProfile::decode(bytes)?,
            ))),
            33 => Ok(Self::InstanceSession(Box::new(
                crate::partitions::unredacted::InstanceSession::decode(bytes)?,
            ))),
            35 => Ok(Self::AgentSessionInvite(Box::new(
                crate::partitions::unredacted::AgentSessionInvite::decode(bytes)?,
            ))),
            36 => Ok(Self::AssetContent(Box::new(
                crate::partitions::unredacted::AssetContent::decode(bytes)?,
            ))),
            38 => Ok(Self::CustodialKeyRecovery(Box::new(
                crate::partitions::unredacted::CustodialKeyRecovery::decode(bytes)?,
            ))),
            2 | 7 | 8 | 12 | 13 | 19 | 21 | 22 | 26 | 32 | 34 | 37 | 39 | 40 | 41 | 42 | 43
            | 44 | 45 | 46 | 47 | 48 | 49 => Ok(Self::Whole(Entity::decode(series, bytes)?)),
            _ => Err(Malformed),
        }
    }
}

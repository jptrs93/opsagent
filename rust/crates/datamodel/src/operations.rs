// @generated from datamodel/model.root by generate_operations.py. Do not edit.
use crate::{
    Record,
    codec::Malformed,
    entities::{core::*, reported::*},
    views::{self, Buffer, ViewRecord},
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

/// A mutation as the canonical bytes of its entity: one form for the
/// validated write of a peer and for a write that this process authors.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Create(EntityView),
    Update {
        entity: EntityView,
        version: u32,
    },
    Delete {
        entity_type: EntityType,
        id: u64,
        version: u32,
    },
    Clone {
        entity: EntityView,
        source_id: u64,
    },
}

pub trait EntityRecord: Record + Clone + Into<Entity> + ViewRecord {
    const TYPE: EntityType;
    fn borrow(entity: &Entity) -> &Self;
    fn viewed(entity: &EntityView) -> &Self::View;
}

fn boxed<T: Record>(bytes: &[u8]) -> Result<Box<T>, Malformed> {
    Ok(Box::new(T::decode(bytes)?))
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
    SystemConfig = 14,
    InstanceStatus = 15,
    NodeObservedStatus = 16,
    AgentSession = 17,
    UserSession = 18,
    NixStoreGeneration = 19,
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
    SpaceServiceAccount = 32,
    InstanceSession = 33,
    AgentSessionInvite = 35,
    AssetContent = 36,
    CustodialKey = 37,
    CustodialKeyRecovery = 38,
    CustodianPair = 40,
    CustodianContribution = 41,
    Ingress = 43,
    UserKey = 44,
    UserSigningKey = 45,
    AgentSigningKey = 46,
    UserInviteKey = 47,
    UserRecoveryKey = 48,
    NodeInviteKey = 49,
    AgentSessionInviteKey = 50,
    GuardKey = 51,
    GuardKeyRecovery = 52,
    ControlWrite = 53,
    PrincipalInventory = 54,
    ParticipantConnectivity = 55,
    ClusterGrant = 56,
    SpaceGrant = 57,
    ClusterGrantTemplate = 58,
    SpaceGrantTemplate = 59,
    DomainAllocation = 60,
    Source = 61,
    ClusterServiceAccount = 62,
    SecretPlacement = 63,
    PlainValuePlacement = 64,
    AssetPlacement = 65,
    UserProfile = 66,
}
impl EntityType {
    pub const ALL: [Self; 59] = [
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
        Self::SystemConfig,
        Self::InstanceStatus,
        Self::NodeObservedStatus,
        Self::AgentSession,
        Self::UserSession,
        Self::NixStoreGeneration,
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
        Self::SpaceServiceAccount,
        Self::InstanceSession,
        Self::AgentSessionInvite,
        Self::AssetContent,
        Self::CustodialKey,
        Self::CustodialKeyRecovery,
        Self::CustodianPair,
        Self::CustodianContribution,
        Self::Ingress,
        Self::UserKey,
        Self::UserSigningKey,
        Self::AgentSigningKey,
        Self::UserInviteKey,
        Self::UserRecoveryKey,
        Self::NodeInviteKey,
        Self::AgentSessionInviteKey,
        Self::GuardKey,
        Self::GuardKeyRecovery,
        Self::ControlWrite,
        Self::PrincipalInventory,
        Self::ParticipantConnectivity,
        Self::ClusterGrant,
        Self::SpaceGrant,
        Self::ClusterGrantTemplate,
        Self::SpaceGrantTemplate,
        Self::DomainAllocation,
        Self::Source,
        Self::ClusterServiceAccount,
        Self::SecretPlacement,
        Self::PlainValuePlacement,
        Self::AssetPlacement,
        Self::UserProfile,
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
            14 => Some(Self::SystemConfig),
            15 => Some(Self::InstanceStatus),
            16 => Some(Self::NodeObservedStatus),
            17 => Some(Self::AgentSession),
            18 => Some(Self::UserSession),
            19 => Some(Self::NixStoreGeneration),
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
            32 => Some(Self::SpaceServiceAccount),
            33 => Some(Self::InstanceSession),
            35 => Some(Self::AgentSessionInvite),
            36 => Some(Self::AssetContent),
            37 => Some(Self::CustodialKey),
            38 => Some(Self::CustodialKeyRecovery),
            40 => Some(Self::CustodianPair),
            41 => Some(Self::CustodianContribution),
            43 => Some(Self::Ingress),
            44 => Some(Self::UserKey),
            45 => Some(Self::UserSigningKey),
            46 => Some(Self::AgentSigningKey),
            47 => Some(Self::UserInviteKey),
            48 => Some(Self::UserRecoveryKey),
            49 => Some(Self::NodeInviteKey),
            50 => Some(Self::AgentSessionInviteKey),
            51 => Some(Self::GuardKey),
            52 => Some(Self::GuardKeyRecovery),
            53 => Some(Self::ControlWrite),
            54 => Some(Self::PrincipalInventory),
            55 => Some(Self::ParticipantConnectivity),
            56 => Some(Self::ClusterGrant),
            57 => Some(Self::SpaceGrant),
            58 => Some(Self::ClusterGrantTemplate),
            59 => Some(Self::SpaceGrantTemplate),
            60 => Some(Self::DomainAllocation),
            61 => Some(Self::Source),
            62 => Some(Self::ClusterServiceAccount),
            63 => Some(Self::SecretPlacement),
            64 => Some(Self::PlainValuePlacement),
            65 => Some(Self::AssetPlacement),
            66 => Some(Self::UserProfile),
            _ => None,
        }
    }
    pub fn is_reported(tag: u32) -> bool {
        matches!(tag, 15 | 16 | 17 | 18 | 23 | 24 | 25 | 31)
    }
    pub fn is_singleton(tag: u32) -> bool {
        matches!(tag, 14 | 53)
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
    SystemConfig(Box<SystemConfig>),
    InstanceStatus(Box<InstanceStatus>),
    NodeObservedStatus(Box<NodeObservedStatus>),
    AgentSession(Box<AgentSession>),
    UserSession(Box<UserSession>),
    NixStoreGeneration(Box<NixStoreGeneration>),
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
    SpaceServiceAccount(Box<SpaceServiceAccount>),
    InstanceSession(Box<InstanceSession>),
    AgentSessionInvite(Box<AgentSessionInvite>),
    AssetContent(Box<AssetContent>),
    CustodialKey(Box<CustodialKey>),
    CustodialKeyRecovery(Box<CustodialKeyRecovery>),
    CustodianPair(Box<CustodianPair>),
    CustodianContribution(Box<CustodianContribution>),
    Ingress(Box<Ingress>),
    UserKey(Box<UserKey>),
    UserSigningKey(Box<UserSigningKey>),
    AgentSigningKey(Box<AgentSigningKey>),
    UserInviteKey(Box<UserInviteKey>),
    UserRecoveryKey(Box<UserRecoveryKey>),
    NodeInviteKey(Box<NodeInviteKey>),
    AgentSessionInviteKey(Box<AgentSessionInviteKey>),
    GuardKey(Box<GuardKey>),
    GuardKeyRecovery(Box<GuardKeyRecovery>),
    ControlWrite(Box<ControlWrite>),
    PrincipalInventory(Box<PrincipalInventory>),
    ParticipantConnectivity(Box<ParticipantConnectivity>),
    ClusterGrant(Box<ClusterGrant>),
    SpaceGrant(Box<SpaceGrant>),
    ClusterGrantTemplate(Box<ClusterGrantTemplate>),
    SpaceGrantTemplate(Box<SpaceGrantTemplate>),
    DomainAllocation(Box<DomainAllocation>),
    Source(Box<Source>),
    ClusterServiceAccount(Box<ClusterServiceAccount>),
    SecretPlacement(Box<SecretPlacement>),
    PlainValuePlacement(Box<PlainValuePlacement>),
    AssetPlacement(Box<AssetPlacement>),
    UserProfile(Box<UserProfile>),
}
impl Entity {
    pub fn validate_partitions(&self) -> Result<(), Malformed> {
        match self {
            Self::Deployment(v) => v.validate_partitions(),
            Self::Node(v) => v.validate_partitions(),
            Self::Secret(v) => v.validate_partitions(),
            Self::PlainValue(v) => v.validate_partitions(),
            Self::User(v) => v.validate_partitions(),
            Self::VaultDirectory(v) => v.validate_partitions(),
            Self::AssetDirectory(v) => v.validate_partitions(),
            Self::SystemConfig(v) => v.validate_partitions(),
            Self::InstanceStatus(v) => v.validate_partitions(),
            Self::NodeObservedStatus(v) => v.validate_partitions(),
            Self::AgentSession(v) => v.validate_partitions(),
            Self::UserSession(v) => v.validate_partitions(),
            Self::LogChunk(v) => v.validate_partitions(),
            Self::DeploymentMetricsChunk(v) => v.validate_partitions(),
            Self::NodeMetricsChunk(v) => v.validate_partitions(),
            Self::UserInvite(v) => v.validate_partitions(),
            Self::NodeInvite(v) => v.validate_partitions(),
            Self::NodeProfile(v) => v.validate_partitions(),
            Self::NodeReportedStatus(v) => v.validate_partitions(),
            Self::InstanceSession(v) => v.validate_partitions(),
            Self::AgentSessionInvite(v) => v.validate_partitions(),
            Self::AssetContent(v) => v.validate_partitions(),
            Self::CustodialKeyRecovery(v) => v.validate_partitions(),
            Self::GuardKeyRecovery(v) => v.validate_partitions(),
            Self::PrincipalInventory(v) => v.validate_partitions(),
            Self::SecretPlacement(v) => v.validate_partitions(),
            Self::PlainValuePlacement(v) => v.validate_partitions(),
            Self::AssetPlacement(v) => v.validate_partitions(),
            Self::UserProfile(v) => v.validate_partitions(),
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
            Self::SystemConfig(_) => EntityType::SystemConfig,
            Self::InstanceStatus(_) => EntityType::InstanceStatus,
            Self::NodeObservedStatus(_) => EntityType::NodeObservedStatus,
            Self::AgentSession(_) => EntityType::AgentSession,
            Self::UserSession(_) => EntityType::UserSession,
            Self::NixStoreGeneration(_) => EntityType::NixStoreGeneration,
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
            Self::SpaceServiceAccount(_) => EntityType::SpaceServiceAccount,
            Self::InstanceSession(_) => EntityType::InstanceSession,
            Self::AgentSessionInvite(_) => EntityType::AgentSessionInvite,
            Self::AssetContent(_) => EntityType::AssetContent,
            Self::CustodialKey(_) => EntityType::CustodialKey,
            Self::CustodialKeyRecovery(_) => EntityType::CustodialKeyRecovery,
            Self::CustodianPair(_) => EntityType::CustodianPair,
            Self::CustodianContribution(_) => EntityType::CustodianContribution,
            Self::Ingress(_) => EntityType::Ingress,
            Self::UserKey(_) => EntityType::UserKey,
            Self::UserSigningKey(_) => EntityType::UserSigningKey,
            Self::AgentSigningKey(_) => EntityType::AgentSigningKey,
            Self::UserInviteKey(_) => EntityType::UserInviteKey,
            Self::UserRecoveryKey(_) => EntityType::UserRecoveryKey,
            Self::NodeInviteKey(_) => EntityType::NodeInviteKey,
            Self::AgentSessionInviteKey(_) => EntityType::AgentSessionInviteKey,
            Self::GuardKey(_) => EntityType::GuardKey,
            Self::GuardKeyRecovery(_) => EntityType::GuardKeyRecovery,
            Self::ControlWrite(_) => EntityType::ControlWrite,
            Self::PrincipalInventory(_) => EntityType::PrincipalInventory,
            Self::ParticipantConnectivity(_) => EntityType::ParticipantConnectivity,
            Self::ClusterGrant(_) => EntityType::ClusterGrant,
            Self::SpaceGrant(_) => EntityType::SpaceGrant,
            Self::ClusterGrantTemplate(_) => EntityType::ClusterGrantTemplate,
            Self::SpaceGrantTemplate(_) => EntityType::SpaceGrantTemplate,
            Self::DomainAllocation(_) => EntityType::DomainAllocation,
            Self::Source(_) => EntityType::Source,
            Self::ClusterServiceAccount(_) => EntityType::ClusterServiceAccount,
            Self::SecretPlacement(_) => EntityType::SecretPlacement,
            Self::PlainValuePlacement(_) => EntityType::PlainValuePlacement,
            Self::AssetPlacement(_) => EntityType::AssetPlacement,
            Self::UserProfile(_) => EntityType::UserProfile,
        }
    }
    pub fn id(&self) -> u64 {
        match self {
            Self::Deployment(v) => v.unredacted.id,
            Self::Instance(v) => v.id,
            Self::Node(v) => v.unredacted.id,
            Self::Secret(v) => v.unredacted.id,
            Self::PlainValue(v) => v.unredacted.id,
            Self::Asset(v) => v.id,
            Self::NetworkPolicy(v) => v.id,
            Self::Space(v) => v.id.0,
            Self::User(v) => v.unredacted.id,
            Self::VaultDirectory(v) => v.unredacted.id,
            Self::AssetDirectory(v) => v.unredacted.id,
            Self::SystemConfig(_) => 1,
            Self::InstanceStatus(v) => v.unredacted.instance_id,
            Self::NodeObservedStatus(v) => v.unredacted.node_id,
            Self::AgentSession(v) => v.unredacted.id,
            Self::UserSession(v) => v.unredacted.id,
            Self::NixStoreGeneration(v) => v.id,
            Self::NodeAccessPolicy(v) => v.id,
            Self::LogChunk(v) => v.unredacted.id,
            Self::DeploymentMetricsChunk(v) => v.unredacted.id,
            Self::NodeMetricsChunk(v) => v.unredacted.id,
            Self::AcmeIssuanceAttempt(v) => v.id,
            Self::UserInvite(v) => v.unredacted.id,
            Self::UserRecovery(v) => v.id,
            Self::NodeInvite(v) => v.unredacted.id,
            Self::NodeProfile(v) => v.unredacted.id,
            Self::NodeReportedStatus(v) => v.unredacted.node_id,
            Self::SpaceServiceAccount(v) => v.id,
            Self::InstanceSession(v) => v.unredacted.id,
            Self::AgentSessionInvite(v) => v.unredacted.id,
            Self::AssetContent(v) => v.unredacted.id,
            Self::CustodialKey(v) => v.id,
            Self::CustodialKeyRecovery(v) => v.unredacted.id,
            Self::CustodianPair(v) => v.id,
            Self::CustodianContribution(v) => v.id,
            Self::Ingress(v) => v.id,
            Self::UserKey(v) => v.id,
            Self::UserSigningKey(v) => v.id,
            Self::AgentSigningKey(v) => v.id,
            Self::UserInviteKey(v) => v.id,
            Self::UserRecoveryKey(v) => v.id,
            Self::NodeInviteKey(v) => v.id,
            Self::AgentSessionInviteKey(v) => v.id,
            Self::GuardKey(v) => v.id,
            Self::GuardKeyRecovery(v) => v.unredacted.id,
            Self::ControlWrite(_) => 1,
            Self::PrincipalInventory(v) => v.unredacted.id,
            Self::ParticipantConnectivity(v) => v.id,
            Self::ClusterGrant(v) => v.id,
            Self::SpaceGrant(v) => v.id,
            Self::ClusterGrantTemplate(v) => v.id,
            Self::SpaceGrantTemplate(v) => v.id,
            Self::DomainAllocation(v) => v.id,
            Self::Source(v) => v.id,
            Self::ClusterServiceAccount(v) => v.id,
            Self::SecretPlacement(v) => v.unredacted.secret_id,
            Self::PlainValuePlacement(v) => v.unredacted.plain_value_id,
            Self::AssetPlacement(v) => v.unredacted.asset_id,
            Self::UserProfile(v) => v.unredacted.user_id,
        }
    }
    /// A singleton has no key to assign: only the ID 1 names it.
    pub fn assign(&mut self, id: u64) -> Result<(), Malformed> {
        match self {
            Self::Deployment(v) => v.unredacted.id = id,
            Self::Instance(v) => v.id = id,
            Self::Node(v) => v.unredacted.id = id,
            Self::Secret(v) => v.unredacted.id = id,
            Self::PlainValue(v) => v.unredacted.id = id,
            Self::Asset(v) => v.id = id,
            Self::NetworkPolicy(v) => v.id = id,
            Self::Space(v) => v.id.0 = id,
            Self::User(v) => v.unredacted.id = id,
            Self::VaultDirectory(v) => v.unredacted.id = id,
            Self::AssetDirectory(v) => v.unredacted.id = id,
            Self::SystemConfig(_) => {
                if id != 1 {
                    return Err(Malformed);
                }
            }
            Self::InstanceStatus(v) => v.unredacted.instance_id = id,
            Self::NodeObservedStatus(v) => v.unredacted.node_id = id,
            Self::AgentSession(v) => v.unredacted.id = id,
            Self::UserSession(v) => v.unredacted.id = id,
            Self::NixStoreGeneration(v) => v.id = id,
            Self::NodeAccessPolicy(v) => v.id = id,
            Self::LogChunk(v) => v.unredacted.id = id,
            Self::DeploymentMetricsChunk(v) => v.unredacted.id = id,
            Self::NodeMetricsChunk(v) => v.unredacted.id = id,
            Self::AcmeIssuanceAttempt(v) => v.id = id,
            Self::UserInvite(v) => v.unredacted.id = id,
            Self::UserRecovery(v) => v.id = id,
            Self::NodeInvite(v) => v.unredacted.id = id,
            Self::NodeProfile(v) => v.unredacted.id = id,
            Self::NodeReportedStatus(v) => v.unredacted.node_id = id,
            Self::SpaceServiceAccount(v) => v.id = id,
            Self::InstanceSession(v) => v.unredacted.id = id,
            Self::AgentSessionInvite(v) => v.unredacted.id = id,
            Self::AssetContent(v) => v.unredacted.id = id,
            Self::CustodialKey(v) => v.id = id,
            Self::CustodialKeyRecovery(v) => v.unredacted.id = id,
            Self::CustodianPair(v) => v.id = id,
            Self::CustodianContribution(v) => v.id = id,
            Self::Ingress(v) => v.id = id,
            Self::UserKey(v) => v.id = id,
            Self::UserSigningKey(v) => v.id = id,
            Self::AgentSigningKey(v) => v.id = id,
            Self::UserInviteKey(v) => v.id = id,
            Self::UserRecoveryKey(v) => v.id = id,
            Self::NodeInviteKey(v) => v.id = id,
            Self::AgentSessionInviteKey(v) => v.id = id,
            Self::GuardKey(v) => v.id = id,
            Self::GuardKeyRecovery(v) => v.unredacted.id = id,
            Self::ControlWrite(_) => {
                if id != 1 {
                    return Err(Malformed);
                }
            }
            Self::PrincipalInventory(v) => v.unredacted.id = id,
            Self::ParticipantConnectivity(v) => v.id = id,
            Self::ClusterGrant(v) => v.id = id,
            Self::SpaceGrant(v) => v.id = id,
            Self::ClusterGrantTemplate(v) => v.id = id,
            Self::SpaceGrantTemplate(v) => v.id = id,
            Self::DomainAllocation(v) => v.id = id,
            Self::Source(v) => v.id = id,
            Self::ClusterServiceAccount(v) => v.id = id,
            Self::SecretPlacement(v) => v.unredacted.secret_id = id,
            Self::PlainValuePlacement(v) => v.unredacted.plain_value_id = id,
            Self::AssetPlacement(v) => v.unredacted.asset_id = id,
            Self::UserProfile(v) => v.unredacted.user_id = id,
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
            Self::SystemConfig(v) => v.encoded(),
            Self::InstanceStatus(v) => v.encoded(),
            Self::NodeObservedStatus(v) => v.encoded(),
            Self::AgentSession(v) => v.encoded(),
            Self::UserSession(v) => v.encoded(),
            Self::NixStoreGeneration(v) => v.encoded(),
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
            Self::SpaceServiceAccount(v) => v.encoded(),
            Self::InstanceSession(v) => v.encoded(),
            Self::AgentSessionInvite(v) => v.encoded(),
            Self::AssetContent(v) => v.encoded(),
            Self::CustodialKey(v) => v.encoded(),
            Self::CustodialKeyRecovery(v) => v.encoded(),
            Self::CustodianPair(v) => v.encoded(),
            Self::CustodianContribution(v) => v.encoded(),
            Self::Ingress(v) => v.encoded(),
            Self::UserKey(v) => v.encoded(),
            Self::UserSigningKey(v) => v.encoded(),
            Self::AgentSigningKey(v) => v.encoded(),
            Self::UserInviteKey(v) => v.encoded(),
            Self::UserRecoveryKey(v) => v.encoded(),
            Self::NodeInviteKey(v) => v.encoded(),
            Self::AgentSessionInviteKey(v) => v.encoded(),
            Self::GuardKey(v) => v.encoded(),
            Self::GuardKeyRecovery(v) => v.encoded(),
            Self::ControlWrite(v) => v.encoded(),
            Self::PrincipalInventory(v) => v.encoded(),
            Self::ParticipantConnectivity(v) => v.encoded(),
            Self::ClusterGrant(v) => v.encoded(),
            Self::SpaceGrant(v) => v.encoded(),
            Self::ClusterGrantTemplate(v) => v.encoded(),
            Self::SpaceGrantTemplate(v) => v.encoded(),
            Self::DomainAllocation(v) => v.encoded(),
            Self::Source(v) => v.encoded(),
            Self::ClusterServiceAccount(v) => v.encoded(),
            Self::SecretPlacement(v) => v.encoded(),
            Self::PlainValuePlacement(v) => v.encoded(),
            Self::AssetPlacement(v) => v.encoded(),
            Self::UserProfile(v) => v.encoded(),
        }
    }
    pub fn decode(series: u32, bytes: &[u8]) -> Result<Self, Malformed> {
        match series {
            1 => Ok(Self::Deployment(boxed(bytes)?)),
            2 => Ok(Self::Instance(boxed(bytes)?)),
            3 => Ok(Self::Node(boxed(bytes)?)),
            4 => Ok(Self::Secret(boxed(bytes)?)),
            5 => Ok(Self::PlainValue(boxed(bytes)?)),
            6 => Ok(Self::Asset(boxed(bytes)?)),
            7 => Ok(Self::NetworkPolicy(boxed(bytes)?)),
            8 => Ok(Self::Space(boxed(bytes)?)),
            9 => Ok(Self::User(boxed(bytes)?)),
            10 => Ok(Self::VaultDirectory(boxed(bytes)?)),
            11 => Ok(Self::AssetDirectory(boxed(bytes)?)),
            14 => Ok(Self::SystemConfig(boxed(bytes)?)),
            15 => Ok(Self::InstanceStatus(boxed(bytes)?)),
            16 => Ok(Self::NodeObservedStatus(boxed(bytes)?)),
            17 => Ok(Self::AgentSession(boxed(bytes)?)),
            18 => Ok(Self::UserSession(boxed(bytes)?)),
            19 => Ok(Self::NixStoreGeneration(boxed(bytes)?)),
            22 => Ok(Self::NodeAccessPolicy(boxed(bytes)?)),
            23 => Ok(Self::LogChunk(boxed(bytes)?)),
            24 => Ok(Self::DeploymentMetricsChunk(boxed(bytes)?)),
            25 => Ok(Self::NodeMetricsChunk(boxed(bytes)?)),
            26 => Ok(Self::AcmeIssuanceAttempt(boxed(bytes)?)),
            27 => Ok(Self::UserInvite(boxed(bytes)?)),
            28 => Ok(Self::UserRecovery(boxed(bytes)?)),
            29 => Ok(Self::NodeInvite(boxed(bytes)?)),
            30 => Ok(Self::NodeProfile(boxed(bytes)?)),
            31 => Ok(Self::NodeReportedStatus(boxed(bytes)?)),
            32 => Ok(Self::SpaceServiceAccount(boxed(bytes)?)),
            33 => Ok(Self::InstanceSession(boxed(bytes)?)),
            35 => Ok(Self::AgentSessionInvite(boxed(bytes)?)),
            36 => Ok(Self::AssetContent(boxed(bytes)?)),
            37 => Ok(Self::CustodialKey(boxed(bytes)?)),
            38 => Ok(Self::CustodialKeyRecovery(boxed(bytes)?)),
            40 => Ok(Self::CustodianPair(boxed(bytes)?)),
            41 => Ok(Self::CustodianContribution(boxed(bytes)?)),
            43 => Ok(Self::Ingress(boxed(bytes)?)),
            44 => Ok(Self::UserKey(boxed(bytes)?)),
            45 => Ok(Self::UserSigningKey(boxed(bytes)?)),
            46 => Ok(Self::AgentSigningKey(boxed(bytes)?)),
            47 => Ok(Self::UserInviteKey(boxed(bytes)?)),
            48 => Ok(Self::UserRecoveryKey(boxed(bytes)?)),
            49 => Ok(Self::NodeInviteKey(boxed(bytes)?)),
            50 => Ok(Self::AgentSessionInviteKey(boxed(bytes)?)),
            51 => Ok(Self::GuardKey(boxed(bytes)?)),
            52 => Ok(Self::GuardKeyRecovery(boxed(bytes)?)),
            53 => Ok(Self::ControlWrite(boxed(bytes)?)),
            54 => Ok(Self::PrincipalInventory(boxed(bytes)?)),
            55 => Ok(Self::ParticipantConnectivity(boxed(bytes)?)),
            56 => Ok(Self::ClusterGrant(boxed(bytes)?)),
            57 => Ok(Self::SpaceGrant(boxed(bytes)?)),
            58 => Ok(Self::ClusterGrantTemplate(boxed(bytes)?)),
            59 => Ok(Self::SpaceGrantTemplate(boxed(bytes)?)),
            60 => Ok(Self::DomainAllocation(boxed(bytes)?)),
            61 => Ok(Self::Source(boxed(bytes)?)),
            62 => Ok(Self::ClusterServiceAccount(boxed(bytes)?)),
            63 => Ok(Self::SecretPlacement(boxed(bytes)?)),
            64 => Ok(Self::PlainValuePlacement(boxed(bytes)?)),
            65 => Ok(Self::AssetPlacement(boxed(bytes)?)),
            66 => Ok(Self::UserProfile(boxed(bytes)?)),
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Deployment(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Instance(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Node(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Secret(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::PlainValue(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Asset(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NetworkPolicy(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Space(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::User(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::VaultDirectory(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AssetDirectory(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::SystemConfig(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::InstanceStatus(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NodeObservedStatus(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AgentSession(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserSession(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NixStoreGeneration(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NodeAccessPolicy(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::LogChunk(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::DeploymentMetricsChunk(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NodeMetricsChunk(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AcmeIssuanceAttempt(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserInvite(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserRecovery(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NodeInvite(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NodeProfile(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NodeReportedStatus(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<SpaceServiceAccount> for Entity {
    fn from(v: SpaceServiceAccount) -> Self {
        Self::SpaceServiceAccount(Box::new(v))
    }
}
impl EntityRecord for SpaceServiceAccount {
    const TYPE: EntityType = EntityType::SpaceServiceAccount;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::SpaceServiceAccount(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::SpaceServiceAccount(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::InstanceSession(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AgentSessionInvite(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AssetContent(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::CustodialKey(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::CustodialKeyRecovery(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::CustodianPair(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::CustodianContribution(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Ingress(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserKey(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserSigningKey(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AgentSigningKey(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserInviteKey(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserRecoveryKey(v) = entity else {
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
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::NodeInviteKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AgentSessionInviteKey> for Entity {
    fn from(v: AgentSessionInviteKey) -> Self {
        Self::AgentSessionInviteKey(Box::new(v))
    }
}
impl EntityRecord for AgentSessionInviteKey {
    const TYPE: EntityType = EntityType::AgentSessionInviteKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AgentSessionInviteKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AgentSessionInviteKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<GuardKey> for Entity {
    fn from(v: GuardKey) -> Self {
        Self::GuardKey(Box::new(v))
    }
}
impl EntityRecord for GuardKey {
    const TYPE: EntityType = EntityType::GuardKey;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::GuardKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::GuardKey(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<GuardKeyRecovery> for Entity {
    fn from(v: GuardKeyRecovery) -> Self {
        Self::GuardKeyRecovery(Box::new(v))
    }
}
impl EntityRecord for GuardKeyRecovery {
    const TYPE: EntityType = EntityType::GuardKeyRecovery;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::GuardKeyRecovery(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::GuardKeyRecovery(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<ControlWrite> for Entity {
    fn from(v: ControlWrite) -> Self {
        Self::ControlWrite(Box::new(v))
    }
}
impl EntityRecord for ControlWrite {
    const TYPE: EntityType = EntityType::ControlWrite;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::ControlWrite(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::ControlWrite(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<PrincipalInventory> for Entity {
    fn from(v: PrincipalInventory) -> Self {
        Self::PrincipalInventory(Box::new(v))
    }
}
impl EntityRecord for PrincipalInventory {
    const TYPE: EntityType = EntityType::PrincipalInventory;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::PrincipalInventory(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::PrincipalInventory(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<ParticipantConnectivity> for Entity {
    fn from(v: ParticipantConnectivity) -> Self {
        Self::ParticipantConnectivity(Box::new(v))
    }
}
impl EntityRecord for ParticipantConnectivity {
    const TYPE: EntityType = EntityType::ParticipantConnectivity;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::ParticipantConnectivity(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::ParticipantConnectivity(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<ClusterGrant> for Entity {
    fn from(v: ClusterGrant) -> Self {
        Self::ClusterGrant(Box::new(v))
    }
}
impl EntityRecord for ClusterGrant {
    const TYPE: EntityType = EntityType::ClusterGrant;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::ClusterGrant(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::ClusterGrant(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<SpaceGrant> for Entity {
    fn from(v: SpaceGrant) -> Self {
        Self::SpaceGrant(Box::new(v))
    }
}
impl EntityRecord for SpaceGrant {
    const TYPE: EntityType = EntityType::SpaceGrant;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::SpaceGrant(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::SpaceGrant(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<ClusterGrantTemplate> for Entity {
    fn from(v: ClusterGrantTemplate) -> Self {
        Self::ClusterGrantTemplate(Box::new(v))
    }
}
impl EntityRecord for ClusterGrantTemplate {
    const TYPE: EntityType = EntityType::ClusterGrantTemplate;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::ClusterGrantTemplate(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::ClusterGrantTemplate(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<SpaceGrantTemplate> for Entity {
    fn from(v: SpaceGrantTemplate) -> Self {
        Self::SpaceGrantTemplate(Box::new(v))
    }
}
impl EntityRecord for SpaceGrantTemplate {
    const TYPE: EntityType = EntityType::SpaceGrantTemplate;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::SpaceGrantTemplate(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::SpaceGrantTemplate(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<DomainAllocation> for Entity {
    fn from(v: DomainAllocation) -> Self {
        Self::DomainAllocation(Box::new(v))
    }
}
impl EntityRecord for DomainAllocation {
    const TYPE: EntityType = EntityType::DomainAllocation;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::DomainAllocation(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::DomainAllocation(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<Source> for Entity {
    fn from(v: Source) -> Self {
        Self::Source(Box::new(v))
    }
}
impl EntityRecord for Source {
    const TYPE: EntityType = EntityType::Source;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::Source(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::Source(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<ClusterServiceAccount> for Entity {
    fn from(v: ClusterServiceAccount) -> Self {
        Self::ClusterServiceAccount(Box::new(v))
    }
}
impl EntityRecord for ClusterServiceAccount {
    const TYPE: EntityType = EntityType::ClusterServiceAccount;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::ClusterServiceAccount(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::ClusterServiceAccount(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<SecretPlacement> for Entity {
    fn from(v: SecretPlacement) -> Self {
        Self::SecretPlacement(Box::new(v))
    }
}
impl EntityRecord for SecretPlacement {
    const TYPE: EntityType = EntityType::SecretPlacement;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::SecretPlacement(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::SecretPlacement(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<PlainValuePlacement> for Entity {
    fn from(v: PlainValuePlacement) -> Self {
        Self::PlainValuePlacement(Box::new(v))
    }
}
impl EntityRecord for PlainValuePlacement {
    const TYPE: EntityType = EntityType::PlainValuePlacement;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::PlainValuePlacement(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::PlainValuePlacement(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<AssetPlacement> for Entity {
    fn from(v: AssetPlacement) -> Self {
        Self::AssetPlacement(Box::new(v))
    }
}
impl EntityRecord for AssetPlacement {
    const TYPE: EntityType = EntityType::AssetPlacement;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::AssetPlacement(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::AssetPlacement(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

impl From<UserProfile> for Entity {
    fn from(v: UserProfile) -> Self {
        Self::UserProfile(Box::new(v))
    }
}
impl EntityRecord for UserProfile {
    const TYPE: EntityType = EntityType::UserProfile;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::UserProfile(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
    fn viewed(entity: &EntityView) -> &Self::View {
        let EntityView::UserProfile(v) = entity else {
            unreachable!("series and entity type agree")
        };
        v
    }
}

/// An entity as its canonical bytes, by its type. The bytes are those of a
/// peer once validated, of the store or of a record that this process encoded.
#[derive(Debug, Clone, PartialEq)]
pub enum EntityView {
    Deployment(views::core::DeploymentView),
    Instance(views::core::InstanceView),
    Node(views::core::NodeView),
    Secret(views::core::SecretView),
    PlainValue(views::core::PlainValueView),
    Asset(views::core::AssetView),
    NetworkPolicy(views::core::NetworkPolicyView),
    Space(views::core::SpaceView),
    User(views::core::UserView),
    VaultDirectory(views::core::VaultDirectoryView),
    AssetDirectory(views::core::AssetDirectoryView),
    SystemConfig(views::core::SystemConfigView),
    InstanceStatus(views::reported::InstanceStatusView),
    NodeObservedStatus(views::reported::NodeObservedStatusView),
    AgentSession(views::reported::AgentSessionView),
    UserSession(views::reported::UserSessionView),
    NixStoreGeneration(views::core::NixStoreGenerationView),
    NodeAccessPolicy(views::core::NodeAccessPolicyView),
    LogChunk(views::reported::LogChunkView),
    DeploymentMetricsChunk(views::reported::DeploymentMetricsChunkView),
    NodeMetricsChunk(views::reported::NodeMetricsChunkView),
    AcmeIssuanceAttempt(views::core::AcmeIssuanceAttemptView),
    UserInvite(views::core::UserInviteView),
    UserRecovery(views::core::UserRecoveryView),
    NodeInvite(views::core::NodeInviteView),
    NodeProfile(views::core::NodeProfileView),
    NodeReportedStatus(views::reported::NodeReportedStatusView),
    SpaceServiceAccount(views::core::SpaceServiceAccountView),
    InstanceSession(views::core::InstanceSessionView),
    AgentSessionInvite(views::core::AgentSessionInviteView),
    AssetContent(views::core::AssetContentView),
    CustodialKey(views::core::CustodialKeyView),
    CustodialKeyRecovery(views::core::CustodialKeyRecoveryView),
    CustodianPair(views::core::CustodianPairView),
    CustodianContribution(views::core::CustodianContributionView),
    Ingress(views::core::IngressView),
    UserKey(views::core::UserKeyView),
    UserSigningKey(views::core::UserSigningKeyView),
    AgentSigningKey(views::core::AgentSigningKeyView),
    UserInviteKey(views::core::UserInviteKeyView),
    UserRecoveryKey(views::core::UserRecoveryKeyView),
    NodeInviteKey(views::core::NodeInviteKeyView),
    AgentSessionInviteKey(views::core::AgentSessionInviteKeyView),
    GuardKey(views::core::GuardKeyView),
    GuardKeyRecovery(views::core::GuardKeyRecoveryView),
    ControlWrite(views::core::ControlWriteView),
    PrincipalInventory(views::core::PrincipalInventoryView),
    ParticipantConnectivity(views::core::ParticipantConnectivityView),
    ClusterGrant(views::core::ClusterGrantView),
    SpaceGrant(views::core::SpaceGrantView),
    ClusterGrantTemplate(views::core::ClusterGrantTemplateView),
    SpaceGrantTemplate(views::core::SpaceGrantTemplateView),
    DomainAllocation(views::core::DomainAllocationView),
    Source(views::core::SourceView),
    ClusterServiceAccount(views::core::ClusterServiceAccountView),
    SecretPlacement(views::core::SecretPlacementView),
    PlainValuePlacement(views::core::PlainValuePlacementView),
    AssetPlacement(views::core::AssetPlacementView),
    UserProfile(views::core::UserProfileView),
}
impl EntityView {
    /// The view of bytes of a peer, with the items of its lists and maps.
    pub fn validated(series: u32, bytes: Buffer) -> Result<(Self, usize), Malformed> {
        match series {
            1 => Deployment::validated(bytes).map(|(v, items)| (Self::Deployment(v), items)),
            2 => Instance::validated(bytes).map(|(v, items)| (Self::Instance(v), items)),
            3 => Node::validated(bytes).map(|(v, items)| (Self::Node(v), items)),
            4 => Secret::validated(bytes).map(|(v, items)| (Self::Secret(v), items)),
            5 => PlainValue::validated(bytes).map(|(v, items)| (Self::PlainValue(v), items)),
            6 => Asset::validated(bytes).map(|(v, items)| (Self::Asset(v), items)),
            7 => NetworkPolicy::validated(bytes).map(|(v, items)| (Self::NetworkPolicy(v), items)),
            8 => Space::validated(bytes).map(|(v, items)| (Self::Space(v), items)),
            9 => User::validated(bytes).map(|(v, items)| (Self::User(v), items)),
            10 => {
                VaultDirectory::validated(bytes).map(|(v, items)| (Self::VaultDirectory(v), items))
            }
            11 => {
                AssetDirectory::validated(bytes).map(|(v, items)| (Self::AssetDirectory(v), items))
            }
            14 => SystemConfig::validated(bytes).map(|(v, items)| (Self::SystemConfig(v), items)),
            15 => {
                InstanceStatus::validated(bytes).map(|(v, items)| (Self::InstanceStatus(v), items))
            }
            16 => NodeObservedStatus::validated(bytes)
                .map(|(v, items)| (Self::NodeObservedStatus(v), items)),
            17 => AgentSession::validated(bytes).map(|(v, items)| (Self::AgentSession(v), items)),
            18 => UserSession::validated(bytes).map(|(v, items)| (Self::UserSession(v), items)),
            19 => NixStoreGeneration::validated(bytes)
                .map(|(v, items)| (Self::NixStoreGeneration(v), items)),
            22 => NodeAccessPolicy::validated(bytes)
                .map(|(v, items)| (Self::NodeAccessPolicy(v), items)),
            23 => LogChunk::validated(bytes).map(|(v, items)| (Self::LogChunk(v), items)),
            24 => DeploymentMetricsChunk::validated(bytes)
                .map(|(v, items)| (Self::DeploymentMetricsChunk(v), items)),
            25 => NodeMetricsChunk::validated(bytes)
                .map(|(v, items)| (Self::NodeMetricsChunk(v), items)),
            26 => AcmeIssuanceAttempt::validated(bytes)
                .map(|(v, items)| (Self::AcmeIssuanceAttempt(v), items)),
            27 => UserInvite::validated(bytes).map(|(v, items)| (Self::UserInvite(v), items)),
            28 => UserRecovery::validated(bytes).map(|(v, items)| (Self::UserRecovery(v), items)),
            29 => NodeInvite::validated(bytes).map(|(v, items)| (Self::NodeInvite(v), items)),
            30 => NodeProfile::validated(bytes).map(|(v, items)| (Self::NodeProfile(v), items)),
            31 => NodeReportedStatus::validated(bytes)
                .map(|(v, items)| (Self::NodeReportedStatus(v), items)),
            32 => SpaceServiceAccount::validated(bytes)
                .map(|(v, items)| (Self::SpaceServiceAccount(v), items)),
            33 => InstanceSession::validated(bytes)
                .map(|(v, items)| (Self::InstanceSession(v), items)),
            35 => AgentSessionInvite::validated(bytes)
                .map(|(v, items)| (Self::AgentSessionInvite(v), items)),
            36 => AssetContent::validated(bytes).map(|(v, items)| (Self::AssetContent(v), items)),
            37 => CustodialKey::validated(bytes).map(|(v, items)| (Self::CustodialKey(v), items)),
            38 => CustodialKeyRecovery::validated(bytes)
                .map(|(v, items)| (Self::CustodialKeyRecovery(v), items)),
            40 => CustodianPair::validated(bytes).map(|(v, items)| (Self::CustodianPair(v), items)),
            41 => CustodianContribution::validated(bytes)
                .map(|(v, items)| (Self::CustodianContribution(v), items)),
            43 => Ingress::validated(bytes).map(|(v, items)| (Self::Ingress(v), items)),
            44 => UserKey::validated(bytes).map(|(v, items)| (Self::UserKey(v), items)),
            45 => {
                UserSigningKey::validated(bytes).map(|(v, items)| (Self::UserSigningKey(v), items))
            }
            46 => AgentSigningKey::validated(bytes)
                .map(|(v, items)| (Self::AgentSigningKey(v), items)),
            47 => UserInviteKey::validated(bytes).map(|(v, items)| (Self::UserInviteKey(v), items)),
            48 => UserRecoveryKey::validated(bytes)
                .map(|(v, items)| (Self::UserRecoveryKey(v), items)),
            49 => NodeInviteKey::validated(bytes).map(|(v, items)| (Self::NodeInviteKey(v), items)),
            50 => AgentSessionInviteKey::validated(bytes)
                .map(|(v, items)| (Self::AgentSessionInviteKey(v), items)),
            51 => GuardKey::validated(bytes).map(|(v, items)| (Self::GuardKey(v), items)),
            52 => GuardKeyRecovery::validated(bytes)
                .map(|(v, items)| (Self::GuardKeyRecovery(v), items)),
            53 => ControlWrite::validated(bytes).map(|(v, items)| (Self::ControlWrite(v), items)),
            54 => PrincipalInventory::validated(bytes)
                .map(|(v, items)| (Self::PrincipalInventory(v), items)),
            55 => ParticipantConnectivity::validated(bytes)
                .map(|(v, items)| (Self::ParticipantConnectivity(v), items)),
            56 => ClusterGrant::validated(bytes).map(|(v, items)| (Self::ClusterGrant(v), items)),
            57 => SpaceGrant::validated(bytes).map(|(v, items)| (Self::SpaceGrant(v), items)),
            58 => ClusterGrantTemplate::validated(bytes)
                .map(|(v, items)| (Self::ClusterGrantTemplate(v), items)),
            59 => SpaceGrantTemplate::validated(bytes)
                .map(|(v, items)| (Self::SpaceGrantTemplate(v), items)),
            60 => DomainAllocation::validated(bytes)
                .map(|(v, items)| (Self::DomainAllocation(v), items)),
            61 => Source::validated(bytes).map(|(v, items)| (Self::Source(v), items)),
            62 => ClusterServiceAccount::validated(bytes)
                .map(|(v, items)| (Self::ClusterServiceAccount(v), items)),
            63 => SecretPlacement::validated(bytes)
                .map(|(v, items)| (Self::SecretPlacement(v), items)),
            64 => PlainValuePlacement::validated(bytes)
                .map(|(v, items)| (Self::PlainValuePlacement(v), items)),
            65 => {
                AssetPlacement::validated(bytes).map(|(v, items)| (Self::AssetPlacement(v), items))
            }
            66 => UserProfile::validated(bytes).map(|(v, items)| (Self::UserProfile(v), items)),
            _ => Err(Malformed),
        }
    }
    /// See [`ViewRecord::trusted`].
    pub fn trusted(series: u32, bytes: Buffer) -> Result<Self, Malformed> {
        match series {
            1 => Deployment::trusted(bytes).map(Self::Deployment),
            2 => Instance::trusted(bytes).map(Self::Instance),
            3 => Node::trusted(bytes).map(Self::Node),
            4 => Secret::trusted(bytes).map(Self::Secret),
            5 => PlainValue::trusted(bytes).map(Self::PlainValue),
            6 => Asset::trusted(bytes).map(Self::Asset),
            7 => NetworkPolicy::trusted(bytes).map(Self::NetworkPolicy),
            8 => Space::trusted(bytes).map(Self::Space),
            9 => User::trusted(bytes).map(Self::User),
            10 => VaultDirectory::trusted(bytes).map(Self::VaultDirectory),
            11 => AssetDirectory::trusted(bytes).map(Self::AssetDirectory),
            14 => SystemConfig::trusted(bytes).map(Self::SystemConfig),
            15 => InstanceStatus::trusted(bytes).map(Self::InstanceStatus),
            16 => NodeObservedStatus::trusted(bytes).map(Self::NodeObservedStatus),
            17 => AgentSession::trusted(bytes).map(Self::AgentSession),
            18 => UserSession::trusted(bytes).map(Self::UserSession),
            19 => NixStoreGeneration::trusted(bytes).map(Self::NixStoreGeneration),
            22 => NodeAccessPolicy::trusted(bytes).map(Self::NodeAccessPolicy),
            23 => LogChunk::trusted(bytes).map(Self::LogChunk),
            24 => DeploymentMetricsChunk::trusted(bytes).map(Self::DeploymentMetricsChunk),
            25 => NodeMetricsChunk::trusted(bytes).map(Self::NodeMetricsChunk),
            26 => AcmeIssuanceAttempt::trusted(bytes).map(Self::AcmeIssuanceAttempt),
            27 => UserInvite::trusted(bytes).map(Self::UserInvite),
            28 => UserRecovery::trusted(bytes).map(Self::UserRecovery),
            29 => NodeInvite::trusted(bytes).map(Self::NodeInvite),
            30 => NodeProfile::trusted(bytes).map(Self::NodeProfile),
            31 => NodeReportedStatus::trusted(bytes).map(Self::NodeReportedStatus),
            32 => SpaceServiceAccount::trusted(bytes).map(Self::SpaceServiceAccount),
            33 => InstanceSession::trusted(bytes).map(Self::InstanceSession),
            35 => AgentSessionInvite::trusted(bytes).map(Self::AgentSessionInvite),
            36 => AssetContent::trusted(bytes).map(Self::AssetContent),
            37 => CustodialKey::trusted(bytes).map(Self::CustodialKey),
            38 => CustodialKeyRecovery::trusted(bytes).map(Self::CustodialKeyRecovery),
            40 => CustodianPair::trusted(bytes).map(Self::CustodianPair),
            41 => CustodianContribution::trusted(bytes).map(Self::CustodianContribution),
            43 => Ingress::trusted(bytes).map(Self::Ingress),
            44 => UserKey::trusted(bytes).map(Self::UserKey),
            45 => UserSigningKey::trusted(bytes).map(Self::UserSigningKey),
            46 => AgentSigningKey::trusted(bytes).map(Self::AgentSigningKey),
            47 => UserInviteKey::trusted(bytes).map(Self::UserInviteKey),
            48 => UserRecoveryKey::trusted(bytes).map(Self::UserRecoveryKey),
            49 => NodeInviteKey::trusted(bytes).map(Self::NodeInviteKey),
            50 => AgentSessionInviteKey::trusted(bytes).map(Self::AgentSessionInviteKey),
            51 => GuardKey::trusted(bytes).map(Self::GuardKey),
            52 => GuardKeyRecovery::trusted(bytes).map(Self::GuardKeyRecovery),
            53 => ControlWrite::trusted(bytes).map(Self::ControlWrite),
            54 => PrincipalInventory::trusted(bytes).map(Self::PrincipalInventory),
            55 => ParticipantConnectivity::trusted(bytes).map(Self::ParticipantConnectivity),
            56 => ClusterGrant::trusted(bytes).map(Self::ClusterGrant),
            57 => SpaceGrant::trusted(bytes).map(Self::SpaceGrant),
            58 => ClusterGrantTemplate::trusted(bytes).map(Self::ClusterGrantTemplate),
            59 => SpaceGrantTemplate::trusted(bytes).map(Self::SpaceGrantTemplate),
            60 => DomainAllocation::trusted(bytes).map(Self::DomainAllocation),
            61 => Source::trusted(bytes).map(Self::Source),
            62 => ClusterServiceAccount::trusted(bytes).map(Self::ClusterServiceAccount),
            63 => SecretPlacement::trusted(bytes).map(Self::SecretPlacement),
            64 => PlainValuePlacement::trusted(bytes).map(Self::PlainValuePlacement),
            65 => AssetPlacement::trusted(bytes).map(Self::AssetPlacement),
            66 => UserProfile::trusted(bytes).map(Self::UserProfile),
            _ => Err(Malformed),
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
            Self::SystemConfig(_) => EntityType::SystemConfig,
            Self::InstanceStatus(_) => EntityType::InstanceStatus,
            Self::NodeObservedStatus(_) => EntityType::NodeObservedStatus,
            Self::AgentSession(_) => EntityType::AgentSession,
            Self::UserSession(_) => EntityType::UserSession,
            Self::NixStoreGeneration(_) => EntityType::NixStoreGeneration,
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
            Self::SpaceServiceAccount(_) => EntityType::SpaceServiceAccount,
            Self::InstanceSession(_) => EntityType::InstanceSession,
            Self::AgentSessionInvite(_) => EntityType::AgentSessionInvite,
            Self::AssetContent(_) => EntityType::AssetContent,
            Self::CustodialKey(_) => EntityType::CustodialKey,
            Self::CustodialKeyRecovery(_) => EntityType::CustodialKeyRecovery,
            Self::CustodianPair(_) => EntityType::CustodianPair,
            Self::CustodianContribution(_) => EntityType::CustodianContribution,
            Self::Ingress(_) => EntityType::Ingress,
            Self::UserKey(_) => EntityType::UserKey,
            Self::UserSigningKey(_) => EntityType::UserSigningKey,
            Self::AgentSigningKey(_) => EntityType::AgentSigningKey,
            Self::UserInviteKey(_) => EntityType::UserInviteKey,
            Self::UserRecoveryKey(_) => EntityType::UserRecoveryKey,
            Self::NodeInviteKey(_) => EntityType::NodeInviteKey,
            Self::AgentSessionInviteKey(_) => EntityType::AgentSessionInviteKey,
            Self::GuardKey(_) => EntityType::GuardKey,
            Self::GuardKeyRecovery(_) => EntityType::GuardKeyRecovery,
            Self::ControlWrite(_) => EntityType::ControlWrite,
            Self::PrincipalInventory(_) => EntityType::PrincipalInventory,
            Self::ParticipantConnectivity(_) => EntityType::ParticipantConnectivity,
            Self::ClusterGrant(_) => EntityType::ClusterGrant,
            Self::SpaceGrant(_) => EntityType::SpaceGrant,
            Self::ClusterGrantTemplate(_) => EntityType::ClusterGrantTemplate,
            Self::SpaceGrantTemplate(_) => EntityType::SpaceGrantTemplate,
            Self::DomainAllocation(_) => EntityType::DomainAllocation,
            Self::Source(_) => EntityType::Source,
            Self::ClusterServiceAccount(_) => EntityType::ClusterServiceAccount,
            Self::SecretPlacement(_) => EntityType::SecretPlacement,
            Self::PlainValuePlacement(_) => EntityType::PlainValuePlacement,
            Self::AssetPlacement(_) => EntityType::AssetPlacement,
            Self::UserProfile(_) => EntityType::UserProfile,
        }
    }
    pub fn id(&self) -> u64 {
        match self {
            Self::Deployment(v) => v.unredacted().id(),
            Self::Instance(v) => v.id(),
            Self::Node(v) => v.unredacted().id(),
            Self::Secret(v) => v.unredacted().id(),
            Self::PlainValue(v) => v.unredacted().id(),
            Self::Asset(v) => v.id(),
            Self::NetworkPolicy(v) => v.id(),
            Self::Space(v) => v.id().0,
            Self::User(v) => v.unredacted().id(),
            Self::VaultDirectory(v) => v.unredacted().id(),
            Self::AssetDirectory(v) => v.unredacted().id(),
            Self::SystemConfig(_) => 1,
            Self::InstanceStatus(v) => v.unredacted().instance_id(),
            Self::NodeObservedStatus(v) => v.unredacted().node_id(),
            Self::AgentSession(v) => v.unredacted().id(),
            Self::UserSession(v) => v.unredacted().id(),
            Self::NixStoreGeneration(v) => v.id(),
            Self::NodeAccessPolicy(v) => v.id(),
            Self::LogChunk(v) => v.unredacted().id(),
            Self::DeploymentMetricsChunk(v) => v.unredacted().id(),
            Self::NodeMetricsChunk(v) => v.unredacted().id(),
            Self::AcmeIssuanceAttempt(v) => v.id(),
            Self::UserInvite(v) => v.unredacted().id(),
            Self::UserRecovery(v) => v.id(),
            Self::NodeInvite(v) => v.unredacted().id(),
            Self::NodeProfile(v) => v.unredacted().id(),
            Self::NodeReportedStatus(v) => v.unredacted().node_id(),
            Self::SpaceServiceAccount(v) => v.id(),
            Self::InstanceSession(v) => v.unredacted().id(),
            Self::AgentSessionInvite(v) => v.unredacted().id(),
            Self::AssetContent(v) => v.unredacted().id(),
            Self::CustodialKey(v) => v.id(),
            Self::CustodialKeyRecovery(v) => v.unredacted().id(),
            Self::CustodianPair(v) => v.id(),
            Self::CustodianContribution(v) => v.id(),
            Self::Ingress(v) => v.id(),
            Self::UserKey(v) => v.id(),
            Self::UserSigningKey(v) => v.id(),
            Self::AgentSigningKey(v) => v.id(),
            Self::UserInviteKey(v) => v.id(),
            Self::UserRecoveryKey(v) => v.id(),
            Self::NodeInviteKey(v) => v.id(),
            Self::AgentSessionInviteKey(v) => v.id(),
            Self::GuardKey(v) => v.id(),
            Self::GuardKeyRecovery(v) => v.unredacted().id(),
            Self::ControlWrite(_) => 1,
            Self::PrincipalInventory(v) => v.unredacted().id(),
            Self::ParticipantConnectivity(v) => v.id(),
            Self::ClusterGrant(v) => v.id(),
            Self::SpaceGrant(v) => v.id(),
            Self::ClusterGrantTemplate(v) => v.id(),
            Self::SpaceGrantTemplate(v) => v.id(),
            Self::DomainAllocation(v) => v.id(),
            Self::Source(v) => v.id(),
            Self::ClusterServiceAccount(v) => v.id(),
            Self::SecretPlacement(v) => v.unredacted().secret_id(),
            Self::PlainValuePlacement(v) => v.unredacted().plain_value_id(),
            Self::AssetPlacement(v) => v.unredacted().asset_id(),
            Self::UserProfile(v) => v.unredacted().user_id(),
        }
    }
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Deployment(v) => v.as_bytes(),
            Self::Instance(v) => v.as_bytes(),
            Self::Node(v) => v.as_bytes(),
            Self::Secret(v) => v.as_bytes(),
            Self::PlainValue(v) => v.as_bytes(),
            Self::Asset(v) => v.as_bytes(),
            Self::NetworkPolicy(v) => v.as_bytes(),
            Self::Space(v) => v.as_bytes(),
            Self::User(v) => v.as_bytes(),
            Self::VaultDirectory(v) => v.as_bytes(),
            Self::AssetDirectory(v) => v.as_bytes(),
            Self::SystemConfig(v) => v.as_bytes(),
            Self::InstanceStatus(v) => v.as_bytes(),
            Self::NodeObservedStatus(v) => v.as_bytes(),
            Self::AgentSession(v) => v.as_bytes(),
            Self::UserSession(v) => v.as_bytes(),
            Self::NixStoreGeneration(v) => v.as_bytes(),
            Self::NodeAccessPolicy(v) => v.as_bytes(),
            Self::LogChunk(v) => v.as_bytes(),
            Self::DeploymentMetricsChunk(v) => v.as_bytes(),
            Self::NodeMetricsChunk(v) => v.as_bytes(),
            Self::AcmeIssuanceAttempt(v) => v.as_bytes(),
            Self::UserInvite(v) => v.as_bytes(),
            Self::UserRecovery(v) => v.as_bytes(),
            Self::NodeInvite(v) => v.as_bytes(),
            Self::NodeProfile(v) => v.as_bytes(),
            Self::NodeReportedStatus(v) => v.as_bytes(),
            Self::SpaceServiceAccount(v) => v.as_bytes(),
            Self::InstanceSession(v) => v.as_bytes(),
            Self::AgentSessionInvite(v) => v.as_bytes(),
            Self::AssetContent(v) => v.as_bytes(),
            Self::CustodialKey(v) => v.as_bytes(),
            Self::CustodialKeyRecovery(v) => v.as_bytes(),
            Self::CustodianPair(v) => v.as_bytes(),
            Self::CustodianContribution(v) => v.as_bytes(),
            Self::Ingress(v) => v.as_bytes(),
            Self::UserKey(v) => v.as_bytes(),
            Self::UserSigningKey(v) => v.as_bytes(),
            Self::AgentSigningKey(v) => v.as_bytes(),
            Self::UserInviteKey(v) => v.as_bytes(),
            Self::UserRecoveryKey(v) => v.as_bytes(),
            Self::NodeInviteKey(v) => v.as_bytes(),
            Self::AgentSessionInviteKey(v) => v.as_bytes(),
            Self::GuardKey(v) => v.as_bytes(),
            Self::GuardKeyRecovery(v) => v.as_bytes(),
            Self::ControlWrite(v) => v.as_bytes(),
            Self::PrincipalInventory(v) => v.as_bytes(),
            Self::ParticipantConnectivity(v) => v.as_bytes(),
            Self::ClusterGrant(v) => v.as_bytes(),
            Self::SpaceGrant(v) => v.as_bytes(),
            Self::ClusterGrantTemplate(v) => v.as_bytes(),
            Self::SpaceGrantTemplate(v) => v.as_bytes(),
            Self::DomainAllocation(v) => v.as_bytes(),
            Self::Source(v) => v.as_bytes(),
            Self::ClusterServiceAccount(v) => v.as_bytes(),
            Self::SecretPlacement(v) => v.as_bytes(),
            Self::PlainValuePlacement(v) => v.as_bytes(),
            Self::AssetPlacement(v) => v.as_bytes(),
            Self::UserProfile(v) => v.as_bytes(),
        }
    }
    pub fn to_entity(&self) -> Entity {
        match self {
            Self::Deployment(v) => {
                Entity::Deployment(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::Instance(v) => {
                Entity::Instance(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::Node(v) => Entity::Node(Box::new(v.to_owned_record().expect("validated entity"))),
            Self::Secret(v) => {
                Entity::Secret(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::PlainValue(v) => {
                Entity::PlainValue(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::Asset(v) => {
                Entity::Asset(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NetworkPolicy(v) => {
                Entity::NetworkPolicy(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::Space(v) => {
                Entity::Space(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::User(v) => Entity::User(Box::new(v.to_owned_record().expect("validated entity"))),
            Self::VaultDirectory(v) => {
                Entity::VaultDirectory(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::AssetDirectory(v) => {
                Entity::AssetDirectory(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::SystemConfig(v) => {
                Entity::SystemConfig(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::InstanceStatus(v) => {
                Entity::InstanceStatus(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NodeObservedStatus(v) => {
                Entity::NodeObservedStatus(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::AgentSession(v) => {
                Entity::AgentSession(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::UserSession(v) => {
                Entity::UserSession(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NixStoreGeneration(v) => {
                Entity::NixStoreGeneration(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NodeAccessPolicy(v) => {
                Entity::NodeAccessPolicy(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::LogChunk(v) => {
                Entity::LogChunk(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::DeploymentMetricsChunk(v) => Entity::DeploymentMetricsChunk(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::NodeMetricsChunk(v) => {
                Entity::NodeMetricsChunk(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::AcmeIssuanceAttempt(v) => Entity::AcmeIssuanceAttempt(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::UserInvite(v) => {
                Entity::UserInvite(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::UserRecovery(v) => {
                Entity::UserRecovery(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NodeInvite(v) => {
                Entity::NodeInvite(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NodeProfile(v) => {
                Entity::NodeProfile(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NodeReportedStatus(v) => {
                Entity::NodeReportedStatus(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::SpaceServiceAccount(v) => Entity::SpaceServiceAccount(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::InstanceSession(v) => {
                Entity::InstanceSession(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::AgentSessionInvite(v) => {
                Entity::AgentSessionInvite(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::AssetContent(v) => {
                Entity::AssetContent(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::CustodialKey(v) => {
                Entity::CustodialKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::CustodialKeyRecovery(v) => Entity::CustodialKeyRecovery(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::CustodianPair(v) => {
                Entity::CustodianPair(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::CustodianContribution(v) => Entity::CustodianContribution(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::Ingress(v) => {
                Entity::Ingress(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::UserKey(v) => {
                Entity::UserKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::UserSigningKey(v) => {
                Entity::UserSigningKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::AgentSigningKey(v) => {
                Entity::AgentSigningKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::UserInviteKey(v) => {
                Entity::UserInviteKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::UserRecoveryKey(v) => {
                Entity::UserRecoveryKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::NodeInviteKey(v) => {
                Entity::NodeInviteKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::AgentSessionInviteKey(v) => Entity::AgentSessionInviteKey(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::GuardKey(v) => {
                Entity::GuardKey(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::GuardKeyRecovery(v) => {
                Entity::GuardKeyRecovery(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::ControlWrite(v) => {
                Entity::ControlWrite(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::PrincipalInventory(v) => {
                Entity::PrincipalInventory(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::ParticipantConnectivity(v) => Entity::ParticipantConnectivity(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::ClusterGrant(v) => {
                Entity::ClusterGrant(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::SpaceGrant(v) => {
                Entity::SpaceGrant(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::ClusterGrantTemplate(v) => Entity::ClusterGrantTemplate(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::SpaceGrantTemplate(v) => {
                Entity::SpaceGrantTemplate(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::DomainAllocation(v) => {
                Entity::DomainAllocation(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::Source(v) => {
                Entity::Source(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::ClusterServiceAccount(v) => Entity::ClusterServiceAccount(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::SecretPlacement(v) => {
                Entity::SecretPlacement(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::PlainValuePlacement(v) => Entity::PlainValuePlacement(Box::new(
                v.to_owned_record().expect("validated entity"),
            )),
            Self::AssetPlacement(v) => {
                Entity::AssetPlacement(Box::new(v.to_owned_record().expect("validated entity")))
            }
            Self::UserProfile(v) => {
                Entity::UserProfile(Box::new(v.to_owned_record().expect("validated entity")))
            }
        }
    }
    /// See [`Entity::validate_partitions`].
    pub fn check_structure(&self) -> Result<(), Malformed> {
        match self {
            Self::Deployment(v) => <Deployment as views::ViewRecord>::check_structure(v),
            Self::Node(v) => <Node as views::ViewRecord>::check_structure(v),
            Self::Secret(v) => <Secret as views::ViewRecord>::check_structure(v),
            Self::PlainValue(v) => <PlainValue as views::ViewRecord>::check_structure(v),
            Self::User(v) => <User as views::ViewRecord>::check_structure(v),
            Self::VaultDirectory(v) => <VaultDirectory as views::ViewRecord>::check_structure(v),
            Self::AssetDirectory(v) => <AssetDirectory as views::ViewRecord>::check_structure(v),
            Self::SystemConfig(v) => <SystemConfig as views::ViewRecord>::check_structure(v),
            Self::InstanceStatus(v) => <InstanceStatus as views::ViewRecord>::check_structure(v),
            Self::NodeObservedStatus(v) => {
                <NodeObservedStatus as views::ViewRecord>::check_structure(v)
            }
            Self::AgentSession(v) => <AgentSession as views::ViewRecord>::check_structure(v),
            Self::UserSession(v) => <UserSession as views::ViewRecord>::check_structure(v),
            Self::LogChunk(v) => <LogChunk as views::ViewRecord>::check_structure(v),
            Self::DeploymentMetricsChunk(v) => {
                <DeploymentMetricsChunk as views::ViewRecord>::check_structure(v)
            }
            Self::NodeMetricsChunk(v) => {
                <NodeMetricsChunk as views::ViewRecord>::check_structure(v)
            }
            Self::UserInvite(v) => <UserInvite as views::ViewRecord>::check_structure(v),
            Self::NodeInvite(v) => <NodeInvite as views::ViewRecord>::check_structure(v),
            Self::NodeProfile(v) => <NodeProfile as views::ViewRecord>::check_structure(v),
            Self::NodeReportedStatus(v) => {
                <NodeReportedStatus as views::ViewRecord>::check_structure(v)
            }
            Self::InstanceSession(v) => <InstanceSession as views::ViewRecord>::check_structure(v),
            Self::AgentSessionInvite(v) => {
                <AgentSessionInvite as views::ViewRecord>::check_structure(v)
            }
            Self::AssetContent(v) => <AssetContent as views::ViewRecord>::check_structure(v),
            Self::CustodialKeyRecovery(v) => {
                <CustodialKeyRecovery as views::ViewRecord>::check_structure(v)
            }
            Self::GuardKeyRecovery(v) => {
                <GuardKeyRecovery as views::ViewRecord>::check_structure(v)
            }
            Self::PrincipalInventory(v) => {
                <PrincipalInventory as views::ViewRecord>::check_structure(v)
            }
            Self::SecretPlacement(v) => <SecretPlacement as views::ViewRecord>::check_structure(v),
            Self::PlainValuePlacement(v) => {
                <PlainValuePlacement as views::ViewRecord>::check_structure(v)
            }
            Self::AssetPlacement(v) => <AssetPlacement as views::ViewRecord>::check_structure(v),
            Self::UserProfile(v) => <UserProfile as views::ViewRecord>::check_structure(v),
            _ => Ok(()),
        }
    }
    /// The entity moves to another ID. Only the key is encoded again. See [`Entity::assign`] for a singleton.
    pub fn assign(&mut self, id: u64) -> Result<(), Malformed> {
        *self = match self {
            Self::Deployment(v) => Self::Deployment(v.with_unredacted(|edit| edit.id(id))?),
            Self::Instance(v) => Self::Instance(v.with(|edit| edit.id(id))?),
            Self::Node(v) => Self::Node(v.with_unredacted(|edit| edit.id(id))?),
            Self::Secret(v) => Self::Secret(v.with_unredacted(|edit| edit.id(id))?),
            Self::PlainValue(v) => Self::PlainValue(v.with_unredacted(|edit| edit.id(id))?),
            Self::Asset(v) => Self::Asset(v.with(|edit| edit.id(id))?),
            Self::NetworkPolicy(v) => Self::NetworkPolicy(v.with(|edit| edit.id(id))?),
            Self::Space(v) => Self::Space(v.with(|edit| edit.id(SpaceNumber(id)))?),
            Self::User(v) => Self::User(v.with_unredacted(|edit| edit.id(id))?),
            Self::VaultDirectory(v) => Self::VaultDirectory(v.with_unredacted(|edit| edit.id(id))?),
            Self::AssetDirectory(v) => Self::AssetDirectory(v.with_unredacted(|edit| edit.id(id))?),
            Self::SystemConfig(_) => return if id == 1 { Ok(()) } else { Err(Malformed) },
            Self::InstanceStatus(v) => {
                Self::InstanceStatus(v.with_unredacted(|edit| edit.instance_id(id))?)
            }
            Self::NodeObservedStatus(v) => {
                Self::NodeObservedStatus(v.with_unredacted(|edit| edit.node_id(id))?)
            }
            Self::AgentSession(v) => Self::AgentSession(v.with_unredacted(|edit| edit.id(id))?),
            Self::UserSession(v) => Self::UserSession(v.with_unredacted(|edit| edit.id(id))?),
            Self::NixStoreGeneration(v) => Self::NixStoreGeneration(v.with(|edit| edit.id(id))?),
            Self::NodeAccessPolicy(v) => Self::NodeAccessPolicy(v.with(|edit| edit.id(id))?),
            Self::LogChunk(v) => Self::LogChunk(v.with_unredacted(|edit| edit.id(id))?),
            Self::DeploymentMetricsChunk(v) => {
                Self::DeploymentMetricsChunk(v.with_unredacted(|edit| edit.id(id))?)
            }
            Self::NodeMetricsChunk(v) => {
                Self::NodeMetricsChunk(v.with_unredacted(|edit| edit.id(id))?)
            }
            Self::AcmeIssuanceAttempt(v) => Self::AcmeIssuanceAttempt(v.with(|edit| edit.id(id))?),
            Self::UserInvite(v) => Self::UserInvite(v.with_unredacted(|edit| edit.id(id))?),
            Self::UserRecovery(v) => Self::UserRecovery(v.with(|edit| edit.id(id))?),
            Self::NodeInvite(v) => Self::NodeInvite(v.with_unredacted(|edit| edit.id(id))?),
            Self::NodeProfile(v) => Self::NodeProfile(v.with_unredacted(|edit| edit.id(id))?),
            Self::NodeReportedStatus(v) => {
                Self::NodeReportedStatus(v.with_unredacted(|edit| edit.node_id(id))?)
            }
            Self::SpaceServiceAccount(v) => Self::SpaceServiceAccount(v.with(|edit| edit.id(id))?),
            Self::InstanceSession(v) => {
                Self::InstanceSession(v.with_unredacted(|edit| edit.id(id))?)
            }
            Self::AgentSessionInvite(v) => {
                Self::AgentSessionInvite(v.with_unredacted(|edit| edit.id(id))?)
            }
            Self::AssetContent(v) => Self::AssetContent(v.with_unredacted(|edit| edit.id(id))?),
            Self::CustodialKey(v) => Self::CustodialKey(v.with(|edit| edit.id(id))?),
            Self::CustodialKeyRecovery(v) => {
                Self::CustodialKeyRecovery(v.with_unredacted(|edit| edit.id(id))?)
            }
            Self::CustodianPair(v) => Self::CustodianPair(v.with(|edit| edit.id(id))?),
            Self::CustodianContribution(v) => {
                Self::CustodianContribution(v.with(|edit| edit.id(id))?)
            }
            Self::Ingress(v) => Self::Ingress(v.with(|edit| edit.id(id))?),
            Self::UserKey(v) => Self::UserKey(v.with(|edit| edit.id(id))?),
            Self::UserSigningKey(v) => Self::UserSigningKey(v.with(|edit| edit.id(id))?),
            Self::AgentSigningKey(v) => Self::AgentSigningKey(v.with(|edit| edit.id(id))?),
            Self::UserInviteKey(v) => Self::UserInviteKey(v.with(|edit| edit.id(id))?),
            Self::UserRecoveryKey(v) => Self::UserRecoveryKey(v.with(|edit| edit.id(id))?),
            Self::NodeInviteKey(v) => Self::NodeInviteKey(v.with(|edit| edit.id(id))?),
            Self::AgentSessionInviteKey(v) => {
                Self::AgentSessionInviteKey(v.with(|edit| edit.id(id))?)
            }
            Self::GuardKey(v) => Self::GuardKey(v.with(|edit| edit.id(id))?),
            Self::GuardKeyRecovery(v) => {
                Self::GuardKeyRecovery(v.with_unredacted(|edit| edit.id(id))?)
            }
            Self::ControlWrite(_) => return if id == 1 { Ok(()) } else { Err(Malformed) },
            Self::PrincipalInventory(v) => {
                Self::PrincipalInventory(v.with_unredacted(|edit| edit.id(id))?)
            }
            Self::ParticipantConnectivity(v) => {
                Self::ParticipantConnectivity(v.with(|edit| edit.id(id))?)
            }
            Self::ClusterGrant(v) => Self::ClusterGrant(v.with(|edit| edit.id(id))?),
            Self::SpaceGrant(v) => Self::SpaceGrant(v.with(|edit| edit.id(id))?),
            Self::ClusterGrantTemplate(v) => {
                Self::ClusterGrantTemplate(v.with(|edit| edit.id(id))?)
            }
            Self::SpaceGrantTemplate(v) => Self::SpaceGrantTemplate(v.with(|edit| edit.id(id))?),
            Self::DomainAllocation(v) => Self::DomainAllocation(v.with(|edit| edit.id(id))?),
            Self::Source(v) => Self::Source(v.with(|edit| edit.id(id))?),
            Self::ClusterServiceAccount(v) => {
                Self::ClusterServiceAccount(v.with(|edit| edit.id(id))?)
            }
            Self::SecretPlacement(v) => {
                Self::SecretPlacement(v.with_unredacted(|edit| edit.secret_id(id))?)
            }
            Self::PlainValuePlacement(v) => {
                Self::PlainValuePlacement(v.with_unredacted(|edit| edit.plain_value_id(id))?)
            }
            Self::AssetPlacement(v) => {
                Self::AssetPlacement(v.with_unredacted(|edit| edit.asset_id(id))?)
            }
            Self::UserProfile(v) => Self::UserProfile(v.with_unredacted(|edit| edit.user_id(id))?),
        };
        Ok(())
    }
}

/// A core entity that this process writes, without its redacted partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreValue {
    Whole(Entity),

    Deployment(Box<crate::partitions::unredacted::Deployment>),
    Node(Box<crate::partitions::unredacted::Node>),
    Secret(Box<crate::partitions::unredacted::Secret>),
    PlainValue(Box<crate::partitions::unredacted::PlainValue>),
    User(Box<crate::partitions::unredacted::User>),
    VaultDirectory(Box<crate::partitions::unredacted::VaultDirectory>),
    AssetDirectory(Box<crate::partitions::unredacted::AssetDirectory>),
    SystemConfig(Box<crate::partitions::unredacted::SystemConfig>),
    UserInvite(Box<crate::partitions::unredacted::UserInvite>),
    NodeInvite(Box<crate::partitions::unredacted::NodeInvite>),
    NodeProfile(Box<crate::partitions::unredacted::NodeProfile>),
    InstanceSession(Box<crate::partitions::unredacted::InstanceSession>),
    AgentSessionInvite(Box<crate::partitions::unredacted::AgentSessionInvite>),
    AssetContent(Box<crate::partitions::unredacted::AssetContent>),
    CustodialKeyRecovery(Box<crate::partitions::unredacted::CustodialKeyRecovery>),
    GuardKeyRecovery(Box<crate::partitions::unredacted::GuardKeyRecovery>),
    PrincipalInventory(Box<crate::partitions::unredacted::PrincipalInventory>),
    SecretPlacement(Box<crate::partitions::unredacted::SecretPlacement>),
    PlainValuePlacement(Box<crate::partitions::unredacted::PlainValuePlacement>),
    AssetPlacement(Box<crate::partitions::unredacted::AssetPlacement>),
    UserProfile(Box<crate::partitions::unredacted::UserProfile>),
}
impl CoreValue {
    /// The bytes of `CoreMutation.unredacted`.
    pub fn encoded(&self) -> Vec<u8> {
        match self {
            Self::Whole(v) => v.encoded(),
            Self::Deployment(v) => v.encoded(),
            Self::Node(v) => v.encoded(),
            Self::Secret(v) => v.encoded(),
            Self::PlainValue(v) => v.encoded(),
            Self::User(v) => v.encoded(),
            Self::VaultDirectory(v) => v.encoded(),
            Self::AssetDirectory(v) => v.encoded(),
            Self::SystemConfig(v) => v.encoded(),
            Self::UserInvite(v) => v.encoded(),
            Self::NodeInvite(v) => v.encoded(),
            Self::NodeProfile(v) => v.encoded(),
            Self::InstanceSession(v) => v.encoded(),
            Self::AgentSessionInvite(v) => v.encoded(),
            Self::AssetContent(v) => v.encoded(),
            Self::CustodialKeyRecovery(v) => v.encoded(),
            Self::GuardKeyRecovery(v) => v.encoded(),
            Self::PrincipalInventory(v) => v.encoded(),
            Self::SecretPlacement(v) => v.encoded(),
            Self::PlainValuePlacement(v) => v.encoded(),
            Self::AssetPlacement(v) => v.encoded(),
            Self::UserProfile(v) => v.encoded(),
        }
    }
}

/// A core entity as a core subscriber holds it, by its type: the bytes of
/// `CoreMutation.unredacted`. A split entity is its unredacted partition.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreView {
    Whole(EntityView),

    Deployment(views::unredacted::DeploymentView),
    Node(views::unredacted::NodeView),
    Secret(views::unredacted::SecretView),
    PlainValue(views::unredacted::PlainValueView),
    User(views::unredacted::UserView),
    VaultDirectory(views::unredacted::VaultDirectoryView),
    AssetDirectory(views::unredacted::AssetDirectoryView),
    SystemConfig(views::unredacted::SystemConfigView),
    UserInvite(views::unredacted::UserInviteView),
    NodeInvite(views::unredacted::NodeInviteView),
    NodeProfile(views::unredacted::NodeProfileView),
    InstanceSession(views::unredacted::InstanceSessionView),
    AgentSessionInvite(views::unredacted::AgentSessionInviteView),
    AssetContent(views::unredacted::AssetContentView),
    CustodialKeyRecovery(views::unredacted::CustodialKeyRecoveryView),
    GuardKeyRecovery(views::unredacted::GuardKeyRecoveryView),
    PrincipalInventory(views::unredacted::PrincipalInventoryView),
    SecretPlacement(views::unredacted::SecretPlacementView),
    PlainValuePlacement(views::unredacted::PlainValuePlacementView),
    AssetPlacement(views::unredacted::AssetPlacementView),
    UserProfile(views::unredacted::UserProfileView),
}
impl EntityView {
    /// The same visible fields a core subscriber holds, sharing the original
    /// allocation and field offsets. Reported entities have no core row.
    pub fn core(&self) -> Option<CoreView> {
        Some(match self {
            Self::Deployment(v) => CoreView::Deployment(v.unredacted().held(v.buffer())),
            Self::Node(v) => CoreView::Node(v.unredacted().held(v.buffer())),
            Self::Secret(v) => CoreView::Secret(v.unredacted().held(v.buffer())),
            Self::PlainValue(v) => CoreView::PlainValue(v.unredacted().held(v.buffer())),
            Self::User(v) => CoreView::User(v.unredacted().held(v.buffer())),
            Self::VaultDirectory(v) => CoreView::VaultDirectory(v.unredacted().held(v.buffer())),
            Self::AssetDirectory(v) => CoreView::AssetDirectory(v.unredacted().held(v.buffer())),
            Self::SystemConfig(v) => CoreView::SystemConfig(v.unredacted().held(v.buffer())),
            Self::UserInvite(v) => CoreView::UserInvite(v.unredacted().held(v.buffer())),
            Self::NodeInvite(v) => CoreView::NodeInvite(v.unredacted().held(v.buffer())),
            Self::NodeProfile(v) => CoreView::NodeProfile(v.unredacted().held(v.buffer())),
            Self::InstanceSession(v) => CoreView::InstanceSession(v.unredacted().held(v.buffer())),
            Self::AgentSessionInvite(v) => {
                CoreView::AgentSessionInvite(v.unredacted().held(v.buffer()))
            }
            Self::AssetContent(v) => CoreView::AssetContent(v.unredacted().held(v.buffer())),
            Self::CustodialKeyRecovery(v) => {
                CoreView::CustodialKeyRecovery(v.unredacted().held(v.buffer()))
            }
            Self::GuardKeyRecovery(v) => {
                CoreView::GuardKeyRecovery(v.unredacted().held(v.buffer()))
            }
            Self::PrincipalInventory(v) => {
                CoreView::PrincipalInventory(v.unredacted().held(v.buffer()))
            }
            Self::SecretPlacement(v) => CoreView::SecretPlacement(v.unredacted().held(v.buffer())),
            Self::PlainValuePlacement(v) => {
                CoreView::PlainValuePlacement(v.unredacted().held(v.buffer()))
            }
            Self::AssetPlacement(v) => CoreView::AssetPlacement(v.unredacted().held(v.buffer())),
            Self::UserProfile(v) => CoreView::UserProfile(v.unredacted().held(v.buffer())),

            _ if EntityType::is_reported(self.series()) => return None,
            _ => CoreView::Whole(self.clone()),
        })
    }
}
impl CoreView {
    /// The view of bytes of a peer.
    pub fn validated(series: u32, bytes: Buffer) -> Result<Self, Malformed> {
        match series {
            1 => Ok(Self::Deployment(
                crate::partitions::unredacted::Deployment::validated(bytes)?.0,
            )),
            3 => Ok(Self::Node(
                crate::partitions::unredacted::Node::validated(bytes)?.0,
            )),
            4 => Ok(Self::Secret(
                crate::partitions::unredacted::Secret::validated(bytes)?.0,
            )),
            5 => Ok(Self::PlainValue(
                crate::partitions::unredacted::PlainValue::validated(bytes)?.0,
            )),
            9 => Ok(Self::User(
                crate::partitions::unredacted::User::validated(bytes)?.0,
            )),
            10 => Ok(Self::VaultDirectory(
                crate::partitions::unredacted::VaultDirectory::validated(bytes)?.0,
            )),
            11 => Ok(Self::AssetDirectory(
                crate::partitions::unredacted::AssetDirectory::validated(bytes)?.0,
            )),
            14 => Ok(Self::SystemConfig(
                crate::partitions::unredacted::SystemConfig::validated(bytes)?.0,
            )),
            27 => Ok(Self::UserInvite(
                crate::partitions::unredacted::UserInvite::validated(bytes)?.0,
            )),
            29 => Ok(Self::NodeInvite(
                crate::partitions::unredacted::NodeInvite::validated(bytes)?.0,
            )),
            30 => Ok(Self::NodeProfile(
                crate::partitions::unredacted::NodeProfile::validated(bytes)?.0,
            )),
            33 => Ok(Self::InstanceSession(
                crate::partitions::unredacted::InstanceSession::validated(bytes)?.0,
            )),
            35 => Ok(Self::AgentSessionInvite(
                crate::partitions::unredacted::AgentSessionInvite::validated(bytes)?.0,
            )),
            36 => Ok(Self::AssetContent(
                crate::partitions::unredacted::AssetContent::validated(bytes)?.0,
            )),
            38 => Ok(Self::CustodialKeyRecovery(
                crate::partitions::unredacted::CustodialKeyRecovery::validated(bytes)?.0,
            )),
            52 => Ok(Self::GuardKeyRecovery(
                crate::partitions::unredacted::GuardKeyRecovery::validated(bytes)?.0,
            )),
            54 => Ok(Self::PrincipalInventory(
                crate::partitions::unredacted::PrincipalInventory::validated(bytes)?.0,
            )),
            63 => Ok(Self::SecretPlacement(
                crate::partitions::unredacted::SecretPlacement::validated(bytes)?.0,
            )),
            64 => Ok(Self::PlainValuePlacement(
                crate::partitions::unredacted::PlainValuePlacement::validated(bytes)?.0,
            )),
            65 => Ok(Self::AssetPlacement(
                crate::partitions::unredacted::AssetPlacement::validated(bytes)?.0,
            )),
            66 => Ok(Self::UserProfile(
                crate::partitions::unredacted::UserProfile::validated(bytes)?.0,
            )),
            2 | 6 | 7 | 8 | 19 | 22 | 26 | 28 | 32 | 37 | 40 | 41 | 43 | 44 | 45 | 46 | 47 | 48
            | 49 | 50 | 51 | 53 | 55 | 56 | 57 | 58 | 59 | 60 | 61 | 62 => {
                Ok(Self::Whole(EntityView::validated(series, bytes)?.0))
            }
            _ => Err(Malformed),
        }
    }
    pub fn id(&self) -> u64 {
        match self {
            Self::Whole(v) => v.id(),
            Self::Deployment(v) => v.id(),
            Self::Node(v) => v.id(),
            Self::Secret(v) => v.id(),
            Self::PlainValue(v) => v.id(),
            Self::User(v) => v.id(),
            Self::VaultDirectory(v) => v.id(),
            Self::AssetDirectory(v) => v.id(),
            Self::SystemConfig(_) => 1,
            Self::UserInvite(v) => v.id(),
            Self::NodeInvite(v) => v.id(),
            Self::NodeProfile(v) => v.id(),
            Self::InstanceSession(v) => v.id(),
            Self::AgentSessionInvite(v) => v.id(),
            Self::AssetContent(v) => v.id(),
            Self::CustodialKeyRecovery(v) => v.id(),
            Self::GuardKeyRecovery(v) => v.id(),
            Self::PrincipalInventory(v) => v.id(),
            Self::SecretPlacement(v) => v.secret_id(),
            Self::PlainValuePlacement(v) => v.plain_value_id(),
            Self::AssetPlacement(v) => v.asset_id(),
            Self::UserProfile(v) => v.user_id(),
        }
    }
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Whole(v) => v.as_bytes(),
            Self::Deployment(v) => v.as_bytes(),
            Self::Node(v) => v.as_bytes(),
            Self::Secret(v) => v.as_bytes(),
            Self::PlainValue(v) => v.as_bytes(),
            Self::User(v) => v.as_bytes(),
            Self::VaultDirectory(v) => v.as_bytes(),
            Self::AssetDirectory(v) => v.as_bytes(),
            Self::SystemConfig(v) => v.as_bytes(),
            Self::UserInvite(v) => v.as_bytes(),
            Self::NodeInvite(v) => v.as_bytes(),
            Self::NodeProfile(v) => v.as_bytes(),
            Self::InstanceSession(v) => v.as_bytes(),
            Self::AgentSessionInvite(v) => v.as_bytes(),
            Self::AssetContent(v) => v.as_bytes(),
            Self::CustodialKeyRecovery(v) => v.as_bytes(),
            Self::GuardKeyRecovery(v) => v.as_bytes(),
            Self::PrincipalInventory(v) => v.as_bytes(),
            Self::SecretPlacement(v) => v.as_bytes(),
            Self::PlainValuePlacement(v) => v.as_bytes(),
            Self::AssetPlacement(v) => v.as_bytes(),
            Self::UserProfile(v) => v.as_bytes(),
        }
    }
}

/// An entity that a core subscriber holds.
pub trait CoreRecord: EntityRecord {
    /// The record, or the unredacted partition of a split entity.
    type Visible<'a>;
    fn visible(view: &CoreView) -> Self::Visible<'_>;
    /// The view of bytes of a peer.
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed>;
}

impl CoreRecord for Deployment {
    type Visible<'a> = views::unredacted::DeploymentView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Deployment(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::DeploymentView::validate(bytes)
    }
}

impl CoreRecord for Instance {
    type Visible<'a> = views::core::InstanceView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::Instance(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::InstanceView::validate(bytes)
    }
}

impl CoreRecord for Node {
    type Visible<'a> = views::unredacted::NodeView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Node(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::NodeView::validate(bytes)
    }
}

impl CoreRecord for Secret {
    type Visible<'a> = views::unredacted::SecretView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Secret(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::SecretView::validate(bytes)
    }
}

impl CoreRecord for PlainValue {
    type Visible<'a> = views::unredacted::PlainValueView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::PlainValue(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::PlainValueView::validate(bytes)
    }
}

impl CoreRecord for Asset {
    type Visible<'a> = views::core::AssetView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::Asset(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::AssetView::validate(bytes)
    }
}

impl CoreRecord for NetworkPolicy {
    type Visible<'a> = views::core::NetworkPolicyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::NetworkPolicy(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::NetworkPolicyView::validate(bytes)
    }
}

impl CoreRecord for Space {
    type Visible<'a> = views::core::SpaceView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::Space(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::SpaceView::validate(bytes)
    }
}

impl CoreRecord for User {
    type Visible<'a> = views::unredacted::UserView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::User(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::UserView::validate(bytes)
    }
}

impl CoreRecord for VaultDirectory {
    type Visible<'a> = views::unredacted::VaultDirectoryView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::VaultDirectory(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::VaultDirectoryView::validate(bytes)
    }
}

impl CoreRecord for AssetDirectory {
    type Visible<'a> = views::unredacted::AssetDirectoryView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::AssetDirectory(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::AssetDirectoryView::validate(bytes)
    }
}

impl CoreRecord for SystemConfig {
    type Visible<'a> = views::unredacted::SystemConfigView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::SystemConfig(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::SystemConfigView::validate(bytes)
    }
}

impl CoreRecord for NixStoreGeneration {
    type Visible<'a> = views::core::NixStoreGenerationView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::NixStoreGeneration(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::NixStoreGenerationView::validate(bytes)
    }
}

impl CoreRecord for NodeAccessPolicy {
    type Visible<'a> = views::core::NodeAccessPolicyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::NodeAccessPolicy(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::NodeAccessPolicyView::validate(bytes)
    }
}

impl CoreRecord for AcmeIssuanceAttempt {
    type Visible<'a> = views::core::AcmeIssuanceAttemptView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::AcmeIssuanceAttempt(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::AcmeIssuanceAttemptView::validate(bytes)
    }
}

impl CoreRecord for UserInvite {
    type Visible<'a> = views::unredacted::UserInviteView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::UserInvite(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::UserInviteView::validate(bytes)
    }
}

impl CoreRecord for UserRecovery {
    type Visible<'a> = views::core::UserRecoveryView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::UserRecovery(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::UserRecoveryView::validate(bytes)
    }
}

impl CoreRecord for NodeInvite {
    type Visible<'a> = views::unredacted::NodeInviteView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::NodeInvite(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::NodeInviteView::validate(bytes)
    }
}

impl CoreRecord for NodeProfile {
    type Visible<'a> = views::unredacted::NodeProfileView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::NodeProfile(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::NodeProfileView::validate(bytes)
    }
}

impl CoreRecord for SpaceServiceAccount {
    type Visible<'a> = views::core::SpaceServiceAccountView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::SpaceServiceAccount(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::SpaceServiceAccountView::validate(bytes)
    }
}

impl CoreRecord for InstanceSession {
    type Visible<'a> = views::unredacted::InstanceSessionView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::InstanceSession(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::InstanceSessionView::validate(bytes)
    }
}

impl CoreRecord for AgentSessionInvite {
    type Visible<'a> = views::unredacted::AgentSessionInviteView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::AgentSessionInvite(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::AgentSessionInviteView::validate(bytes)
    }
}

impl CoreRecord for AssetContent {
    type Visible<'a> = views::unredacted::AssetContentView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::AssetContent(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::AssetContentView::validate(bytes)
    }
}

impl CoreRecord for CustodialKey {
    type Visible<'a> = views::core::CustodialKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::CustodialKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::CustodialKeyView::validate(bytes)
    }
}

impl CoreRecord for CustodialKeyRecovery {
    type Visible<'a> = views::unredacted::CustodialKeyRecoveryView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::CustodialKeyRecovery(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::CustodialKeyRecoveryView::validate(bytes)
    }
}

impl CoreRecord for CustodianPair {
    type Visible<'a> = views::core::CustodianPairView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::CustodianPair(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::CustodianPairView::validate(bytes)
    }
}

impl CoreRecord for CustodianContribution {
    type Visible<'a> = views::core::CustodianContributionView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::CustodianContribution(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::CustodianContributionView::validate(bytes)
    }
}

impl CoreRecord for Ingress {
    type Visible<'a> = views::core::IngressView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::Ingress(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::IngressView::validate(bytes)
    }
}

impl CoreRecord for UserKey {
    type Visible<'a> = views::core::UserKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::UserKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::UserKeyView::validate(bytes)
    }
}

impl CoreRecord for UserSigningKey {
    type Visible<'a> = views::core::UserSigningKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::UserSigningKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::UserSigningKeyView::validate(bytes)
    }
}

impl CoreRecord for AgentSigningKey {
    type Visible<'a> = views::core::AgentSigningKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::AgentSigningKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::AgentSigningKeyView::validate(bytes)
    }
}

impl CoreRecord for UserInviteKey {
    type Visible<'a> = views::core::UserInviteKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::UserInviteKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::UserInviteKeyView::validate(bytes)
    }
}

impl CoreRecord for UserRecoveryKey {
    type Visible<'a> = views::core::UserRecoveryKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::UserRecoveryKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::UserRecoveryKeyView::validate(bytes)
    }
}

impl CoreRecord for NodeInviteKey {
    type Visible<'a> = views::core::NodeInviteKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::NodeInviteKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::NodeInviteKeyView::validate(bytes)
    }
}

impl CoreRecord for AgentSessionInviteKey {
    type Visible<'a> = views::core::AgentSessionInviteKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::AgentSessionInviteKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::AgentSessionInviteKeyView::validate(bytes)
    }
}

impl CoreRecord for GuardKey {
    type Visible<'a> = views::core::GuardKeyView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::GuardKey(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::GuardKeyView::validate(bytes)
    }
}

impl CoreRecord for GuardKeyRecovery {
    type Visible<'a> = views::unredacted::GuardKeyRecoveryView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::GuardKeyRecovery(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::GuardKeyRecoveryView::validate(bytes)
    }
}

impl CoreRecord for ControlWrite {
    type Visible<'a> = views::core::ControlWriteView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::ControlWrite(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::ControlWriteView::validate(bytes)
    }
}

impl CoreRecord for PrincipalInventory {
    type Visible<'a> = views::unredacted::PrincipalInventoryView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::PrincipalInventory(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::PrincipalInventoryView::validate(bytes)
    }
}

impl CoreRecord for ParticipantConnectivity {
    type Visible<'a> = views::core::ParticipantConnectivityView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::ParticipantConnectivity(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::ParticipantConnectivityView::validate(bytes)
    }
}

impl CoreRecord for ClusterGrant {
    type Visible<'a> = views::core::ClusterGrantView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::ClusterGrant(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::ClusterGrantView::validate(bytes)
    }
}

impl CoreRecord for SpaceGrant {
    type Visible<'a> = views::core::SpaceGrantView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::SpaceGrant(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::SpaceGrantView::validate(bytes)
    }
}

impl CoreRecord for ClusterGrantTemplate {
    type Visible<'a> = views::core::ClusterGrantTemplateView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::ClusterGrantTemplate(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::ClusterGrantTemplateView::validate(bytes)
    }
}

impl CoreRecord for SpaceGrantTemplate {
    type Visible<'a> = views::core::SpaceGrantTemplateView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::SpaceGrantTemplate(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::SpaceGrantTemplateView::validate(bytes)
    }
}

impl CoreRecord for DomainAllocation {
    type Visible<'a> = views::core::DomainAllocationView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::DomainAllocation(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::DomainAllocationView::validate(bytes)
    }
}

impl CoreRecord for Source {
    type Visible<'a> = views::core::SourceView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::Source(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::SourceView::validate(bytes)
    }
}

impl CoreRecord for ClusterServiceAccount {
    type Visible<'a> = views::core::ClusterServiceAccountView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::Whole(EntityView::ClusterServiceAccount(v)) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::core::ClusterServiceAccountView::validate(bytes)
    }
}

impl CoreRecord for SecretPlacement {
    type Visible<'a> = views::unredacted::SecretPlacementView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::SecretPlacement(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::SecretPlacementView::validate(bytes)
    }
}

impl CoreRecord for PlainValuePlacement {
    type Visible<'a> = views::unredacted::PlainValuePlacementView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::PlainValuePlacement(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::PlainValuePlacementView::validate(bytes)
    }
}

impl CoreRecord for AssetPlacement {
    type Visible<'a> = views::unredacted::AssetPlacementView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::AssetPlacement(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::AssetPlacementView::validate(bytes)
    }
}

impl CoreRecord for UserProfile {
    type Visible<'a> = views::unredacted::UserProfileView<&'a [u8]>;
    fn visible(view: &CoreView) -> Self::Visible<'_> {
        let CoreView::UserProfile(v) = view else {
            unreachable!("series and entity type agree")
        };
        v.as_ref()
    }
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed> {
        views::unredacted::UserProfileView::validate(bytes)
    }
}

/// Reconstruct the proposed create or clone without reading private data.
/// The operation determines whether the leader assigns the entity ID. A
/// singleton has no arm: its proposal states the ID 1.
pub(crate) fn unassigned(series: u32, id: u64, bytes: &[u8]) -> Result<Vec<u8>, Malformed> {
    match series {
        1 => {
            let v = crate::views::unredacted::DeploymentView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        2 => {
            let v = crate::views::core::InstanceView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        3 => {
            let v = crate::views::unredacted::NodeView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        4 => {
            let v = crate::views::unredacted::SecretView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        5 => {
            let v = crate::views::unredacted::PlainValueView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        6 => {
            let v = crate::views::core::AssetView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        7 => {
            let v = crate::views::core::NetworkPolicyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        8 => {
            let v = crate::views::core::SpaceView::validate(bytes)?;
            if v.id().0 != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(SpaceNumber(0)))?.into_bytes())
        }
        9 => {
            let v = crate::views::unredacted::UserView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        10 => {
            let v = crate::views::unredacted::VaultDirectoryView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        11 => {
            let v = crate::views::unredacted::AssetDirectoryView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        15 => {
            let v = crate::views::unredacted::InstanceStatusView::validate(bytes)?;
            if v.instance_id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.instance_id(0))?.into_bytes())
        }
        16 => {
            let v = crate::views::unredacted::NodeObservedStatusView::validate(bytes)?;
            if v.node_id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.node_id(0))?.into_bytes())
        }
        17 => {
            let v = crate::views::unredacted::AgentSessionView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        18 => {
            let v = crate::views::unredacted::UserSessionView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        19 => {
            let v = crate::views::core::NixStoreGenerationView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        22 => {
            let v = crate::views::core::NodeAccessPolicyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        23 => {
            let v = crate::views::unredacted::LogChunkView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        24 => {
            let v = crate::views::unredacted::DeploymentMetricsChunkView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        25 => {
            let v = crate::views::unredacted::NodeMetricsChunkView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        26 => {
            let v = crate::views::core::AcmeIssuanceAttemptView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        27 => {
            let v = crate::views::unredacted::UserInviteView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        28 => {
            let v = crate::views::core::UserRecoveryView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        29 => {
            let v = crate::views::unredacted::NodeInviteView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        30 => {
            let v = crate::views::unredacted::NodeProfileView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        31 => {
            let v = crate::views::unredacted::NodeReportedStatusView::validate(bytes)?;
            if v.node_id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.node_id(0))?.into_bytes())
        }
        32 => {
            let v = crate::views::core::SpaceServiceAccountView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        33 => {
            let v = crate::views::unredacted::InstanceSessionView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        35 => {
            let v = crate::views::unredacted::AgentSessionInviteView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        36 => {
            let v = crate::views::unredacted::AssetContentView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        37 => {
            let v = crate::views::core::CustodialKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        38 => {
            let v = crate::views::unredacted::CustodialKeyRecoveryView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        40 => {
            let v = crate::views::core::CustodianPairView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        41 => {
            let v = crate::views::core::CustodianContributionView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        43 => {
            let v = crate::views::core::IngressView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        44 => {
            let v = crate::views::core::UserKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        45 => {
            let v = crate::views::core::UserSigningKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        46 => {
            let v = crate::views::core::AgentSigningKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        47 => {
            let v = crate::views::core::UserInviteKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        48 => {
            let v = crate::views::core::UserRecoveryKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        49 => {
            let v = crate::views::core::NodeInviteKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        50 => {
            let v = crate::views::core::AgentSessionInviteKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        51 => {
            let v = crate::views::core::GuardKeyView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        52 => {
            let v = crate::views::unredacted::GuardKeyRecoveryView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        54 => {
            let v = crate::views::unredacted::PrincipalInventoryView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        55 => {
            let v = crate::views::core::ParticipantConnectivityView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        56 => {
            let v = crate::views::core::ClusterGrantView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        57 => {
            let v = crate::views::core::SpaceGrantView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        58 => {
            let v = crate::views::core::ClusterGrantTemplateView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        59 => {
            let v = crate::views::core::SpaceGrantTemplateView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        60 => {
            let v = crate::views::core::DomainAllocationView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        61 => {
            let v = crate::views::core::SourceView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        62 => {
            let v = crate::views::core::ClusterServiceAccountView::validate(bytes)?;
            if v.id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.id(0))?.into_bytes())
        }
        63 => {
            let v = crate::views::unredacted::SecretPlacementView::validate(bytes)?;
            if v.secret_id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.secret_id(0))?.into_bytes())
        }
        64 => {
            let v = crate::views::unredacted::PlainValuePlacementView::validate(bytes)?;
            if v.plain_value_id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.plain_value_id(0))?.into_bytes())
        }
        65 => {
            let v = crate::views::unredacted::AssetPlacementView::validate(bytes)?;
            if v.asset_id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.asset_id(0))?.into_bytes())
        }
        66 => {
            let v = crate::views::unredacted::UserProfileView::validate(bytes)?;
            if v.user_id() != id {
                return Err(Malformed);
            }
            Ok(v.with(|edit| edit.user_id(0))?.into_bytes())
        }
        _ => Err(Malformed),
    }
}

/// Decode the disclosed part of a reported mutation in a mixed write.
/// A core subscriber checks its key without retaining reported state.
pub fn reported_key(series: u32, bytes: &[u8]) -> Result<u64, Malformed> {
    match series {
        15 => {
            let v = crate::views::unredacted::InstanceStatusView::validate(bytes)?;
            Ok(v.instance_id())
        }
        16 => {
            let v = crate::views::unredacted::NodeObservedStatusView::validate(bytes)?;
            Ok(v.node_id())
        }
        17 => {
            let v = crate::views::unredacted::AgentSessionView::validate(bytes)?;
            Ok(v.id())
        }
        18 => {
            let v = crate::views::unredacted::UserSessionView::validate(bytes)?;
            Ok(v.id())
        }
        23 => {
            let v = crate::views::unredacted::LogChunkView::validate(bytes)?;
            Ok(v.id())
        }
        24 => {
            let v = crate::views::unredacted::DeploymentMetricsChunkView::validate(bytes)?;
            Ok(v.id())
        }
        25 => {
            let v = crate::views::unredacted::NodeMetricsChunkView::validate(bytes)?;
            Ok(v.id())
        }
        31 => {
            let v = crate::views::unredacted::NodeReportedStatusView::validate(bytes)?;
            Ok(v.node_id())
        }
        _ => Err(Malformed),
    }
}

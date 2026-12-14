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
    SystemConfig = 15,
    InstanceStatus = 16,
    NodeObservedStatus = 17,
    AgentSession = 18,
    UserSession = 19,
    NixStoreReset = 20,
    SecretKeyslot = 21,
    SpaceDomainPolicy = 22,
    NodeAccessPolicy = 23,
    LogChunk = 24,
    DeploymentMetricsChunk = 25,
    NodeMetricsChunk = 26,
    AcmeIssuanceAttempt = 27,
    UserInvite = 28,
    UserRecovery = 29,
    NodeInvite = 30,
    NodeProfile = 31,
    NodeReportedStatus = 32,
    ServiceAccount = 33,
    InstanceSession = 34,
    RootKey = 35,
    AgentSessionInvite = 36,
    AssetContent = 37,
}
impl EntityType {
    pub const ALL: [Self; 36] = [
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
        Self::NixStoreReset,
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
    ];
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
    NixStoreReset(Box<NixStoreReset>),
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
}
impl Entity {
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
            Self::NixStoreReset(_) => EntityType::NixStoreReset,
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
        }
    }
    pub fn id(&self) -> u64 {
        match self {
            Self::Deployment(v) => v.id,
            Self::Instance(v) => v.id,
            Self::Node(v) => v.id,
            Self::Secret(v) => v.id,
            Self::PlainValue(v) => v.id,
            Self::Asset(v) => v.id,
            Self::NetworkPolicy(v) => v.id,
            Self::Space(v) => v.id.0,
            Self::User(v) => v.id,
            Self::VaultDirectory(v) => v.id,
            Self::AssetDirectory(v) => v.id,
            Self::AuthzGrantTemplate(v) => v.id,
            Self::AuthzGrant(v) => v.id,
            Self::SystemConfig(v) => u64::from(v.id.0),
            Self::InstanceStatus(v) => v.instance_id,
            Self::NodeObservedStatus(v) => v.node_id,
            Self::AgentSession(v) => v.id,
            Self::UserSession(v) => v.id,
            Self::NixStoreReset(v) => v.id,
            Self::SecretKeyslot(v) => v.id,
            Self::SpaceDomainPolicy(v) => v.id,
            Self::NodeAccessPolicy(v) => v.id,
            Self::LogChunk(v) => v.id,
            Self::DeploymentMetricsChunk(v) => v.id,
            Self::NodeMetricsChunk(v) => v.id,
            Self::AcmeIssuanceAttempt(v) => v.id,
            Self::UserInvite(v) => v.id,
            Self::UserRecovery(v) => v.id,
            Self::NodeInvite(v) => v.id,
            Self::NodeProfile(v) => v.id,
            Self::NodeReportedStatus(v) => v.node_id,
            Self::ServiceAccount(v) => v.id,
            Self::InstanceSession(v) => v.id,
            Self::RootKey(v) => v.id,
            Self::AgentSessionInvite(v) => v.id,
            Self::AssetContent(v) => v.id,
        }
    }
    pub fn assign(&mut self, id: u64) -> Result<(), Malformed> {
        match self {
            Self::Deployment(v) => v.id = id,
            Self::Instance(v) => v.id = id,
            Self::Node(v) => v.id = id,
            Self::Secret(v) => v.id = id,
            Self::PlainValue(v) => v.id = id,
            Self::Asset(v) => v.id = id,
            Self::NetworkPolicy(v) => v.id = id,
            Self::Space(v) => v.id.0 = id,
            Self::User(v) => v.id = id,
            Self::VaultDirectory(v) => v.id = id,
            Self::AssetDirectory(v) => v.id = id,
            Self::AuthzGrantTemplate(v) => v.id = id,
            Self::AuthzGrant(v) => v.id = id,
            Self::SystemConfig(v) => v.id.0 = u8::try_from(id).map_err(|_| Malformed)?,
            Self::InstanceStatus(v) => v.instance_id = id,
            Self::NodeObservedStatus(v) => v.node_id = id,
            Self::AgentSession(v) => v.id = id,
            Self::UserSession(v) => v.id = id,
            Self::NixStoreReset(v) => v.id = id,
            Self::SecretKeyslot(v) => v.id = id,
            Self::SpaceDomainPolicy(v) => v.id = id,
            Self::NodeAccessPolicy(v) => v.id = id,
            Self::LogChunk(v) => v.id = id,
            Self::DeploymentMetricsChunk(v) => v.id = id,
            Self::NodeMetricsChunk(v) => v.id = id,
            Self::AcmeIssuanceAttempt(v) => v.id = id,
            Self::UserInvite(v) => v.id = id,
            Self::UserRecovery(v) => v.id = id,
            Self::NodeInvite(v) => v.id = id,
            Self::NodeProfile(v) => v.id = id,
            Self::NodeReportedStatus(v) => v.node_id = id,
            Self::ServiceAccount(v) => v.id = id,
            Self::InstanceSession(v) => v.id = id,
            Self::RootKey(v) => v.id = id,
            Self::AgentSessionInvite(v) => v.id = id,
            Self::AssetContent(v) => v.id = id,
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
            Self::NixStoreReset(v) => v.encoded(),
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
            15 => Ok(SystemConfig::decode(bytes)?.into()),
            16 => Ok(InstanceStatus::decode(bytes)?.into()),
            17 => Ok(NodeObservedStatus::decode(bytes)?.into()),
            18 => Ok(AgentSession::decode(bytes)?.into()),
            19 => Ok(UserSession::decode(bytes)?.into()),
            20 => Ok(NixStoreReset::decode(bytes)?.into()),
            21 => Ok(SecretKeyslot::decode(bytes)?.into()),
            22 => Ok(SpaceDomainPolicy::decode(bytes)?.into()),
            23 => Ok(NodeAccessPolicy::decode(bytes)?.into()),
            24 => Ok(LogChunk::decode(bytes)?.into()),
            25 => Ok(DeploymentMetricsChunk::decode(bytes)?.into()),
            26 => Ok(NodeMetricsChunk::decode(bytes)?.into()),
            27 => Ok(AcmeIssuanceAttempt::decode(bytes)?.into()),
            28 => Ok(UserInvite::decode(bytes)?.into()),
            29 => Ok(UserRecovery::decode(bytes)?.into()),
            30 => Ok(NodeInvite::decode(bytes)?.into()),
            31 => Ok(NodeProfile::decode(bytes)?.into()),
            32 => Ok(NodeReportedStatus::decode(bytes)?.into()),
            33 => Ok(ServiceAccount::decode(bytes)?.into()),
            34 => Ok(InstanceSession::decode(bytes)?.into()),
            35 => Ok(RootKey::decode(bytes)?.into()),
            36 => Ok(AgentSessionInvite::decode(bytes)?.into()),
            37 => Ok(AssetContent::decode(bytes)?.into()),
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

impl From<NixStoreReset> for Entity {
    fn from(v: NixStoreReset) -> Self {
        Self::NixStoreReset(Box::new(v))
    }
}
impl EntityRecord for NixStoreReset {
    const TYPE: EntityType = EntityType::NixStoreReset;
    fn borrow(entity: &Entity) -> &Self {
        let Entity::NixStoreReset(v) = entity else {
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

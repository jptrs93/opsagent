use datamodel::block::{AuthorKind, EventHeaderSession, MutationKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum EntityType {
    Deployment = 1,
    Instance = 2,
    Node = 3,
    Secret = 4,
    PlainValue = 5,
    Asset = 6,
    Space = 8,
    User = 9,
    AuthzGrant = 13,
    SystemConfig = 15,
    InstanceStatus = 16,
    NodeObservedStatus = 17,
    AgentSession = 18,
    UserSession = 19,
    LogChunk = 24,
    DeploymentMetricsChunk = 25,
    NodeMetricsChunk = 26,
    UserInvite = 28,
    NodeInvite = 30,
    NodeProfile = 31,
    NodeReportedStatus = 32,
    SpaceServiceAccount = 33,
    InstanceSession = 34,
    AgentSessionInvite = 36,
    AssetContent = 37,
    UserKey = 44,
    AgentSigningKey = 46,
    UserInviteKey = 47,
    NodeInviteKey = 49,
    AgentSessionInviteKey = 50,
    GuardKey = 51,
    SecretPlacement = 63,
    PlainValuePlacement = 64,
    AssetPlacement = 65,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stream {
    Core,
    Reported,
}

impl EntityType {
    pub const ALL: [EntityType; 34] = [
        EntityType::Deployment,
        EntityType::Instance,
        EntityType::Node,
        EntityType::Secret,
        EntityType::PlainValue,
        EntityType::Asset,
        EntityType::Space,
        EntityType::User,
        EntityType::AuthzGrant,
        EntityType::SystemConfig,
        EntityType::InstanceStatus,
        EntityType::NodeObservedStatus,
        EntityType::AgentSession,
        EntityType::UserSession,
        EntityType::LogChunk,
        EntityType::DeploymentMetricsChunk,
        EntityType::NodeMetricsChunk,
        EntityType::UserInvite,
        EntityType::NodeInvite,
        EntityType::NodeProfile,
        EntityType::NodeReportedStatus,
        EntityType::SpaceServiceAccount,
        EntityType::InstanceSession,
        EntityType::AgentSessionInvite,
        EntityType::AssetContent,
        EntityType::UserKey,
        EntityType::AgentSigningKey,
        EntityType::UserInviteKey,
        EntityType::NodeInviteKey,
        EntityType::AgentSessionInviteKey,
        EntityType::GuardKey,
        EntityType::SecretPlacement,
        EntityType::PlainValuePlacement,
        EntityType::AssetPlacement,
    ];

    pub fn of(number: u32) -> Option<EntityType> {
        EntityType::ALL
            .into_iter()
            .find(|entity_type| *entity_type as u32 == number)
    }

    pub fn stream(self) -> Stream {
        match self {
            EntityType::InstanceStatus
            | EntityType::NodeObservedStatus
            | EntityType::AgentSession
            | EntityType::UserSession
            | EntityType::LogChunk
            | EntityType::DeploymentMetricsChunk
            | EntityType::NodeMetricsChunk
            | EntityType::NodeReportedStatus => Stream::Reported,
            _ => Stream::Core,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            EntityType::Deployment => "Deployment",
            EntityType::Instance => "Instance",
            EntityType::Node => "Node",
            EntityType::Secret => "Secret",
            EntityType::PlainValue => "PlainValue",
            EntityType::Asset => "Asset",
            EntityType::Space => "Space",
            EntityType::User => "User",
            EntityType::AuthzGrant => "AuthzGrant",
            EntityType::SystemConfig => "SystemConfig",
            EntityType::InstanceStatus => "InstanceStatus",
            EntityType::NodeObservedStatus => "NodeObservedStatus",
            EntityType::AgentSession => "AgentSession",
            EntityType::UserSession => "UserSession",
            EntityType::LogChunk => "LogChunk",
            EntityType::DeploymentMetricsChunk => "DeploymentMetricsChunk",
            EntityType::NodeMetricsChunk => "NodeMetricsChunk",
            EntityType::UserInvite => "UserInvite",
            EntityType::NodeInvite => "NodeInvite",
            EntityType::NodeProfile => "NodeProfile",
            EntityType::NodeReportedStatus => "NodeReportedStatus",
            EntityType::SpaceServiceAccount => "SpaceServiceAccount",
            EntityType::InstanceSession => "InstanceSession",
            EntityType::AgentSessionInvite => "AgentSessionInvite",
            EntityType::AssetContent => "AssetContent",
            EntityType::AgentSigningKey => "AgentSigningKey",
            EntityType::UserInviteKey => "UserInviteKey",
            EntityType::NodeInviteKey => "NodeInviteKey",
            EntityType::AgentSessionInviteKey => "AgentSessionInviteKey",
            EntityType::GuardKey => "GuardKey",
            EntityType::SecretPlacement => "SecretPlacement",
            EntityType::PlainValuePlacement => "PlainValuePlacement",
            EntityType::AssetPlacement => "AssetPlacement",
            EntityType::UserKey => "UserKey",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub entity_type: EntityType,
    pub kind: MutationKind,
    pub id: u64,
    pub payload: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub author_kind: AuthorKind,
    pub author: u64,
    /// The live caller used for upload claims. Only an instance session
    /// enters the accepted write header.
    pub session: Option<EventHeaderSession>,
    pub operation_id: u32,
    pub changes: Vec<Change>,
}

impl Write {
    pub fn by(author_kind: AuthorKind, author: u64) -> Self {
        Self {
            author_kind,
            author,
            session: None,
            operation_id: 0,
            changes: Vec::new(),
        }
    }

    pub fn session(mut self, session: EventHeaderSession) -> Self {
        self.session = Some(session);
        self
    }

    pub fn operation(mut self, operation_id: u32) -> Self {
        self.operation_id = operation_id;
        self
    }

    pub fn change(
        mut self,
        entity_type: EntityType,
        kind: MutationKind,
        id: u64,
        payload: Vec<u8>,
    ) -> Self {
        assert!(
            kind != MutationKind::Delete,
            "a change with a payload is not a delete"
        );
        self.changes.push(Change {
            entity_type,
            kind,
            id,
            payload: Some(payload),
        });
        self
    }

    pub fn delete(mut self, entity_type: EntityType, id: u64) -> Self {
        self.changes.push(Change {
            entity_type,
            kind: MutationKind::Delete,
            id,
            payload: None,
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entity_type_is_found_by_its_number_and_the_reported_ones_are_in_their_stream() {
        for entity_type in EntityType::ALL {
            assert_eq!(EntityType::of(entity_type as u32), Some(entity_type));
        }
        assert_eq!(EntityType::of(14), None);
        let reported = EntityType::ALL
            .into_iter()
            .filter(|entity_type| entity_type.stream() == Stream::Reported)
            .map(|entity_type| entity_type as u32)
            .collect::<Vec<u32>>();
        assert_eq!(reported, [16, 17, 18, 19, 24, 25, 26, 32]);
    }
}

//! A proposed version is carried in the header. The entity is the entire new value.
use crate::{
    block::{self, MutationBody, MutationHeader, MutationKind::*},
    codec::Malformed,
    operations::{Entity, EntityType, Mutation},
};

impl From<Mutation> for block::Mutation {
    fn from(change: Mutation) -> Self {
        let (kind, entity, version, source_id) = match change {
            Mutation::Create(v) => (Create, v, 1, 0),
            Mutation::Update { entity, version } => (Update, entity, version, 0),
            Mutation::Clone { entity, source_id } => (Clone, entity, 1, source_id),
            Mutation::Delete {
                entity_type,
                id,
                version,
            } => {
                return Self {
                    header: MutationHeader {
                        kind: Delete,
                        entity_type: entity_type as u32,
                        entity_id: id,
                        version,
                        source_id: 0,
                    },
                    body: MutationBody { payload: None },
                };
            }
        };
        Self {
            header: MutationHeader {
                kind,
                entity_type: entity.series(),
                entity_id: entity.id(),
                version,
                source_id,
            },
            body: MutationBody {
                payload: Some(entity.encoded()),
            },
        }
    }
}

impl TryFrom<block::Mutation> for Mutation {
    type Error = Malformed;

    fn try_from(change: block::Mutation) -> Result<Self, Malformed> {
        let MutationHeader {
            kind,
            entity_type,
            entity_id,
            version,
            source_id,
        } = change.header;
        if (source_id != 0) != (kind == Clone) || matches!(kind, Create | Clone) && version != 1 {
            return Err(Malformed);
        }
        if kind == Delete {
            if change.body.payload.is_some() {
                return Err(Malformed);
            }
            let entity_type = EntityType::ALL
                .into_iter()
                .find(|&v| v as u32 == entity_type)
                .ok_or(Malformed)?;
            return Ok(Self::Delete {
                entity_type,
                id: entity_id,
                version,
            });
        }
        let entity = Entity::decode(entity_type, &change.body.payload.ok_or(Malformed)?)?;
        if entity.id() != entity_id {
            return Err(Malformed);
        }
        Ok(match kind {
            Create => Self::Create(entity),
            Update => Self::Update { entity, version },
            Clone => Self::Clone { entity, source_id },
            Delete => unreachable!(),
        })
    }
}

impl crate::protocols::SessionInfo {
    /// The operation chosen by the client supplies the remaining header field.
    pub fn write(
        &self,
        author_time: i64,
        changes: impl IntoIterator<Item = Mutation>,
    ) -> crate::protocols::AuthoredWrite {
        use crate::protocols::{AuthoredWrite, SessionKind::*};
        use block::{AuthorKind, EventHeaderSession::*};
        let (author_kind, session) = match self.kind {
            User => (AuthorKind::User, UserSessionId(self.session_id)),
            Agent => (AuthorKind::User, AgentSessionId(self.session_id)),
            Instance => (
                AuthorKind::ServiceAccount,
                InstanceSessionId(self.session_id),
            ),
        };
        AuthoredWrite {
            author_kind,
            author: self.principal_id,
            session: Some(session),
            author_time,
            mutations: changes.into_iter().map(Into::into).collect(),
            signature: None,
        }
    }
}

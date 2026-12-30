//! A proposed version is carried in the header. The entity is the entire new value.
use crate::{
    block::{self, MutationBody, MutationHeader, MutationKind::*},
    codec::Malformed,
    operations::{Change, Entity, EntityType, EntityView, Mutation},
    views::Buffer,
};

/// An entity that this process authored, encoded once.
impl From<&Entity> for EntityView {
    fn from(entity: &Entity) -> Self {
        Self::trusted(entity.series(), entity.encoded().into()).expect("encoded entity")
    }
}

impl From<Mutation> for Change {
    fn from(change: Mutation) -> Self {
        let view = |v: Entity| EntityView::from(&v);
        match change {
            Mutation::Create(v) => Self::Create(view(v)),
            Mutation::Update { entity, version } => Self::Update {
                entity: view(entity),
                version,
            },
            Mutation::Delete {
                entity_type,
                id,
                version,
            } => Self::Delete {
                entity_type,
                id,
                version,
            },
            Mutation::Clone { entity, source_id } => Self::Clone {
                entity: view(entity),
                source_id,
            },
        }
    }
}

impl Change {
    /// The mutation of a peer, with the items of the lists and maps of
    /// its entity. The entity keeps the bytes it arrived in.
    pub fn validated(
        header: MutationHeader,
        payload: Option<Buffer>,
    ) -> Result<(Self, usize), Malformed> {
        let MutationHeader {
            kind,
            entity_type,
            entity_id,
            version,
            source_id,
        } = header;
        if (source_id != 0) != (kind == Clone) || matches!(kind, Create | Clone) && version != 1 {
            return Err(Malformed);
        }
        if kind == Delete {
            if payload.is_some() {
                return Err(Malformed);
            }
            let entity_type = EntityType::from_tag(entity_type).ok_or(Malformed)?;
            let delete = Self::Delete {
                entity_type,
                id: entity_id,
                version,
            };
            return Ok((delete, 0));
        }
        let (entity, items) = EntityView::validated(entity_type, payload.ok_or(Malformed)?)?;
        if entity.id() != entity_id {
            return Err(Malformed);
        }
        let change = match kind {
            Create => Self::Create(entity),
            Update => Self::Update { entity, version },
            Clone => Self::Clone { entity, source_id },
            Delete => unreachable!(),
        };
        Ok((change, items))
    }

    pub fn entity(&self) -> Option<&EntityView> {
        match self {
            Self::Create(entity) | Self::Update { entity, .. } | Self::Clone { entity, .. } => {
                Some(entity)
            }
            Self::Delete { .. } => None,
        }
    }

    pub fn entity_mut(&mut self) -> Option<&mut EntityView> {
        match self {
            Self::Create(entity) | Self::Update { entity, .. } | Self::Clone { entity, .. } => {
                Some(entity)
            }
            Self::Delete { .. } => None,
        }
    }

    pub fn header(&self) -> MutationHeader {
        let (kind, version, source_id) = match *self {
            Self::Create(_) => (Create, 1, 0),
            Self::Update { version, .. } => (Update, version, 0),
            Self::Clone { source_id, .. } => (Clone, 1, source_id),
            Self::Delete {
                entity_type,
                id,
                version,
            } => {
                return MutationHeader {
                    kind: Delete,
                    entity_type: entity_type as u32,
                    entity_id: id,
                    version,
                    source_id: 0,
                };
            }
        };
        let entity = self.entity().expect("a change with a value");
        MutationHeader {
            kind,
            entity_type: entity.series(),
            entity_id: entity.id(),
            version,
            source_id,
        }
    }

    pub fn to_mutation(&self) -> Mutation {
        match self {
            Self::Create(v) => Mutation::Create(v.to_entity()),
            Self::Update { entity, version } => Mutation::Update {
                entity: entity.to_entity(),
                version: *version,
            },
            Self::Delete {
                entity_type,
                id,
                version,
            } => Mutation::Delete {
                entity_type: *entity_type,
                id: *id,
                version: *version,
            },
            Self::Clone { entity, source_id } => Mutation::Clone {
                entity: entity.to_entity(),
                source_id: *source_id,
            },
        }
    }
}

impl From<&Change> for block::Mutation {
    fn from(change: &Change) -> Self {
        Self {
            header: change.header(),
            body: MutationBody {
                payload: change.entity().map(|v| v.as_bytes().to_vec()),
            },
        }
    }
}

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

impl TryFrom<block::Mutation> for Change {
    type Error = Malformed;

    fn try_from(change: block::Mutation) -> Result<Self, Malformed> {
        let payload = change.body.payload.map(Buffer::from);
        Ok(Self::validated(change.header, payload)?.0)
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

impl crate::protocols::ProposedWrite {
    /// Generate once at construction, before any custody or signature input.
    pub fn fresh_nonce() -> [u8; 8] {
        getrandom::u64()
            .expect("operating system randomness unavailable for proposal")
            .to_be_bytes()
    }
}

impl From<crate::protocols::ProposalHeader> for block::EventHeader {
    fn from(header: crate::protocols::ProposalHeader) -> Self {
        Self {
            author_kind: header.author_kind,
            author: header.author,
            session: header.session,
            author_time: header.author_time,
            operation_id: header.operation_id,
            nonce: Some(header.nonce),
        }
    }
}

impl crate::protocols::SessionKind {
    pub fn author_kind(self) -> block::AuthorKind {
        use block::AuthorKind;
        match self {
            Self::User => AuthorKind::User,
            Self::Agent => AuthorKind::Agent,
            Self::Instance => AuthorKind::SpaceServiceAccount,
            Self::ClusterInstance => AuthorKind::ClusterServiceAccount,
        }
    }
}

impl crate::protocols::SessionInfo {
    /// Bind the operation when constructing the proposal, before signing it.
    pub fn write(
        &self,
        operation_id: u32,
        author_time: i64,
        changes: impl IntoIterator<Item = Mutation>,
    ) -> crate::protocols::ProposedWrite {
        use crate::protocols::ProposedWrite;
        use block::EventHeaderSession::InstanceSessionId;
        let author_kind = self.kind.author_kind();
        let session = author_kind
            .is_service_account()
            .then_some(InstanceSessionId(self.session_id));
        ProposedWrite {
            signing_context_hint: None,
            header: crate::protocols::ProposalHeader {
                operation_id,
                author_kind,
                author: self.principal_id,
                session,
                author_time,
                nonce: crate::protocols::ProposedWrite::fresh_nonce(),
            },
            mutations: changes.into_iter().map(Into::into).collect(),
            signature: None,
        }
    }
}

impl block::EventHeader {
    /// Operations whose only input is a submitted proposal. Other operations
    /// can also have a leader-generated form, such as bearer invite issuance.
    pub fn requires_nonce(&self) -> bool {
        use crate::operation_id::{client, cluster};
        matches!(
            self.operation_id,
            client::ADMIT_ADMIN
                | client::REWRAP_RECOVERY
                | client::RETIRE_RECOVERY_COPIES
                | client::ENABLE_WRITES
                | client::REVOKE_SESSION
                | client::REVOKE_AGENT_SESSION
                | client::REVOKE_LINK
                | client::REVOKE_USER_SIGNING_KEY
                | client::APPROVE_AGENT_KEY
                | client::REVOKE_AGENT_SIGNING_KEY
                | client::REVOKE_USER_KEY
                | client::REGISTER_USER_KEY
                | client::ENTITY_WRITES
                | client::DEPLOYMENT_MOVE
                | client::PLAIN_VALUE_MOVE
                | client::ASSET_MOVE
                | client::SECRET_VALUE
                | client::SECRET_MOVE
                | client::ROTATE_CUSTODIAL_KEYS
                | client::ROTATE_GUARD_KEY
                | client::VIEWED_UPDATES
                | client::USER_APPROVAL
                | client::REGISTER_LINK_KEY
                | client::ENROLLMENT_REQUEST
                | cluster::REPORT_INVENTORY
                | cluster::NODE_REPORT
                | cluster::NODE_STATUS
                | cluster::INSTANCE_STATUSES
                | cluster::INSTANCE_SESSION
                | cluster::ACME_ATTEMPT_FAILURE
                | cluster::ACME_ATTEMPT_REPORT
                | cluster::ACME_ATTEMPT_CERTIFICATE
                | cluster::ACQUIRE_CUSTODY
                | cluster::REWRAP_CUSTODY
        ) || (self.operation_id == client::COLLECT_AGENT_SESSION
            && self.author_kind == block::AuthorKind::Agent)
    }
}

impl crate::protocols::ReleaseRequest {
    /// The exchange identifier covers the request before signing. A release
    /// never becomes a write and carries no persistent write proof.
    pub fn digest(&self) -> [u8; 32] {
        use crate::{Record, operation_id, protocols::ReleasePurpose};
        use sha2::{Digest, Sha256};
        let operation = match self.context.purpose {
            ReleasePurpose::SessionReveal => operation_id::client::REVEAL_SECRET,
            ReleasePurpose::RuntimeInput => operation_id::cluster::RUNTIME_INPUTS,
            ReleasePurpose::SourceFetch => operation_id::cluster::SOURCE_CREDENTIAL,
        };
        Sha256::new()
            .chain_update(b"OpenDeploy secret release v1")
            .chain_update(operation.to_be_bytes())
            .chain_update(Sha256::digest(self.context.encoded()))
            .chain_update(self.recipient.public_key)
            .finalize()
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{operation_id::client, protocols::ProposedWrite};

    // The smallest create of a peer: an entity that decodes from no bytes.
    fn pair() -> block::Mutation {
        block::Mutation {
            header: MutationHeader {
                kind: Create,
                entity_type: EntityType::CustodianPair as u32,
                entity_id: 0,
                version: 1,
                source_id: 0,
            },
            body: MutationBody {
                payload: Some(vec![]),
            },
        }
    }

    fn pairs(count: usize) -> ProposedWrite {
        ProposedWrite {
            signing_context_hint: None,
            header: crate::protocols::ProposalHeader {
                operation_id: client::ENTITY_WRITES,
                author_kind: block::AuthorKind::User,
                author: 7,
                session: None,
                author_time: 1,
                nonce: crate::protocols::ProposedWrite::fresh_nonce(),
            },
            mutations: vec![pair(); count],
            signature: None,
        }
    }

    #[test]
    fn a_proposal_carries_the_signed_operation_in_its_header() {
        use crate::{Record, protocols::ProposalHeader};
        let mut write = pairs(1);
        write.header = ProposalHeader {
            operation_id: client::ENTITY_WRITES,
            author_kind: block::AuthorKind::Agent,
            author: 7,
            session: None,
            author_time: -1,
            nonce: [1, 2, 3, 4, 5, 6, 7, 8],
        };
        // The header in Appendix D, followed by the mutations field.
        let bytes = write.encoded();
        assert!(bytes.starts_with(&[
            0x0a, 0x14, 0x08, 9, 0x10, 7, 0x20, 1, 0x28, 0x9c, 0x80, 4, 0x32, 8, 1, 2, 3, 4, 5, 6,
            7, 8, 0x12,
        ]));
        let decoded = ProposedWrite::decode(&bytes).unwrap();
        assert_eq!(decoded, write);
        let event = decoded.signing_event(None).unwrap();
        assert_eq!(
            crate::block_codec::encoded_header(&event.header),
            &bytes[2..22]
        );

        // Even an all-zero hint is present on the wire and has no effect
        // on the header or mutations used to reconstruct the signed write.
        write.signing_context_hint = Some([0; 32]);
        let decoded = ProposedWrite::decode(&write.encoded()).unwrap();
        assert_eq!(decoded.signing_context_hint, Some([0; 32]));
        assert_eq!(decoded.signing_event(None).unwrap(), event);

        // A zero nonce is the array default on the wire. It is still
        // present on the stored event and in the author's signing input.
        write.header.nonce = [0; 8];
        let decoded = ProposedWrite::decode(&write.encoded()).unwrap();
        assert_eq!(
            decoded.signing_event(None).unwrap().header.nonce,
            Some([0; 8])
        );
    }
}

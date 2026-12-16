//! Canonical commitments shared by the durable log and the redacted member feed.
use crate::{
    Record,
    block::{Block, Mutation, MutationBody, StreamHead},
    block_codec::{self, CORE_FIELD},
    entities::core::*,
    operations::EntityType as T,
    wire::{CoreEvent, CoreMutation, CoreStreamFrame},
};
use sha2::{Digest, Sha256};

fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// The first digest always commits to the exact withheld bytes. Custody
/// also needs evidence that survives a keeper re-seal or root rotation.
fn split(m: &Mutation) -> Option<(Vec<u8>, Vec<[u8; 32]>)> {
    let bytes = m.body.payload.as_deref()?;
    let ty = m.header.entity_type;
    let (hidden, visible) = crate::partitions::split(ty, bytes).ok()?;
    let mut parts = vec![];
    if crate::partitions::is_split(ty) {
        parts.push(digest(hidden));
    }
    if ty == T::Secret as u32 {
        if let Some(SecretSealed::CustodialSealed(c)) = Secret::decode(bytes).ok()?.redacted.sealed
        {
            parts.extend(crate::signing::part_hashes(
                c.key_id,
                &c.encrypted_value.0,
                c.wrap_hash,
            ));
        }
    } else if ty == T::CustodialKeyRecovery as u32 {
        match CustodialKeyRecovery::decode(bytes).ok()?.redacted.material {
            crate::partitions::redacted::CustodialKeyRecoveryMaterial::Standard(v) => {
                parts.push(digest(&v.wrapped_private_key.encoded()))
            }
            crate::partitions::redacted::CustodialKeyRecoveryMaterial::Threshold(v) => {
                parts.push(digest(&v.wrapped_custodian_share.encoded()));
                parts.push(digest(&v.wrapped_primary_share.encoded()));
            }
        }
    }
    Some((visible.to_vec(), parts))
}

pub(crate) fn commitment(body: &MutationBody, parts: &[[u8; 32]]) -> [u8; 32] {
    let body_hash = digest(&block_codec::encoded_mutation_body(body));
    if parts.is_empty() {
        return body_hash;
    }
    let mut h = Sha256::new();
    h.update(b"OpenDeploy/parts/v2");
    h.update(body_hash);
    for part in parts {
        h.update(part)
    }
    h.finalize().into()
}

/// The three supplemental records used for local projection have a single
/// private partition. Recompute both halves from the supplied full bytes.
pub fn projection_hash(ty: u32, bytes: &[u8]) -> Option<[u8; 32]> {
    if ![T::Node as u32, T::NodeProfile as u32, T::Deployment as u32].contains(&ty) {
        return None;
    }
    let (private, public) = crate::partitions::split(ty, bytes).ok()?;
    Some(commitment(
        &MutationBody {
            payload: Some(public.to_vec()),
        },
        &[digest(private)],
    ))
}

pub(crate) fn body_hash(m: &Mutation) -> [u8; 32] {
    match split(m) {
        Some((public, parts)) => commitment(
            &MutationBody {
                payload: Some(public),
            },
            &parts,
        ),
        None => commitment(&m.body, &[]),
    }
}
impl CoreMutation {
    pub(crate) fn from_full(m: &Mutation) -> Self {
        let (payload, parts) = match split(m) {
            Some((v, p)) => (Some(v), p),
            // Never disclose a body the partition codec cannot interpret.
            None => (None, vec![]),
        };
        let body_hash = match &payload {
            Some(bytes) if !parts.is_empty() => commitment(
                &MutationBody {
                    payload: Some(bytes.clone()),
                },
                &parts,
            ),
            _ => commitment(&m.body, &[]),
        };
        Self {
            header: m.header.clone(),
            body_hash,
            payload,
            parts,
        }
    }
    pub fn check_body_hash(&self) -> bool {
        self.body_hash
            == commitment(
                &MutationBody {
                    payload: self.payload.clone(),
                },
                &self.parts,
            )
    }

    pub fn mutation_hash(&self) -> [u8; 32] {
        let hash = if self.payload.is_some() {
            commitment(
                &MutationBody {
                    payload: self.payload.clone(),
                },
                &self.parts,
            )
        } else {
            self.body_hash
        };
        block_codec::committed_mutation(&self.header, hash)
    }
}

pub fn head_digest(head: &StreamHead) -> [u8; 32] {
    digest(&head.encoded())
}

/// Signable seal preimage digest. Tenant and epoch prevent cross-cluster reuse.
pub fn seal_digest(
    tenant: &[u8; 32],
    epoch: u64,
    seq: u64,
    core: &StreamHead,
    reported_hash: &[u8; 32],
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(tenant);
    h.update(epoch.to_be_bytes());
    h.update(seq.to_be_bytes());
    h.update(head_digest(core));
    h.update(reported_hash);
    h.finalize().into()
}

impl CoreEvent {
    pub fn from_full(event: &crate::block::WriteEvent) -> Self {
        let mutations = event
            .mutations
            .iter()
            .map(CoreMutation::from_full)
            .collect();
        Self {
            header: event.header.clone(),
            mutations,
            signature: event.signature.as_ref().map(|s| s.0.clone()),
        }
    }
}

impl CoreStreamFrame {
    pub fn from_block(b: &Block) -> Self {
        let events = b
            .core
            .iter()
            .flat_map(|stream| &stream.events)
            .map(CoreEvent::from_full)
            .collect();
        Self {
            block_seq: b.block_seq.0,
            epoch: b.epoch,
            time: b.time,
            events,
            core_head: b.seal.core.clone(),
            reported_head_hash: head_digest(&b.seal.reported),
            signature: b.seal.signature.0.clone(),
        }
    }
    pub fn seal_digest(&self, tenant: &[u8; 32]) -> [u8; 32] {
        seal_digest(
            tenant,
            self.epoch,
            self.block_seq,
            &self.core_head,
            &self.reported_head_hash,
        )
    }
    pub fn stream_hash(&self, previous: &[u8; 32]) -> [u8; 32] {
        if self.events.is_empty() {
            return *previous;
        }
        block_codec::committed_stream(
            previous,
            CORE_FIELD,
            self.block_seq,
            self.time,
            self.events.iter().map(|e| {
                block_codec::committed_event(
                    &e.header,
                    e.mutations.iter().map(CoreMutation::mutation_hash),
                    e.signature.as_deref(),
                )
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::*;
    use crate::operations::Mutation as Change;

    #[test]
    fn committed_and_projected_streams_agree_without_credentials_or_ciphertexts() {
        let tenant = [7; 32];
        let secret = Secret::from(crate::entities::core::LogicalSecret {
            id: 9,
            key: FileName("sample".into()),
            space_id: Some(SpaceNumber(3)),
            directory_id: None,
            value: None,
            sealed: Some(SecretSealed::CustodialSealed(CustodialSealed {
                key_id: 3,
                encrypted_value: NonEmptyBytes(vec![15; 72]),
                wrap_hash: [11; 32],
                sealed_dek_wrap: KeeperSeal {
                    keeper_key_version: PositiveU32(1),
                    nonce: NonEmptyBytes(vec![5; 24]),
                    ciphertext: NonEmptyBytes(vec![13; 80]),
                },
            })),
        });
        let session = crate::entities::reported::UserSession::from(
            crate::entities::reported::LogicalUserSession {
                id: 1,
                user_id: 2,
                session_id: NonEmptyString("login".into()),
                expires_at: 999,
                revoked_at: None,
                requesting_address: "private address".into(),
                user_agent: "private browser".into(),
                token_hash: Some(NonEmptyBytes(vec![17; 32])),
            },
        );
        let events = vec![WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::User,
                author: 2,
                session: Some(EventHeaderSession::UserSessionId(1)),
                author_time: 88,
                operation_id: crate::operation_id::client::SECRET_VALUE,
            },
            mutations: vec![
                Change::Create(secret.into()).into(),
                Change::Create(session.into()).into(),
            ],
            signature: None,
        }];
        let before = [3; 32];
        let core = StreamHead {
            write_seq: 3,
            hash: block_codec::stream_hash(&before, CORE_FIELD, 4, 90, &events),
            state_root: [8; 32],
        };
        let reported = StreamHead {
            write_seq: 1,
            hash: [1; 32],
            state_root: [2; 32],
        };
        let mut block = Block {
            block_seq: PositiveU64(4),
            epoch: 2,
            time: 90,
            core: Some(StreamBlock { events }),
            reported: None,
            seal: BlockSeal {
                core: core.clone(),
                reported: reported.clone(),
                signature: NonEmptyBytes(vec![0]),
            },
        };
        let mut bytes = Vec::new();
        block_codec::encode_block(&block, &mut bytes);
        let full = block_codec::decode_block(&bytes).unwrap();
        let wire = CoreStreamFrame::from_block(&full).encoded();
        for private in [
            &[13; 32][..],
            &[15; 32],
            &[17; 32],
            b"private address",
            b"private browser",
        ] {
            assert!(!wire.windows(private.len()).any(|w| w == private));
        }
        let mut frame = CoreStreamFrame::decode(&wire).unwrap();
        assert_eq!(frame.stream_hash(&before), core.hash);
        assert_eq!(
            frame.seal_digest(&tenant),
            seal_digest(&tenant, 2, 4, &core, &head_digest(&reported))
        );
        assert_ne!(frame.seal_digest(&[0; 32]), frame.seal_digest(&tenant));
        assert_eq!(
            frame.events[0].mutations[0].parts[1..],
            [digest(&[3]), digest(&[15; 72]), [11; 32]]
        );
        frame.events[0].mutations[0].parts[0][0] ^= 1;
        assert_ne!(frame.stream_hash(&before), core.hash);
        block.core = None;
        let empty = CoreStreamFrame::from_block(&block);
        assert!(empty.events.is_empty());
        assert_eq!(empty.stream_hash(&core.hash), core.hash);
    }
}

#[cfg(test)]
mod custody_tests {
    use super::*;
    use crate::operations::Mutation as Change;

    #[test]
    fn inventory_is_committed_but_hidden_and_key_ids_are_public() {
        let inventory = KeyMaterialStatus {
            machine_slots: vec![1, 2],
            private_keys: vec![9],
            custodian_shares: vec![],
            primary_shares: vec![],
        };
        let node = Node::from(crate::entities::core::LogicalNode {
            signing_public_key: NonEmptyBytes(vec![1; 32]),
            id: 7,
            status: NodeLifecycleStatus::MemberActive,
            operator: NodeOperator {
                name: Label("worker".into()),
                worker: true,
                enrolled_time: Some(1),
            },
            reported: NodeReported {
                identifier: "member".into(),
                underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                    octets: [10, 0, 0, 1],
                }),
                wg_public_key: "public".into(),
                host_addresses: vec![],
                architecture: None,
                capacity: None,
                agent: None,
                key_material: Some(inventory.clone()),
            },
            invite: None,
            software: None,
            profile: None,
        });
        let event: Mutation = Change::Create(node.into()).into();
        let public = CoreMutation::from_full(&event);
        assert_eq!(public.body_hash, body_hash(&event));
        let peer = crate::partitions::unredacted::Node::decode(public.payload.as_deref().unwrap())
            .unwrap();
        assert_eq!(peer.reported.identifier, "member");
        let (hidden, _) =
            crate::partitions::split(T::Node as u32, event.body.payload.as_ref().unwrap()).unwrap();
        assert_eq!(public.parts, [digest(hidden)]);
        let key = CustodialKey {
            id: 9,
            space_id: Some(SpaceNumber(4)),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Established(Established {
                public_key: [7; 32],
            }),
        };
        let create: Mutation = Change::Create(key.clone().into()).into();
        assert_eq!(
            CoreMutation::from_full(&create).payload,
            Some(key.encoded())
        );
        let slot = SecretKeyslot::from(crate::entities::core::LogicalSecretKeyslot {
            id: 1,
            purpose: KeyPurpose::PrimaryMaster,
            key_version: PositiveU32(1),
            recipient: SecretKeyslotRecipient::Machine(Machine {
                node_id: 7,
                wrap: SymmetricWrap {
                    nonce: NonEmptyBytes(vec![7; 24]),
                    ciphertext: NonEmptyBytes(vec![9; 48]),
                },
            }),
        });
        let event: Mutation = Change::Create(slot.into()).into();
        let hidden = CoreMutation::from_full(&event);
        assert_eq!(hidden.parts.len(), 1);
        assert!(!hidden.payload.unwrap().windows(24).any(|w| w == [7; 24]));
        assert_eq!(hidden.body_hash, body_hash(&event));
    }
}

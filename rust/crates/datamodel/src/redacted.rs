//! Canonical commitments shared by the durable log and the redacted member feed.
use crate::{
    Record,
    block::{Block, Mutation, StreamHead},
    block_codec::{self, CORE_TAG},
    operations::EntityType as T,
    wire::{CoreEvent, CoreMutation, CoreStreamFrame},
};
use sha2::{Digest, Sha256};

fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// Build `unredacted` and `commitments` for replay. Only split records
/// have commitments. The redacted partition digest comes first, followed
/// by custody evidence that survives replacing a guard seal or root rotation.
fn split(m: &Mutation) -> Option<(&[u8], Vec<[u8; 32]>)> {
    let bytes = m.body.payload.as_deref()?;
    let ty = m.header.entity_type;
    let (hidden, visible) = crate::partitions::split(ty, bytes).ok()?;
    // split has validated both partitions, including the nested seals.
    let mut parts = vec![];
    if crate::partitions::is_split(ty) {
        parts.push(digest(hidden));
    }
    if ty == T::Secret as u32 {
        if let Some(c) = crate::views::redacted::SecretView::trusted_ref(hidden)
            .ok()?
            .sealed()
        {
            parts.extend(crate::signing::part_hashes(
                c.key_id(),
                c.encrypted_value(),
                c.wrap_hash(),
            ));
        }
    } else if ty == T::CustodialKeyRecovery as u32 {
        match crate::views::redacted::CustodialKeyRecoveryView::trusted_ref(hidden)
            .ok()?
            .material()
        {
            crate::views::redacted::CustodialKeyRecoveryMaterialView::Standard(v) => {
                parts.push(digest(v.wrapped_private_key().as_bytes()))
            }
            crate::views::redacted::CustodialKeyRecoveryMaterialView::Threshold(v) => {
                parts.push(digest(v.wrapped_custodian_share().as_bytes()));
                parts.push(digest(v.wrapped_leader_share().as_bytes()));
            }
        }
    }
    Some((visible, parts))
}

pub(crate) fn commitment(unredacted: Option<&[u8]>, parts: &[[u8; 32]]) -> [u8; 32] {
    // Hash the same payload@1 wrapper as the canonical encoder without
    // allocating a second copy of the visible entity.
    let mut body = Sha256::new();
    if let Some(bytes) = unredacted {
        let mut length = [0; 10];
        let n = codec::write_varint(&mut length, bytes.len() as u64);
        body.update([10]);
        body.update(&length[..n]);
        body.update(bytes);
    }
    let body_hash = body.finalize().into();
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

/// Recompute the body commitment from a complete projection record.
/// These three types commit to the redacted partition without custody digests.
pub fn projection_hash(ty: u32, bytes: &[u8]) -> Option<[u8; 32]> {
    if ![T::Node as u32, T::NodeProfile as u32, T::Deployment as u32].contains(&ty) {
        return None;
    }
    let (private, public) = crate::partitions::split(ty, bytes).ok()?;
    Some(commitment(Some(public), &[digest(private)]))
}

pub(crate) fn body_hash(m: &Mutation) -> [u8; 32] {
    match split(m) {
        Some((public, parts)) => commitment(Some(public), &parts),
        None => commitment(m.body.payload.as_deref(), &[]),
    }
}

impl CoreMutation {
    pub(crate) fn from_full(m: &Mutation) -> Self {
        let (payload, parts) = match split(m) {
            Some((v, p)) => (Some(v.to_vec()), p),
            // Never disclose a body the partition codec cannot interpret.
            None => (None, vec![]),
        };
        Self {
            header: m.header.clone(),
            unredacted: payload,
            commitments: parts,
        }
    }

    /// Derive the body commitment for replay or comparison with a full version.
    pub fn body_commitment(&self) -> [u8; 32] {
        commitment(self.unredacted.as_deref(), &self.commitments)
    }

    pub fn mutation_hash(&self) -> [u8; 32] {
        block_codec::committed_mutation(&self.header, self.body_commitment())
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
    write_seq: u64,
    core_hash: &[u8; 32],
    reported_hash: &[u8; 32],
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(tenant);
    h.update(epoch.to_be_bytes());
    h.update(seq.to_be_bytes());
    h.update(write_seq.to_be_bytes());
    h.update(core_hash);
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
            write_seq: 0,
            header: event.header.clone(),
            mutations,
            signature: event.signature.as_ref().map(|s| s.0.clone()),
        }
    }
}

impl CoreStreamFrame {
    pub fn events_from_writes(
        last_write_seq: u64,
        writes: &[crate::block::WriteEvent],
    ) -> Vec<CoreEvent> {
        block_codec::numbered(last_write_seq, writes)
            .filter(|(_, w)| w.touches_core())
            .map(|(write_seq, w)| CoreEvent {
                write_seq,
                ..CoreEvent::from_full(w)
            })
            .collect()
    }

    pub fn from_block(b: &Block) -> Self {
        let events = Self::events_from_writes(b.seal.write_seq, &b.writes);
        Self {
            write_seq: b.seal.write_seq,
            block_seq: b.block_seq.0,
            epoch: b.epoch,
            time: b.time,
            events,
            core_head: b.seal.core.clone(),
            reported_head_hash: head_digest(&b.seal.reported),
            signature: b.seal.signature.clone(),
        }
    }
    pub fn seal_digest(&self, tenant: &[u8; 32]) -> [u8; 32] {
        seal_digest(
            tenant,
            self.epoch,
            self.block_seq,
            self.write_seq,
            &head_digest(&self.core_head),
            &self.reported_head_hash,
        )
    }
    pub fn history_hash(&self, previous: &[u8; 32]) -> [u8; 32] {
        block_codec::committed_history(
            previous,
            CORE_TAG,
            self.block_seq,
            self.time,
            self.events.iter().map(|e| {
                (
                    e.write_seq,
                    block_codec::committed_event(
                        &e.header,
                        e.mutations.iter().map(CoreMutation::mutation_hash),
                        e.signature.as_deref(),
                    ),
                )
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::*;
    use crate::entities::core::*;
    use crate::operations::Mutation as Change;

    #[test]
    fn committed_and_projected_streams_agree_without_credentials_or_ciphertexts() {
        let tenant = [7; 32];
        let secret = Secret::from(crate::entities::core::LogicalSecret {
            id: 9,
            key: FileName("sample".into()),
            space_id: Some(SpaceNumber(3)),
            directory_id: None,
            sealed: Some(CustodialSealed {
                key_id: 3,
                encrypted_value: NonEmptyBytes(vec![15; 72]),
                wrap_hash: [11; 32],
                sealed_dek_wrap: GuardSeal {
                    guard_key_version: PositiveU32(1),
                    nonce: NonEmptyBytes(vec![5; 24]),
                    ciphertext: NonEmptyBytes(vec![13; 80]),
                },
            }),
        });
        let session = crate::entities::reported::UserSession::from(
            crate::entities::reported::LogicalUserSession {
                id: 1,
                user_id: 2,
                session_id: NonEmptyString("login".into()),
                lifetime: 999,
                status: crate::entities::reported::UserSessionStatus::Active,
                requesting_address: "private address".into(),
                user_agent: "private browser".into(),
                token_hash: Some(NonEmptyBytes(vec![17; 32])),
                user_key_id: None,
            },
        );
        let events = vec![WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::User,
                author: 2,
                session: Some(EventHeaderSession::UserSessionId(1)),
                author_time: 88,
                nonce: None,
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
            hash: block_codec::history_hash(&before, CORE_TAG, 4, 90, 8, &events),
            state_root: [8; 32],
        };
        let reported = StreamHead {
            hash: block_codec::history_hash(&before, block_codec::REPORTED_TAG, 4, 90, 8, &events),
            state_root: [2; 32],
        };
        let mut block = Block {
            block_seq: PositiveU64(4),
            epoch: 2,
            time: 90,
            writes: events,
            seal: BlockSeal {
                write_seq: 8,
                core: core.clone(),
                reported: reported.clone(),
                signature: vec![0],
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
        assert_eq!(frame.history_hash(&before), core.hash);
        assert_eq!(
            frame.seal_digest(&tenant),
            seal_digest(
                &tenant,
                2,
                4,
                8,
                &head_digest(&core),
                &head_digest(&reported)
            )
        );
        assert_ne!(frame.seal_digest(&[0; 32]), frame.seal_digest(&tenant));
        assert_eq!(
            frame.events[0].mutations[0].commitments[1..],
            [digest(&[3]), digest(&[15; 72]), [11; 32]]
        );
        frame.events[0].mutations[0].commitments[0][0] ^= 1;
        assert_ne!(frame.history_hash(&before), core.hash);
        assert_eq!(frame.events[0].write_seq, 8);
        assert_eq!(frame.events[0].mutations.len(), 2);
        // Changing the reported side of a mixed write changes both histories.
        block.writes[0].mutations[1].header.version += 1;
        for (field, original) in [(CORE_TAG, &core), (block_codec::REPORTED_TAG, &reported)] {
            assert_ne!(
                block_codec::history_hash(&before, field, 4, 90, 8, &block.writes),
                original.hash
            );
        }
        block.writes[0].mutations.remove(0);
        let empty = CoreStreamFrame::from_block(&block);
        assert!(empty.events.is_empty());
        assert_eq!(empty.history_hash(&core.hash), core.hash);
    }
}

#[cfg(test)]
mod custody_tests {
    use super::*;
    use crate::entities::core::*;
    use crate::operations::Mutation as Change;

    #[test]
    fn inventory_is_committed_but_hidden_and_key_ids_are_public() {
        let inventory = KeyMaterialStatus {
            guard_keys: vec![1, 2],
            private_keys: vec![9],
            custodian_shares: vec![],
            leader_shares: vec![],
        };
        let node = Node::from(crate::entities::core::LogicalNode {
            signing_key: NodeSigningKey::ed25519(&[1; 32]),
            enrollment_signature: None,
            id: 7,
            status: NodeLifecycleStatus::MemberActive,
            operator: NodeOperator {
                name: Label("worker".into()),
                enrolled_time: Some(1),
            },
            reported: NodeReported {
                tls_key_fingerprint: [9; 32],
                underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                    octets: [10, 0, 0, 1],
                }),
                wg_public_key: [7; 32],
                host_addresses: vec![],
                architecture: None,
                capacity: None,
                release: None,
                key_material: Some(inventory.clone()),
            },
            invite: None,
            release: None,
            profile: None,
            capabilities: NodeCapabilities {
                containers: Some(ContainerCapability { proxy: None }),
            },
            principal_id: None,
        });
        let event: Mutation = Change::Create(node.into()).into();
        let public = CoreMutation::from_full(&event);
        assert_eq!(public.body_commitment(), body_hash(&event));
        let peer =
            crate::partitions::unredacted::Node::decode(public.unredacted.as_deref().unwrap())
                .unwrap();
        assert_eq!(peer.reported.tls_key_fingerprint, [9; 32]);
        let (hidden, _) =
            crate::partitions::split(T::Node as u32, event.body.payload.as_ref().unwrap()).unwrap();
        assert_eq!(public.commitments, [digest(hidden)]);
        let key = CustodialKey {
            id: 9,
            scope: crate::custody::Scope::Space(SpaceNumber(4)).into(),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Established(Established {
                public_key: [7; 32],
            }),
        };
        let create: Mutation = Change::Create(key.clone().into()).into();
        assert_eq!(
            CoreMutation::from_full(&create).unredacted,
            Some(key.encoded())
        );
        let copy = GuardKeyRecovery::from(crate::entities::core::LogicalGuardKeyRecovery {
            id: 1,
            guard_key_id: 1,
            recipient: WrappingKeyRef {
                recipient_id: 2,
                version: crate::control::EntityVersion(1),
            },
            wrap: SealedCopy {
                encapsulation: NonEmptyBytes(vec![5; 1120]),
                nonce: NonEmptyBytes(vec![7; 24]),
                ciphertext: NonEmptyBytes(vec![9; 48]),
            },
        });
        let event: Mutation = Change::Create(copy.into()).into();
        let hidden = CoreMutation::from_full(&event);
        assert_eq!(hidden.commitments.len(), 1);
        assert!(
            !hidden
                .unredacted
                .as_ref()
                .unwrap()
                .windows(24)
                .any(|w| w == [7; 24])
        );
        assert_eq!(hidden.body_commitment(), body_hash(&event));
    }
}

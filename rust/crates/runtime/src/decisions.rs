//! The control sequence as the leader serves it. Only the engine thread
//! reads and extends this value.
use blocklog::{Reader, TenantId};
use control::Verified;
use datamodel::{
    Record,
    block::Block,
    control::{BlockReference, EntityVersion},
    wire::{CheckpointPin, ControlSequence},
};
use engine::{Engine, Result};

#[derive(Debug, PartialEq, Eq)]
struct Decided {
    /// The block that holds the decision.
    block: BlockReference,
    /// The control head after the decision.
    head: [u8; 32],
}

/// One entry for each `control_seq`, from 1.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Decisions {
    decided: Vec<Decided>,
}

impl Decisions {
    pub(crate) fn load(engine: &Engine, reader: &Reader, tenant: TenantId) -> Result<Self> {
        let mut decided = Vec::new();
        let mut position: Option<Verified> = None;
        for (control_seq, write) in (1..).zip(engine.control_sequence(0)?) {
            let next = match &position {
                None => control::genesis(&write.changes, &write.signatures)?,
                Some(previous) => control::accept(
                    previous,
                    control_seq,
                    &write.changes,
                    &write.signatures,
                    engine::control::verify_signing_key,
                )?,
            };
            let record = reader.get(tenant, engine.control_block(control_seq)?)?;
            let block = Block::decode(record.payload())?;
            decided.push(Decided {
                block: engine::control::reference(block.block_seq.0, &block.seal),
                head: next.control_head,
            });
            position = Some(next);
        }
        Ok(Self { decided })
    }

    /// After the publication of a block that opens with System.ApplyControl.
    pub(crate) fn push(&mut self, engine: &Engine) {
        let position = engine.control().expect("a decision was published");
        assert_eq!(position.control_seq as usize, self.decided.len() + 1);
        self.decided.push(Decided {
            block: engine.block_reference().expect("a decision was published"),
            head: position.control_head,
        });
    }

    pub(crate) fn sequence(
        &self,
        engine: &Engine,
        pin: Option<&CheckpointPin>,
    ) -> Result<ControlSequence> {
        if let Some(pin) = pin
            && let Some(at) = pin.control_seq.0.checked_sub(1)
            && let Some(decided) = self.decided.get(at as usize)
        {
            let checkpoint = engine.control_checkpoint(pin.control_seq.0, decided.block.clone())?;
            if control::checkpoint_digest(&checkpoint) == pin.digest {
                return Ok(ControlSequence {
                    checkpoint: Some(checkpoint),
                    first: EntityVersion(pin.control_seq.0 + 1),
                    writes: engine.control_sequence(pin.control_seq.0)?,
                });
            }
        }
        Ok(ControlSequence {
            checkpoint: None,
            first: EntityVersion(1),
            writes: engine.control_sequence(0)?,
        })
    }

    /// The last decision alone, for the delta of its block.
    pub(crate) fn delta(&self, engine: &Engine) -> Result<ControlSequence> {
        let last = self.decided.len() as u32;
        Ok(ControlSequence {
            checkpoint: None,
            first: EntityVersion(last),
            writes: engine.control_sequence(last - 1)?,
        })
    }

    /// The control head in effect at a block.
    pub(crate) fn head_at(&self, block_seq: u64) -> Option<&[u8; 32]> {
        let decided = self
            .decided
            .partition_point(|d| d.block.block_seq <= block_seq);
        self.decided[..decided].last().map(|d| &d.head)
    }

    /// The checkpoint of the last decision as a participant pins it.
    pub(crate) fn pin(&self, engine: &Engine) -> CheckpointPin {
        let position = engine.control().expect("a founded cluster");
        let last = self.decided.last().expect("a founded cluster");
        let checkpoint = control::checkpoint(position, last.block.clone());
        CheckpointPin {
            control_seq: checkpoint.control_seq,
            digest: control::checkpoint_digest(&checkpoint),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::{
        control::{
            ControlPrincipal, ControlSignature, SignatureRole, SignatureScheme, SigningKey,
            VerificationLevel, VerificationPolicy, WrappingKey, WrappingRecipient, WrappingScheme,
            WriteTrust,
        },
        entities::core::*,
    };
    use engine::{Committer, control::ControlInput};
    use ring::signature::{Ed25519KeyPair, KeyPair};

    struct Cluster {
        _dir: tempfile::TempDir,
        id: TenantId,
        reader: Reader,
        writer: Committer<()>,
        root: Ed25519KeyPair,
        leader: Ed25519KeyPair,
    }

    fn pair(seed: u8) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
    }

    fn key(pair: &Ed25519KeyPair) -> SigningKey {
        SigningKey {
            scheme: SignatureScheme::Ed25519,
            public_key: pair.public_key().as_ref().to_vec(),
        }
    }

    fn policy(worker_minimum: VerificationLevel) -> VerificationPolicy {
        VerificationPolicy {
            write_trust: WriteTrust::VerifiedWrites,
            worker_minimum,
            custodian_minimum: VerificationLevel::Entities,
        }
    }

    fn node(key: &Ed25519KeyPair) -> Node {
        Node::from(LogicalNode {
            signing_key: NodeSigningKey::ed25519(key.public_key().as_ref()),
            enrollment_signature: None,
            id: 1,
            status: NodeLifecycleStatus::MemberActive,
            principal_id: None,
            operator: NodeOperator {
                name: Label("primary".into()),
                enrolled_time: Some(0),
            },
            reported: NodeReported {
                key_material: None,
                tls_key_fingerprint: [1; 32],
                underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                    octets: [127, 0, 0, 1],
                }),
                wg_public_key: [7; 32],
                host_addresses: vec![],
                architecture: None,
                capacity: None,
                release: None,
            },
            invite: None,
            release: None,
            profile: None,
            capabilities: NodeCapabilities { containers: None },
        })
    }

    impl Cluster {
        /// Block 1 holds the founding decision and the node of the leader.
        fn found() -> (Self, ControlWrite) {
            let (root, leader) = (pair(200), pair(1));
            let recipient = |id, scheme, public_key| WrappingRecipient {
                id,
                wrapping_key: WrappingKey { scheme, public_key },
            };
            let founding = control::Founding {
                bundle: RootBundle {
                    signers: vec![ControlPrincipal {
                        id: 1,
                        signing_key: key(&root),
                    }],
                    threshold: 1,
                    custody: recipient(1, WrappingScheme::HpkeX25519, vec![7; 32]),
                    guard: recipient(2, WrappingScheme::MlKem768X25519, vec![8; 1216]),
                },
                leader: key(&leader),
                standbys: vec![],
                leader_entitlement: None,
                verification: policy(VerificationLevel::Projection),
                cluster_ca_fingerprint: [9; 32],
                nonce: [3; 32],
            };
            let write = ControlWrite {
                changes: founding.changes(),
                signatures: vec![],
            };
            let id = control::genesis(&write.changes, &[]).unwrap().cluster_id;
            let dir = tempfile::tempdir().unwrap();
            let (log, _) = blocklog::Log::open(dir.path(), 1 << 20)
                .unwrap()
                .start(1 << 16)
                .unwrap();
            let page = matstate::PageSize::new(16384).unwrap();
            let engine = Engine::create(dir.path().join("state.mat"), page).unwrap();
            let mut cluster = Self {
                reader: log.reader.clone(),
                writer: Committer::new(log),
                _dir: dir,
                id,
                root,
                leader,
            };
            cluster
                .writer
                .attach(id, engine, |_, _| unreachable!())
                .unwrap();
            let input = ControlInput {
                nodes: vec![node(&cluster.leader)],
                leader: None,
                seal: None,
            };
            let founding = write.clone();
            cluster.turn(|engine| {
                engine.start_primary(1, 1, 0)?;
                engine.apply_control(0, 1, founding, input)
            });
            (cluster, write)
        }

        fn engine(&self) -> &Engine {
            self.writer.ready(&self.id).unwrap()
        }

        fn turn(&mut self, work: impl FnOnce(&mut Engine) -> Result<()>) {
            let (id, leader) = (self.id, &self.leader);
            let sign = |p: &engine::Proposal| {
                let signature = leader.sign(&p.seal_digest(&id));
                Ok(NonEmptyBytes(signature.as_ref().to_vec()))
            };
            self.writer.run(id, work, sign).unwrap();
            self.writer.wait().unwrap().unwrap();
        }

        /// One decision of the root in a block of its own.
        fn decide(&mut self, now: i64, worker_minimum: VerificationLevel) -> ControlWrite {
            let position = self.engine().control().unwrap().clone();
            let mut decision = control::Decision::new(&position.state);
            decision.set_verification_policy(policy(worker_minimum));
            let changes = decision.finish();
            let head = control::prepare(&position, &changes).unwrap().control_head;
            let write = ControlWrite {
                changes,
                signatures: vec![ControlSignature {
                    principal_id: 1,
                    role: SignatureRole::Root,
                    signature: self.root.sign(&head).as_ref().try_into().unwrap(),
                }],
            };
            let (control_seq, applied) = (position.control_seq + 1, write.clone());
            let input = ControlInput {
                nodes: vec![],
                leader: None,
                seal: None,
            };
            self.turn(|engine| engine.apply_control(now, control_seq, applied, input));
            write
        }
    }

    #[test]
    fn a_matching_pin_starts_the_sequence_after_its_checkpoint() {
        let (mut cluster, _) = Cluster::found();
        let mut decisions = Decisions::load(cluster.engine(), &cluster.reader, cluster.id).unwrap();
        let founded = cluster.engine().control().unwrap().clone();
        cluster.decide(1, VerificationLevel::Redacted);
        decisions.push(cluster.engine());
        let pinned = cluster.engine().control().unwrap().clone();
        let block = cluster.engine().block_reference().unwrap();
        let third = cluster.decide(2, VerificationLevel::Entities);
        decisions.push(cluster.engine());
        let engine = cluster.engine();
        let head = engine.control().unwrap();

        let checkpoint = control::checkpoint(&pinned, block);
        let pin = CheckpointPin {
            control_seq: EntityVersion(2),
            digest: control::checkpoint_digest(&checkpoint),
        };
        let sequence = decisions.sequence(engine, Some(&pin)).unwrap();
        assert_eq!(sequence.checkpoint.as_ref(), Some(&checkpoint));
        assert_eq!(sequence.first, EntityVersion(3));
        assert_eq!(sequence.writes, [third.clone()]);
        let resumed = control::resume(checkpoint, &pin.digest).unwrap();
        let accepted = control::accept(
            &resumed,
            3,
            &third.changes,
            &third.signatures,
            engine::control::verify_signing_key,
        )
        .unwrap();
        assert_eq!(&accepted, head);

        assert_eq!(decisions.head_at(0), None);
        assert_eq!(decisions.head_at(1), Some(&founded.control_head));
        assert_eq!(decisions.head_at(2), Some(&pinned.control_head));
        assert_eq!(decisions.head_at(9), Some(&head.control_head));
        let delta = decisions.delta(engine).unwrap();
        assert_eq!(delta.checkpoint, None);
        assert_eq!(delta.first, EntityVersion(3));
        assert_eq!(delta.writes, [third]);
        let last = decisions.pin(engine);
        assert_eq!(last.control_seq, EntityVersion(3));
        let latest = decisions.sequence(engine, Some(&last)).unwrap();
        assert!(latest.checkpoint.is_some() && latest.writes.is_empty());
        let loaded = Decisions::load(engine, &cluster.reader, cluster.id).unwrap();
        assert_eq!(loaded, decisions);
    }

    #[test]
    fn a_pin_of_another_digest_is_answered_from_genesis() {
        let (mut cluster, first) = Cluster::found();
        let second = cluster.decide(1, VerificationLevel::Redacted);
        let engine = cluster.engine();
        let decisions = Decisions::load(engine, &cluster.reader, cluster.id).unwrap();
        let whole = ControlSequence {
            checkpoint: None,
            first: EntityVersion(1),
            writes: vec![first, second],
        };
        assert_eq!(decisions.sequence(engine, None).unwrap(), whole);
        let digest = decisions.pin(engine).digest;
        for (control_seq, digest) in [(2, [9; 32]), (1, digest), (0, digest), (3, digest)] {
            let pin = CheckpointPin {
                control_seq: EntityVersion(control_seq),
                digest,
            };
            assert_eq!(decisions.sequence(engine, Some(&pin)).unwrap(), whole);
        }
    }
}

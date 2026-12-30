//! Decisions as a redacted verifier sees them: the effects that the write
//! of a decision holds, the head that a root write names and what is left
//! to a principal that a decision deleted.
use super::*;
use datamodel::{
    block::Mutation as Stored,
    control::{
        AllSpaces, CustodyEntitlementSelectors, ExactScope, RootSigning,
        SignatureRole::{self, IncomingRoot, Root},
    },
    operation_id::cluster::REWRAP_CUSTODY,
    protocols::{KeyRequest, KeyRequestMaterial},
};

/// A leader on node 1 with its log, and two redacted verifiers of its
/// history: one that pins the cluster and authenticates every write, one
/// with no policy.
struct Led {
    _file: File,
    engine: Engine,
    log: SignedLog,
    pinned: CoreVerifier,
    unpinned: CoreVerifier,
}

impl Led {
    /// Block 1 holds the founding decision with its nodes, the first guard
    /// version, the settings and the defaults.
    fn found(name: &str, founding: &Founding, standbys: Vec<Node>) -> Result<Self> {
        let tenant = genesis_state(founding).cluster_id;
        let (_file, mut engine) = found_with(name, founding, standbys)?;
        engine.bootstrap_access(23, cluster::first_guard(founding))?;
        engine.provision_settings(23, config())?;
        engine.provision_defaults(23)?;
        let mut led = Self {
            _file,
            engine,
            log: SignedLog(tenant, vec![]),
            pinned: CoreVerifier::authenticated(AuthorityPolicy {
                tenant,
                rp_id: "example.org".into(),
                origin: "https://example.org".into(),
            }),
            unpinned: CoreVerifier::default(),
        };
        led.commit()?;
        led.accept()?;
        Ok(led)
    }

    fn control(&self) -> Verified {
        self.engine.control().unwrap().clone()
    }

    fn commit(&mut self) -> Result<Block> {
        Ok(self.engine.commit(&mut self.log)?.expect("a pending write"))
    }

    /// Both verifiers apply the last block of the leader.
    fn accept(&mut self) -> Result<()> {
        let frame = CoreStreamFrame::from_block(self.log.1.last().unwrap());
        self.pinned.apply(&frame)?;
        self.unpinned.apply(&frame)
    }

    /// The leader applies and commits a decision with the given signatures.
    fn decide(
        &mut self,
        signatures: &[(&Signer, SignatureRole)],
        edit: impl FnOnce(&mut ::control::Decision<'_>),
        nodes: Vec<Node>,
    ) -> Result<Block> {
        let control = self.control();
        let mut write = ControlWrite {
            changes: cluster::changes(&self.engine, edit),
            signatures: vec![],
        };
        for (signer, role) in signatures {
            let signed = cluster::sign(&control, write.changes.clone(), &[signer], *role);
            write.signatures.extend(signed.signatures);
        }
        let input = ControlInput {
            nodes,
            leader: None,
        };
        self.engine
            .apply_control(24, control.control_seq + 1, write, input)?;
        self.commit()
    }

    /// Both verifiers refuse a frame in place of the last block, for the
    /// same reason.
    #[track_caller]
    fn refused(&mut self, frame: &CoreStreamFrame) -> Error {
        let pinned = self.pinned.apply(frame).expect_err("a pinned verifier");
        let unpinned = self
            .unpinned
            .apply(frame)
            .expect_err("an unpinned verifier");
        assert_eq!(format!("{pinned:?}"), format!("{unpinned:?}"));
        pinned
    }

    /// Both verifiers refuse the last block after a change.
    #[track_caller]
    fn alters(&mut self, edit: impl FnOnce(&mut Block)) -> Error {
        let frame = self.log.altered(edit);
        self.refused(&frame)
    }
}

fn wrap() -> SealedCopy {
    let bytes = || NonEmptyBytes(vec![5; 32]);
    SealedCopy {
        encapsulation: bytes(),
        nonce: bytes(),
        ciphertext: bytes(),
    }
}

fn ingress() -> CustodyEntitlementSelectors {
    CustodyEntitlementSelectors::ExactScope(ExactScope {
        scope: datamodel::custody::Scope::Ingress.into(),
    })
}

/// A proposal of the root that admits an administrator on a control head,
/// before any signer signs it.
fn admit_on(head: [u8; 32], control: &Verified, name: &str, seed: u8) -> ProposedWrite {
    let mut proposal = datamodel::authority::admin_proposal(
        control.control_seq.into(),
        24,
        ProposedWrite::fresh_nonce(),
        name.into(),
        vec![seed; 32],
        credential(0, 1, seed).material,
    );
    proposal.signing_context_hint = predecessor(&control.cluster_id, 0, head);
    proposal
}

fn proved(control: &Verified, proposal: ProposedWrite, signers: &[Signer]) -> WriteEvent {
    let mut write = WriteEvent {
        header: proposal.header.into(),
        signature: None,
        mutations: proposal.mutations,
    };
    write.signature = Some(root_proof(
        control,
        &write,
        proposal.signing_context_hint,
        signers,
    ));
    write
}

#[test]
fn stale_space_approval_preserves_all_three_sets_and_the_next_grant_id() -> Result<()> {
    let founding = founding(WriteTrust::VerifiedWrites, root_bundle());
    let mut l = Led::found("stale-b", &founding, vec![])?;
    let control = l.control();
    let root = admit_on(l.engine.authorisation_head(0).history, &control, "alice", 4);
    let signed = proved(&control, root, &[signer(1, ROOT_SEED)]);
    l.engine.admit_admin(24, submit(signed))?;
    l.commit()?;
    l.accept()?;
    let login = l.engine.key_record("alice", &pk(4))?;
    let caller = l
        .engine
        .issue_session(24, login.revision, "alice".into(), [7; 32], 1)?
        .caller;
    l.commit()?;
    l.accept()?;
    let policy = AuthorityPolicy {
        tenant: control.cluster_id,
        origin: String::new(),
        rp_id: String::new(),
    };
    let approve = |e: &Engine, scopes: &[u64], changes| {
        let mut write = event(ENTITY_WRITES, Kind::User, 1, changes);
        let heads = scopes
            .iter()
            .map(|&s| (s, e.authorisation_head(s).history))
            .collect();
        let context = datamodel::authorisation::predecessors(&policy.tenant, &heads);
        sign(&policy.tenant, &mut write, 1, &pair(4), context).unwrap();
        let mut op = submit(write);
        op.signing_context_hint = context;
        op
    };
    for (scope, changes) in [
        (1, vec![create(space(0, "prod")), create(recovery(0, 1))]),
        (2, vec![create(recovery(0, 2))]),
    ] {
        let write = approve(&l.engine, &[scope], changes);
        l.engine
            .credential_write(24, caller, &policy, None, write)?;
        l.commit()?;
        l.accept()?;
    }
    let mixed = |e: &Engine| {
        approve(
            e,
            &[0, 1, 2],
            vec![
                create(permissions::space_management_grant(1)),
                update(permissions::local_admin(1, 1, 1), 2),
                update(permissions::local_admin(2, 1, 2), 2),
            ],
        )
    };
    let stale = mixed(&l.engine);
    let intervening = approve(
        &l.engine,
        &[2],
        vec![create(SpaceServiceAccount {
            id: 0,
            space_id: SpaceNumber(2),
            name: Label("build".into()),
        })],
    );
    l.engine
        .credential_write(24, caller, &policy, None, intervening)?;
    l.commit()?;
    l.accept()?;
    let before = [0, 1, 2].map(|s| l.engine.authorisation_head(s));
    let mut fresh = mixed(&l.engine);
    // Neither removing the hint nor replacing it with the current digest
    // makes a signature over the earlier history valid.
    for hint in [None, fresh.signing_context_hint] {
        let mut retry = submit(stale.proposal());
        retry.signing_context_hint = hint;
        assert!(matches!(
            l.engine.credential_write(24, caller, &policy, None, retry),
            Err(Error::Denied)
        ));
    }
    assert!(matches!(
        l.engine.credential_write(24, caller, &policy, None, stale),
        Err(Error::Stale)
    ));
    assert!(!l.engine.has_pending_writes());
    assert_eq!([0, 1, 2].map(|s| l.engine.authorisation_head(s)), before);
    fresh.signing_context_hint = None;
    let ids = l
        .engine
        .credential_write(24, caller, &policy, None, fresh)?;
    assert_eq!(
        ids.iter()
            .map(|h| (h.entity_id, h.version))
            .collect::<Vec<_>>(),
        [(3, 1), (1, 2), (2, 2)]
    );
    l.commit()?;
    l.accept()?;
    for head in before {
        let current = l.engine.authorisation_head(head.scope);
        assert_eq!(current.seq, head.seq + 1);
        assert_eq!(current, l.pinned.authorisation_head(head.scope));
    }

    // Two changes to the same set in one block. A signer that observes
    // only the committed state cannot approve the second change.
    let account = |name: &str| {
        create(SpaceServiceAccount {
            id: 0,
            space_id: SpaceNumber(2),
            name: Label(name.into()),
        })
    };
    let first = approve(&l.engine, &[2], vec![account("first")]);
    let stale = approve(&l.engine, &[2], vec![account("second")]);
    l.engine
        .credential_write(24, caller, &policy, None, first)?;
    assert!(matches!(
        l.engine.credential_write(24, caller, &policy, None, stale),
        Err(Error::Stale)
    ));
    let mut second = event(ENTITY_WRITES, Kind::User, 1, vec![account("second")]);
    let previous = predecessor(
        &policy.tenant,
        2,
        l.engine.pending_authorisation_head(2).history,
    );
    sign(&policy.tenant, &mut second, 1, &pair(4), previous)?;
    l.engine
        .credential_write(24, caller, &policy, None, submit(second))?;
    let block = l.commit()?;
    assert_eq!(block.writes.len(), 2);
    l.accept()?;
    assert_eq!(
        l.engine.authorisation_head(2),
        l.pinned.authorisation_head(2)
    );
    Ok(())
}

#[test]
fn a_redacted_verifier_derives_the_effects_of_a_decision() -> Result<()> {
    use law::*;
    let founding = founding(WriteTrust::VerifiedWrites, root_bundle());
    let mut l = Led::found("decision-effects", &founding, vec![])?;
    let root = signer(1, ROOT_SEED);
    let reserved = || -> Stored {
        create(GuardKey {
            id: 2,
            version: PositiveU32(2),
            commitment: None,
        })
        .into()
    };

    // A standby joins on the node that the host supplies.
    let mut node = cluster::member_node(&pair(30), 30, false);
    let mut standby = 0;
    let block = l.decide(
        &[(&root, Root)],
        |d| {
            standby = d.create_participant(cluster::participant(30));
            d.create_standby(standby);
        },
        vec![node.clone()],
    )?;
    node.unredacted.id = 2;
    let admitted: Stored = create(node.clone()).into();
    assert_eq!(block.writes[0].mutations[1..], [admitted]);
    let mut unbound = node.clone();
    unbound.unredacted.id = 55;
    let changed = l.alters(|b| b.writes[0].mutations[1] = create(unbound).into());
    assert!(matches!(changed, Error::Law(&CONTROL_EFFECTS_COMPLETE)));
    let extra = l.alters(|b| b.writes[0].mutations.push(reserved()));
    assert!(matches!(extra, Error::Law(&CONTROL_EFFECTS_COMPLETE)));

    // The leader of the resulting state seals the block of a decision.
    let mut unsealed = CoreStreamFrame::from_block(&block);
    unsealed.signature.clear();
    l.refused(&unsealed);
    let mut other = CoreStreamFrame::from_block(&block);
    other.signature = pair(ROOT_SEED)
        .sign(&other.seal_digest(&l.log.0))
        .as_ref()
        .to_vec();
    l.refused(&other);
    // A block holds one decision, in its first write.
    let second = |op: u32| {
        move |b: &mut Block| {
            let mut again = b.writes[0].clone();
            again.header.operation_id = op;
            b.writes.push(again);
            b.seal.write_seq += 1;
        }
    };
    assert!(matches!(
        l.alters(second(crate::control::APPLY_CONTROL)),
        Error::Chain("control must follow its exact predecessor")
    ));
    assert!(matches!(
        l.alters(second(system::PREPARE_CUSTODY)),
        Error::Law(&BLOCK_BLOCK_APPLY_CONTROL)
    ));
    // After genesis the node bound to the resulting leader applies it.
    for (kind, author) in [(Kind::Root, 0), (Kind::Node, 2)] {
        let authored = l.alters(|b| {
            b.writes[0].header.author_kind = kind;
            b.writes[0].header.author = author;
        });
        assert!(matches!(
            authored,
            Error::Access(&CONTROL_WRITE_APPLY_CONTROL)
        ));
    }
    l.accept()?;

    // The node of a principal follows its new key and keeps its hidden part.
    let block = l.decide(
        &[(&root, Root)],
        |d| d.replace_principal_key(standby, cluster::signing_key(&pair(31))),
        vec![],
    )?;
    let old = node.clone();
    node.unredacted.signing_key = cluster::node_key(&pair(31));
    let rekeyed: Stored = update(node.clone(), 2).into();
    assert_eq!(block.writes[0].mutations[1..], [rekeyed]);
    let changed = l.alters(|b| b.writes[0].mutations[1] = update(old, 2).into());
    assert!(matches!(changed, Error::Law(&CONTROL_EFFECTS_COMPLETE)));
    let missing = l.alters(|b| {
        b.writes[0].mutations.pop();
    });
    assert!(matches!(missing, Error::Law(&CONTROL_EFFECTS_COMPLETE)));
    let mut hidden = CoreStreamFrame::from_block(&block);
    hidden.events[0].mutations[1].commitments[0][0] ^= 1;
    let hidden = l.log.resealed(hidden);
    assert!(matches!(
        l.refused(&hidden),
        Error::Law(&CONTROL_EFFECTS_REKEY_NODE)
    ));
    l.accept()?;

    // Reserve the next guard version before evicting the departing standby.
    let block = l.decide(
        &[(&root, Root)],
        |d| {
            d.delete_standby(standby);
            d.delete_principal(standby);
        },
        vec![],
    )?;
    let member = node.clone();
    node.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    let evicted: Stored = update(node, 3).into();
    assert_eq!(block.writes[0].mutations[1..], [reserved(), evicted]);
    let swapped = l.alters(|b| b.writes[0].mutations.swap(1, 2));
    assert!(matches!(swapped, Error::Law(&CONTROL_EFFECTS_COMPLETE)));
    let missing = l.alters(|b| {
        b.writes[0].mutations.pop();
    });
    assert!(matches!(missing, Error::Law(&CONTROL_EFFECTS_COMPLETE)));
    let changed = l.alters(|b| b.writes[0].mutations[2] = update(member, 3).into());
    assert!(matches!(changed, Error::Law(&CONTROL_EFFECTS_COMPLETE)));
    l.accept()?;
    for verifier in [&l.pinned, &l.unpinned] {
        let control = verifier.control().unwrap();
        assert_eq!(control.control_seq, 4);
        assert_eq!(control.control_head, l.control().control_head);
    }
    Ok(())
}

#[test]
fn a_redacted_verifier_keeps_a_node_with_the_principal_that_a_decision_keeps() -> Result<()> {
    let founding = founding(WriteTrust::VerifiedWrites, root_bundle());
    let mut l = Led::found("decision-bind-rekey", &founding, vec![])?;
    let root = signer(1, ROOT_SEED);
    let mut node = cluster::member_node(&pair(30), 30, false);
    let mut standby = 0;
    l.decide(
        &[(&root, Root)],
        |d| {
            standby = d.create_participant(cluster::participant(30));
            d.create_standby(standby);
        },
        vec![node.clone()],
    )?;
    l.accept()?;

    // The standby takes another key and a new principal takes the key that
    // its node has: the node follows the standby.
    let block = l.decide(
        &[(&root, Root)],
        |d| {
            d.replace_principal_key(standby, cluster::signing_key(&pair(31)));
            d.create_principal(cluster::signing_key(&pair(30)));
        },
        vec![],
    )?;
    node.unredacted.id = 2;
    node.unredacted.signing_key = cluster::node_key(&pair(31));
    let rekeyed: Stored = update(node, 2).into();
    assert_eq!(block.writes[0].mutations[1..], [rekeyed]);
    l.accept()?;
    for verifier in [&l.pinned, &l.unpinned] {
        assert_eq!(verifier.control().unwrap().control_seq, 3);
    }
    Ok(())
}

#[test]
fn a_root_write_names_the_current_head_and_orders_its_signers() -> Result<()> {
    let founding = founding(WriteTrust::TrustedLeader, threshold_bundle());
    let mut l = Led::found("root-head", &founding, vec![])?;
    let quorum = [signer(1, ROOT_SEED), signer(2, 11)];
    let old = l.control();
    l.decide(
        &[(&quorum[0], Root), (&quorum[1], Root)],
        |d| {
            d.create_principal(cluster::signing_key(&pair(30)));
        },
        vec![],
    )?;
    l.accept()?;
    let control = l.control();
    assert_eq!((old.control_seq, control.control_seq), (1, 2));

    let head = l.engine.authorisation_head(0).history;
    let mut admit_admin = |write: WriteEvent| {
        let result = l.engine.admit_admin(24, submit(write));
        assert!(result.is_ok() || !l.engine.has_pending_writes());
        result
    };
    for (signers, law) in refused_proofs() {
        let write = proved(&control, admit_on(head, &control, "charlie", 4), &signers);
        assert_refused(admit_admin(write), law);
    }
    // A write on the head before the decision is stale. One that names the
    // head in force holds the signatures over that head.
    assert!(matches!(
        admit_admin(proved(&old, admit_on(head, &old, "charlie", 4), &quorum)),
        Err(Error::Stale)
    ));
    assert!(matches!(
        admit_admin(proved(
            &old,
            admit_on(head, &control, "charlie", 4),
            &quorum
        )),
        Err(Error::Denied)
    ));
    admit_admin(proved(
        &control,
        admit_on(head, &control, "charlie", 4),
        &quorum,
    ))?;
    let block = l.commit()?;
    assert!(block.seal.signature.is_empty());

    // A replay checks the proof under TrustedLeader too: the full replay,
    // and the redacted verifier that knows its cluster.
    let (_file, mut replica) = fresh_engine("root-head-replay");
    for earlier in &l.log.1[..2] {
        replica.replay(earlier)?;
    }
    let forged = |control: &Verified, author: u32, signers: &[Signer]| {
        let mut forged = block.clone();
        let write = &mut forged.writes[0];
        write.header.author = author.into();
        write.signature = Some(root_proof(
            control,
            write,
            predecessor(&control.cluster_id, 0, head),
            signers,
        ));
        forged
    };
    assert_eq!(forged(&control, 2, &quorum), block);
    let mut replayed = |forged: Block| {
        let frame = l.log.altered(|b| *b = forged.clone());
        (replica.verify_next(&forged), l.pinned.apply(&frame))
    };
    for (signers, law) in refused_proofs() {
        let (full, redacted) = replayed(forged(&control, 2, &signers));
        assert_refused(full, law);
        assert_refused(redacted, law);
    }
    let (full, redacted) = replayed(forged(&old, 1, &quorum));
    assert!(matches!(full, Err(Error::Stale)));
    assert!(matches!(redacted, Err(Error::Stale)));
    let (full, redacted) = replayed(forged(&old, 2, &quorum));
    assert!(matches!(full, Err(Error::Denied)));
    assert!(matches!(redacted, Err(Error::Denied)));
    replica.replay(&block)?;
    l.accept()
}

#[test]
fn a_revoked_principal_cannot_act_on_an_old_head() -> Result<()> {
    // Principal 2 signs for the root and stands by on node 2.
    let bundle = cluster::bundle(&[&pair(ROOT_SEED), &pair(30)], 1);
    let mut founding = founding(WriteTrust::VerifiedWrites, bundle);
    founding.standbys = vec![datamodel::control::ParticipantKeys::member(
        cluster::signing_key(&pair(30)),
        [30; 32],
    )];
    let standby = cluster::member_node(&pair(30), 30, false);
    let mut l = Led::found("revoked-principal", &founding, vec![standby])?;
    let (root, revoked) = (signer(1, ROOT_SEED), [signer(2, 30)]);
    let old = l.control();
    let assignment = ::control::standby_assignment(&old.state, 2).unwrap();
    let assignment = assignment.value.id;
    let request = |control: &Verified| {
        let mut request = KeyRequest {
            control_head: control.control_head,
            principal_id: 2,
            material: KeyRequestMaterial::GuardKeyId(1),
            standby_assignment_id: Some(assignment),
            recipient: NonEmptyBytes(vec![7; 32]),
            signature: [0; 64],
        };
        let digest = request.digest(&control.cluster_id);
        request.signature = pair(30).sign(&digest).as_ref().try_into().unwrap();
        request
    };

    // While it holds its place it obtains key material and signs for the
    // root alone.
    let key = cluster::signing_key(&pair(30));
    for verifier in [&l.pinned, &l.unpinned] {
        let admitted = verifier.transfer_admission(&request(&old))?;
        assert_eq!(admitted, (old.cluster_id, key.clone()));
    }
    assert_eq!(l.engine.check_key_request(2, &request(&old))?, key);
    let first = proved(
        &old,
        admit_on(l.engine.authorisation_head(0).history, &old, "first", 4),
        &revoked,
    );
    l.engine.admit_admin(24, submit(first))?;
    l.commit()?;
    l.accept()?;

    l.decide(
        &[(&root, Root), (&root, IncomingRoot)],
        |d| {
            d.delete_standby(2);
            d.set_root_signing(RootSigning {
                signers: vec![1],
                threshold: 1,
            });
            d.delete_principal(2);
        },
        vec![],
    )?;
    l.accept()?;
    let control = l.control();
    assert!(::control::principal(&control.state, 2).is_none());

    // Its node is bound to no principal and is no member.
    let node = l.engine.latest::<Node>(2)?.unwrap().value.unwrap();
    assert_eq!(node.unredacted.status, NodeLifecycleStatus::MemberEvicted);
    // Its request on the head that appointed it is stale, and the head in
    // force gives it nothing.
    for verifier in [&l.pinned, &l.unpinned] {
        assert!(matches!(
            verifier.transfer_admission(&request(&old)),
            Err(Error::Stale)
        ));
        assert!(matches!(
            verifier.transfer_admission(&request(&control)),
            Err(Error::Denied)
        ));
        assert!(matches!(verifier.principal_key(2), Err(Error::Denied)));
    }
    assert!(matches!(
        l.engine.check_key_request(2, &request(&old)),
        Err(Error::Stale)
    ));
    assert!(matches!(
        l.engine.check_key_request(2, &request(&control)),
        Err(Error::Denied)
    ));
    // A root write that it signs is refused on either head.
    let stale = proved(
        &old,
        admit_on(l.engine.authorisation_head(0).history, &old, "second", 6),
        &revoked,
    );
    assert!(matches!(
        l.engine.admit_admin(24, submit(stale)),
        Err(Error::Stale)
    ));
    let unsigned = admit_on(
        l.engine.authorisation_head(0).history,
        &control,
        "second",
        6,
    );
    let outside = proved(&control, unsigned.clone(), &revoked);
    assert!(matches!(
        l.engine.admit_admin(24, submit(outside)),
        Err(Error::Denied)
    ));
    assert!(!l.engine.has_pending_writes());
    l.engine
        .admit_admin(24, submit(proved(&control, unsigned, &[root])))?;
    let block = l.commit()?;
    let (_file, mut replica) = fresh_engine("revoked-principal-replay");
    for earlier in &l.log.1[..3] {
        replica.replay(earlier)?;
    }
    let mut forged = block.clone();
    forged.writes[0].signature = Some(root_proof(
        &control,
        &forged.writes[0],
        scope_context(&replica, 0),
        &revoked,
    ));
    assert!(matches!(replica.verify_next(&forged), Err(Error::Denied)));
    let frame = l.log.altered(|b| *b = forged);
    assert!(matches!(l.pinned.apply(&frame), Err(Error::Denied)));
    replica.replay(&block)?;
    l.accept()
}

#[test]
fn a_decision_leaves_every_control_member_on_an_active_node() -> Result<()> {
    let mut c = start()?;
    let mut node = enrolled_worker(&mut c)?;
    node.unredacted.status = NodeLifecycleStatus::MemberDraining;
    c.push(&[c.signed(ENTITY_WRITES, vec![update(node.clone(), 3)], 5)])?;
    let key = node.unredacted.participant_keys().signing_key;
    let standby = c.decision(|d| {
        let principal = d.create_participant(datamodel::control::ParticipantKeys::member(
            key.clone(),
            node.unredacted.reported.tls_key_fingerprint,
        ));
        d.create_standby(principal);
    });
    assert!(matches!(
        c.push(&[c.applies(standby, vec![])]),
        Err(Error::Law(&law::NODE_CONTROL_MEMBER_ACTIVE))
    ));
    // A custodian is no control member.
    let custodian = c.decision(|d| {
        let principal = d.create_principal(key);
        let all = CustodyEntitlementSelectors::AllSpaces(AllSpaces {});
        d.create_entitlement(principal, vec![all]);
    });
    c.push(&[c.applies(custodian, vec![])])
}

#[test]
fn a_redacted_verifier_holds_the_laws_of_a_guard_recovery_copy() -> Result<()> {
    let mut c = start()?;
    let copy = |id, recipient: &WrappingKeyRef| {
        let copy = GuardKeyRecovery::from(LogicalGuardKeyRecovery {
            id,
            guard_key_id: 1,
            recipient: recipient.clone(),
            wrap: wrap(),
        });
        event(
            system::REWRAP_GUARD_KEY,
            Kind::ControlPrincipal,
            2,
            vec![create(copy)],
        )
    };
    let retire = |c: &Chain, id| {
        let copy = Delete {
            entity_type: EntityType::GuardKeyRecovery,
            id,
            version: 2,
        };
        c.root(RETIRE_RECOVERY_COPIES, vec![copy])
    };
    let breaks = |c: &mut Chain, write: WriteEvent, law: &'static Law| {
        assert!(matches!(c.push(&[write]), Err(Error::Law(broken)) if broken == law));
    };
    let custody = WrappingKeyRef::from(::control::custody_recipient(&c.control.state));
    let first = WrappingKeyRef::from(::control::guard_recipient(&c.control.state));
    // A version has one copy for a version of a recipient, and keeps the
    // copy for the current guard recipient.
    breaks(
        &mut c,
        copy(2, &first),
        &law::GUARD_KEY_RECOVERY_ONE_PER_KEY,
    );
    let only = retire(&c, 1);
    breaks(
        &mut c,
        only,
        &law::GUARD_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
    );

    // The root gives the guard recipient another key.
    let mut key = ::control::guard_recipient(&c.control.state)
        .value
        .wrapping_key
        .clone();
    key.public_key[0] ^= 1;
    let replace = c.decision(|d| d.replace_recipient_key(first.recipient_id, key));
    c.push(&[c.applies(replace, vec![])])?;
    let second = WrappingKeyRef::from(::control::guard_recipient(&c.control.state));
    assert_eq!(second.version.0, first.version.0 + 1);
    // The earlier copy stays until the current recipient holds one, and a
    // new copy names the current guard recipient.
    let early = retire(&c, 1);
    breaks(
        &mut c,
        early,
        &law::GUARD_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
    );
    breaks(
        &mut c,
        copy(2, &custody),
        &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
    );
    c.push(&[copy(2, &second)])?;
    let current = retire(&c, 2);
    breaks(
        &mut c,
        current,
        &law::GUARD_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
    );
    // The root retires a copy, not the leader.
    let mut leader = retire(&c, 1);
    leader.header.author_kind = Kind::Node;
    leader.header.author = 1;
    assert!(c.push(&[leader]).is_err());
    let retired = retire(&c, 1);
    c.push(&[retired])
}

#[test]
fn a_redacted_verifier_checks_the_holder_of_a_rewrapped_copy() -> Result<()> {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let mut settings = config();
        settings.unredacted.custody_suite = suite;
        let mut c = start_configured(Some(settings), WriteTrust::VerifiedWrites)?;
        let node = enrolled_worker(&mut c)?;
        let custodian = node.unredacted.participant_keys().signing_key;
        let entitle = c.decision(|d| {
            let principal = d.create_principal(custodian);
            d.create_entitlement(principal, vec![ingress()]);
        });
        c.push(&[c.applies(entitle, vec![])])?;
        let first = custodial::key(1, None, 1);
        let held = ::control::entitlement(&c.control.state, 3)
            .unwrap()
            .value
            .id;
        let holder = datamodel::custody::Holder::Entitlement(held);
        let [contribution, establish] = c.mint(suite, first.clone(), holder, (2, 7), 1);
        c.push(&[
            event(
                system::PREPARE_CUSTODY,
                Kind::ControlPrincipal,
                2,
                vec![create(first)],
            ),
            contribution,
            establish,
        ])?;
        // The mint holds the copy for the recipient of its time. The root
        // gives the custody recipient another key.
        let recipient = ::control::custody_recipient(&c.control.state).value.clone();
        let mut key = recipient.wrapping_key;
        key.public_key[0] ^= 1;
        let replace = c.decision(|d| d.replace_recipient_key(recipient.id, key));
        c.push(&[c.applies(replace, vec![])])?;
        let material = match suite {
            CustodySuite::Standard => CustodialKeyRecoveryMaterial::Standard(Standard {
                wrapped_private_key: wrap(),
            }),
            CustodySuite::Tdh2a => CustodialKeyRecoveryMaterial::Threshold(Threshold {
                custodian_point: [1; 32],
                leader_point: [2; 32],
                wrapped_custodian_share: wrap(),
                wrapped_leader_share: wrap(),
            }),
        };
        let copy = CustodialKeyRecovery::from(LogicalCustodialKeyRecovery {
            id: 2,
            key_id: 1,
            recipient: ::control::custody_recipient(&c.control.state).into(),
            material,
        });
        let tenant = c.tenant;
        let rewrap = |author: u64, seed: Option<u8>| {
            let mut e = event(
                REWRAP_CUSTODY,
                Kind::ControlPrincipal,
                author,
                vec![create(copy.clone())],
            );
            e.header.nonce = Some(ProposedWrite::fresh_nonce());
            if let Some(seed) = seed {
                sign(&tenant, &mut e, author, &pair(seed), None).unwrap();
            }
            e
        };
        // The node of a principal whose entitlement covers the scope
        // authors the copy and signs it with its key.
        assert!(matches!(c.push(&[rewrap(2, Some(2))]), Err(Error::Denied)));
        assert!(matches!(c.push(&[rewrap(3, None)]), Err(Error::Denied)));
        assert!(matches!(c.push(&[rewrap(3, Some(8))]), Err(Error::Denied)));
        let held = c.push(&[rewrap(3, Some(7))]);
        match suite {
            CustodySuite::Standard => held?,
            // A threshold copy states the points of a live pair of its holder.
            CustodySuite::Tdh2a => assert!(matches!(
                held,
                Err(Error::Law(&law::CUSTODIAL_KEY_RECOVERY_REWRAP_PAIR))
            )),
        }
    }
    Ok(())
}

#[test]
fn a_contribution_states_the_custody_suite_of_the_cluster() -> Result<()> {
    use datamodel::custody::Holder;
    let mut c = start_configured(Some(config()), WriteTrust::VerifiedWrites)?;
    let node = enrolled_worker(&mut c)?;
    let custodian = node.unredacted.participant_keys().signing_key;
    let mut entitlement = Holder::LeaderAndStandbys;
    let entitle = c.decision(|d| {
        let principal = d.create_principal(custodian);
        entitlement = Holder::Entitlement(d.create_entitlement(principal, vec![ingress()]));
    });
    c.push(&[c.applies(entitle, vec![])])?;
    let key = custodial::key(1, None, 1);
    c.push(&[event(
        system::PREPARE_CUSTODY,
        Kind::ControlPrincipal,
        2,
        vec![create(key.clone())],
    )])?;
    let mint = |c: &Chain, suite| c.mint(suite, key.clone(), entitlement, (2, 7), 1);
    let other = mint(&c, CustodySuite::Tdh2a);
    assert!(matches!(
        c.push(&other),
        Err(Error::Law(&law::CUSTODIAN_CONTRIBUTION_CURRENT_OFFER))
    ));
    let stated = mint(&c, CustodySuite::Standard);
    c.push(&stated)
}

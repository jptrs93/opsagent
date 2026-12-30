use super::cluster::Cluster;
use super::*;
use crate::control::ControlInput;
use ::control::{Decision, Verified};
use ::custody::{Receiver, RecoverySecret, Share};
use auth::{
    custodian::{LeaderMint, Seat},
    vault::{MachineKeys, NodeKeys, RootKeys},
};
use curve25519_dalek::ristretto::CompressedRistretto;
use datamodel::{
    control::{
        AllSpaces, ControlState, CustodyEntitlementSelectors as Selector, EntityVersion,
        ExactScope, RecipientEntry, WrappingScheme, WriteTrust,
    },
    custody::{Holder, Scope},
    operation_id::cluster::REWRAP_CUSTODY,
    protocols::{
        CustodyKeyContext, CustodySource, CustodySourceHolder, KeyRequest, KeyRequestMaterial,
        LeaderScopeKey, ProposalHeader, ProposedWrite, ScopeShare,
    },
};
use ring::signature::Ed25519KeyPair;
use std::sync::Arc;

pub(super) const SUITES: [CustodySuite; 2] = [CustodySuite::Standard, CustodySuite::Tdh2a];

pub(super) fn all_spaces() -> Selector {
    Selector::AllSpaces(AllSpaces {})
}

pub(super) fn exact(scope: Scope) -> Selector {
    Selector::ExactScope(ExactScope {
        scope: scope.into(),
    })
}

pub(super) fn space_scope(id: u64) -> Scope {
    Scope::Space(SpaceNumber(id))
}

pub(super) fn sign_request(
    mut request: KeyRequest,
    tenant: &[u8; 32],
    key: &Ed25519KeyPair,
) -> KeyRequest {
    request.signature = key
        .sign(&request.digest(tenant))
        .as_ref()
        .try_into()
        .unwrap();
    request
}

#[track_caller]
pub(super) fn breaks<T>(result: Result<T>, law: &'static Law) {
    match result {
        Err(Error::Law(found)) if found == law => {}
        Err(other) => panic!("{} expected, {other:?} found", law.name),
        Ok(_) => panic!("{} expected, the write was accepted", law.name),
    }
}

#[track_caller]
pub(super) fn denied<T>(result: Result<T>) {
    match result {
        Err(Error::Denied) => {}
        Err(other) => panic!("a denial expected, {other:?} found"),
        Ok(_) => panic!("a denial expected, the request was accepted"),
    }
}

#[track_caller]
pub(super) fn stale<T>(result: Result<T>) {
    match result {
        Err(Error::Stale) => {}
        Err(other) => panic!("a stale request expected, {other:?} found"),
        Ok(_) => panic!("a stale request expected, the request was accepted"),
    }
}

pub(super) struct Member {
    pub node: u64,
    pub principal: u32,
    pub entitlement: Option<u32>,
    pub keys: NodeKeys,
}

impl Member {
    pub(super) fn holder(&self) -> Holder {
        Holder::Entitlement(self.entitlement.expect("a custodian"))
    }
}

pub(super) struct Minted {
    pub key: CustodyKeyContext,
    pub pair: Option<CustodianPair>,
    pub source: CustodySource,
}

pub(super) struct Verdict {
    pub full: Result<datamodel::block::BlockSeal>,
    pub plain: Result<()>,
    pub checked: Result<()>,
}

impl Verdict {
    /// Full replay and both redacted verifiers refuse with one law.
    #[track_caller]
    pub(super) fn breaks(self, law: &'static Law) {
        breaks(self.full, law);
        breaks(self.plain, law);
        breaks(self.checked, law);
    }
}

pub(super) struct Custody {
    pub cluster: Cluster,
    pub name: String,
    pub tenant: [u8; 32],
    pub suite: CustodySuite,
    pub root: RootKeys,
    pub leader_keys: NodeKeys,
}

impl Custody {
    pub(super) fn found(name: &str, suite: CustodySuite) -> Self {
        let root = RootKeys {
            signing: Arc::new(cluster::pair(200)),
            custody: RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap(),
            guard: RecoverySecret::generate(WrappingScheme::MlKem768X25519).unwrap(),
        };
        let leader_keys = NodeKeys::new(MachineKeys::generate().unwrap(), suite);
        let signer = leader_keys.signer();
        let founding = cluster::founding(root.bundle(), &signer, WriteTrust::TrustedLeader);
        let founded = ::control::genesis(&founding.changes(), &[]).unwrap();
        let state = &founded.state;

        let name = format!("{name}-{suite:?}");
        let (file, mut engine) = cluster::blank(&name);
        engine.fixture_unsigned = true;
        engine.start_primary(1, 1, 0).unwrap();
        let write = ControlWrite {
            changes: founding.changes(),
            signatures: vec![],
        };
        let input = ControlInput {
            nodes: vec![cluster::leader_node(&signer, true)],
            leader: None,
        };
        engine.apply_control(0, 1, write, input).unwrap();

        let version = crate::custody::FIRST_GUARD_VERSION;
        let recipient = ::control::guard_recipient(state);
        let guard = GuardKey {
            id: 1,
            version,
            commitment: Some(leader_keys.generate_guard(version).unwrap()),
        };
        let copy = GuardKeyRecovery::from(LogicalGuardKeyRecovery {
            id: 1,
            guard_key_id: 1,
            recipient: recipient.into(),
            wrap: leader_keys
                .guard_copy(&founded.cluster_id, version, recipient)
                .unwrap(),
        });
        engine
            .bootstrap_access(0, vec![guard.into(), copy.into()])
            .unwrap();
        let mut settings = config();
        settings.unredacted.custody_suite = suite;
        engine.provision_settings(0, settings).unwrap();

        let pending = engine.bootstrap_cluster(0).unwrap();
        let mint = LeaderMint::new(
            CustodyKeyContext {
                cluster: founded.cluster_id,
                suite,
                key: pending,
            },
            &founded,
            0,
            &signer,
        )
        .unwrap();
        engine
            .acquire_custody(
                0,
                1,
                Holder::LeaderAndStandbys,
                mint.key.key.clone(),
                Some((mint.recovery, mint.write)),
                mint.pair,
            )
            .unwrap();
        for share in mint.shares {
            leader_keys.keep(share).unwrap();
        }
        let mut log = cluster::signed_log(&founding, leader_keys.signer());
        engine.commit(&mut log).unwrap().unwrap();
        engine.sync().unwrap();
        Self {
            cluster: Cluster {
                file,
                engine,
                log,
                signers: vec![cluster::Signer {
                    id: 1,
                    key: cluster::pair(200),
                }],
                leader: signer,
            },
            name,
            tenant: founded.cluster_id,
            suite,
            root,
            leader_keys,
        }
    }

    pub(super) fn control(&self) -> &Verified {
        self.cluster.engine.control().unwrap()
    }

    pub(super) fn state(&self) -> &ControlState {
        &self.control().state
    }

    pub(super) fn leader(&self) -> u32 {
        ::control::leader(self.state()).id
    }

    pub(super) fn custody_recipient(&self) -> RecipientEntry {
        ::control::custody_recipient(self.state()).clone()
    }

    pub(super) fn guard_recipient(&self) -> RecipientEntry {
        ::control::guard_recipient(self.state()).clone()
    }

    pub(super) fn commit(&mut self) -> Block {
        self.cluster
            .engine
            .commit(&mut self.cluster.log)
            .unwrap()
            .expect("a pending write")
    }

    pub(super) fn decide(
        &mut self,
        now: i64,
        edit: impl FnOnce(&mut Decision<'_>),
    ) -> Result<Block> {
        cluster::decide(&mut self.cluster, now, edit, cluster::no_input())
    }

    pub(super) fn replace_recipients(
        &mut self,
        now: i64,
    ) -> Result<(RecoverySecret, RecoverySecret)> {
        let custody = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
        let guard = RecoverySecret::generate(WrappingScheme::MlKem768X25519).unwrap();
        let ids = (
            self.custody_recipient().value.id,
            self.guard_recipient().value.id,
        );
        let keys = (custody.wrapping_key(), guard.wrapping_key());
        self.decide(now, |d| {
            d.replace_recipient_key(ids.0, keys.0);
            d.replace_recipient_key(ids.1, keys.1);
        })?;
        Ok((custody, guard))
    }

    pub(super) fn space(&mut self, now: i64, name: &str) -> CustodialKey {
        let created = self
            .cluster
            .engine
            .submit_fixture(now, op(vec![create(name)]).at(now), |_, _| Ok(()))
            .unwrap();
        self.commit();
        self.key(space_scope(created[0].entity_id))
    }

    pub(super) fn key(&self, scope: Scope) -> CustodialKey {
        self.cluster
            .engine
            .records::<CustodialKey>()
            .unwrap()
            .into_iter()
            .filter(|key| key.scope() == scope)
            .max_by_key(|key| key.epoch.0)
            .expect("a key of the scope")
    }

    pub(super) fn context(&self, key: &CustodialKey) -> CustodyKeyContext {
        CustodyKeyContext {
            cluster: self.tenant,
            suite: self.suite,
            key: key.clone(),
        }
    }

    fn enrol(&self, seed: u8) -> (Node, NodeKeys) {
        let keys = NodeKeys::new(MachineKeys::generate().unwrap(), self.suite);
        (cluster::member_node(&keys.signer(), seed, true), keys)
    }

    pub(super) fn unbound(&mut self, now: i64, seed: u8) -> Member {
        let (node, keys) = self.enrol(seed);
        Member {
            node: cluster::add_member(&mut self.cluster, now, node).unwrap(),
            principal: 0,
            entitlement: None,
            keys,
        }
    }

    pub(super) fn principal(&mut self, now: i64, seed: u8) -> Member {
        let mut member = self.unbound(now, seed);
        let key = cluster::signing_key(&member.keys.signer());
        self.decide(now, |d| {
            member.principal =
                d.create_participant(datamodel::control::ParticipantKeys::member(key, [seed; 32]))
        })
        .unwrap();
        member
    }

    pub(super) fn custodian(&mut self, now: i64, seed: u8, selectors: Vec<Selector>) -> Member {
        let (node, keys) = self.enrol(seed);
        let (principal, entitlement) =
            cluster::add_custodian(&mut self.cluster, now, node, selectors).unwrap();
        Member {
            node: self.cluster.engine.bound_node(principal).unwrap(),
            principal,
            entitlement: Some(entitlement),
            keys,
        }
    }

    pub(super) fn offer(&self, key: &CustodialKey, holder: Holder) -> (Option<Share>, MintOffer) {
        let state = self.state();
        let mut pending = self.context(key);
        pending.key.state = CustodialKeyState::Pending(Pending {});
        ::custody::mint_offer(
            pending,
            ::control::custody_recipient(state),
            ::control::leader(state).id,
            EntityVersion(::control::leadership_epoch(state)),
            holder,
        )
        .unwrap()
    }

    pub(super) fn sign_offer(&self, offer: &mut MintOffer, key: &Ed25519KeyPair) {
        offer.signature = key.sign(&offer.terms.digest()).as_ref().try_into().unwrap();
    }

    pub(super) fn take(
        &mut self,
        now: i64,
        who: &Member,
        share: Option<Share>,
        offer: &MintOffer,
        recipient: &RecipientEntry,
    ) -> Result<Minted> {
        let head = self.control().control_head;
        let (held, _, confirmation) = auth::vault::accept_mint(
            offer,
            recipient,
            head,
            u64::from(who.principal),
            now,
            &who.keys.signer(),
        )
        .unwrap();
        let evidence = confirmation.evidence().unwrap();
        let (key, pair) =
            ::custody::confirm_mint(offer, share.as_ref(), &evidence.confirmation(), head).unwrap();
        let recovery = auth::vault::mint_recovery(
            offer,
            recipient,
            &key,
            confirmation.recovery,
            pair.as_ref(),
            share.as_ref(),
        )
        .unwrap();
        let source = self.cluster.engine.acquire_custody(
            now,
            who.node,
            who.holder(),
            key.key.clone(),
            Some((recovery, confirmation.write)),
            pair,
        )?;
        who.keys.keep(held).unwrap();
        if let Some(share) = share {
            self.leader_keys.keep(share).unwrap();
        }
        self.commit();
        let pair = self.cluster.engine.custody_pair(key.key.id, who.holder())?;
        Ok(Minted { key, pair, source })
    }

    pub(super) fn mint(&mut self, now: i64, who: &Member, key: &CustodialKey) -> Result<Minted> {
        let (share, mut offer) = self.offer(key, who.holder());
        self.sign_offer(&mut offer, &self.leader_keys.signer());
        let recipient = self.custody_recipient();
        self.take(now, who, share, &offer, &recipient)
    }

    pub(super) fn loose_pair(&self, key: &CustodialKey, holder: Holder) -> CustodianPair {
        let mut context = self.context(key);
        context.suite = CustodySuite::Tdh2a;
        context.key.state = CustodialKeyState::Pending(Pending {});
        let (share, offer) = ::custody::mint_offer(
            context,
            &self.custody_recipient(),
            self.leader(),
            EntityVersion(::control::leadership_epoch(self.state())),
            holder,
        )
        .unwrap();
        let head = self.control().control_head;
        let (_, _, confirmation) = Share::mint(&offer, head).unwrap();
        let (_, pair) =
            ::custody::confirm_mint(&offer, share.as_ref(), &confirmation, head).unwrap();
        pair.unwrap()
    }

    pub(super) fn report(&mut self, now: i64, who: &Member) -> Result<()> {
        let e = &self.cluster.engine;
        let status = who
            .keys
            .inventory(&e.records()?, &e.records()?, &e.records()?);
        let old = e.principal_inventory(who.principal)?;
        let value = PrincipalInventory::from(LogicalPrincipalInventory {
            id: old.as_ref().map_or(0, |(v, _)| v.unredacted.id),
            principal_id: who.principal,
            signing_key: who.keys.machine_keys().principal_key(),
            material: status,
        });
        self.submit_report(
            now,
            who.node,
            match old {
                Some((_, v)) => Mutation::Update {
                    entity: value.into(),
                    version: v + 1,
                },
                None => Mutation::Create(value.into()),
            },
        )
    }

    pub(super) fn report_leader(&mut self, now: i64) -> Result<()> {
        let keys = &self.leader_keys;
        let update = self
            .cluster
            .engine
            .inventory_report(now, |k, p, g| keys.inventory(k, p, g))?;
        match update {
            Some((_, update)) => self.submit_report(now, 1, update),
            None => Ok(()),
        }
    }

    fn submit_report(&mut self, now: i64, node: u64, update: Mutation) -> Result<()> {
        let mut report = op(vec![update]);
        report.header.author_kind = AuthorKind::ControlPrincipal;
        report.header.author = u64::from(self.cluster.engine.member_principal(node).unwrap());
        report.header.operation_id = datamodel::operation_id::cluster::REPORT_INVENTORY;
        self.cluster
            .engine
            .submit_fixture(now, report.at(now), |_, _| Ok(()))?;
        self.commit();
        Ok(())
    }

    pub(super) fn copy(
        &self,
        keys: &NodeKeys,
        key: &CustodialKey,
        holder: Holder,
        recipient: &RecipientEntry,
    ) -> (CustodialKeyRecovery, Option<SealedCopy>) {
        let context = self.context(key);
        let pair = self.cluster.engine.custody_pair(key.id, holder).unwrap();
        let leader_share = pair.as_ref().map(|pair| {
            self.leader_keys
                .leader_copy(recipient, &context, pair)
                .unwrap()
        });
        let copy = keys
            .recovery(recipient, &context, pair.as_ref().zip(leader_share.clone()))
            .unwrap();
        (copy, leader_share)
    }

    pub(super) fn rewrap(
        &self,
        now: i64,
        node: u64,
        signer: &Ed25519KeyPair,
        copy: CustodialKeyRecovery,
    ) -> ProposedWrite {
        let mut write = ProposedWrite {
            signing_context_hint: None,
            header: ProposalHeader {
                author_kind: AuthorKind::ControlPrincipal,
                author: u64::from(
                    self.cluster
                        .engine
                        .member_principal(node)
                        .unwrap_or_default(),
                ),
                session: None,
                author_time: now,
                operation_id: REWRAP_CUSTODY,
                nonce: ProposedWrite::fresh_nonce(),
            },
            mutations: vec![Mutation::Create(copy.into()).into()],
            signature: None,
        };
        let mut proof = auth::authority::unsigned(write.header.author);
        let event = write.signing_event(None).unwrap();
        let challenge = proof.challenge(&self.tenant, &event, None).unwrap();
        proof.signature = signer.sign(&challenge).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(datamodel::Record::encoded(&proof)));
        write
    }

    pub(super) fn root_write(
        &self,
        now: i64,
        operation_id: u32,
        changes: Vec<Mutation>,
    ) -> ProposedWrite {
        let control = self.control();
        let proposal = ProposedWrite {
            signing_context_hint: None,
            header: ProposalHeader {
                author_kind: AuthorKind::Root,
                author: control.control_seq.into(),
                session: None,
                author_time: now,
                operation_id,
                nonce: ProposedWrite::fresh_nonce(),
            },
            mutations: changes.into_iter().map(Into::into).collect(),
            signature: None,
        };
        let signers: Vec<_> = self.cluster.signers.iter().collect();
        cluster::root_proposal(control, &signers, proposal).unwrap()
    }

    /// The log as a replica replays it in full, as a redacted verifier with
    /// no policy reads it and as one that authenticates it.
    pub(super) fn verdict(&self) -> Verdict {
        let full = || {
            let (_file, mut replica) = cluster::blank(&format!("{}-replica", self.name));
            replica.fixture_unsigned = true;
            for block in &self.cluster.log.blocks {
                replica.authenticate(&self.tenant, block)?;
                replica.replay(block)?;
            }
            Ok(replica.head().unwrap().seal.clone())
        };
        let redacted = |mut verifier: crate::verifier::CoreVerifier| {
            for block in &self.cluster.log.blocks {
                verifier.apply(&datamodel::wire::CoreStreamFrame::from_block(block))?;
            }
            Ok(())
        };
        Verdict {
            full: full(),
            plain: redacted(crate::verifier::CoreVerifier::default()),
            checked: redacted(crate::verifier::CoreVerifier::authenticated(
                crate::verifier::AuthorityPolicy {
                    tenant: self.tenant,
                    rp_id: String::new(),
                    origin: String::new(),
                },
            )),
        }
    }

    pub(super) fn replays(&self) -> Result<()> {
        let verdict = self.verdict();
        assert_eq!(verdict.full?, self.cluster.engine.head().unwrap().seal);
        verdict.plain?;
        verdict.checked
    }
}

fn entitlement_lifecycle(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("entitlement", suite);
    let first = c.space(10, "first");
    let second = c.space(11, "second");
    let scopes = vec![exact(space_scope(1)), exact(space_scope(2))];
    let who = c.custodian(12, 2, scopes);
    let holder = who.holder();
    let threshold = suite == CustodySuite::Tdh2a;
    let stray = |c: &mut Custody, mut pair: CustodianPair| {
        c.cluster.engine.write(20, |w| {
            pair.id = w.next_id(CUSTODIAN_PAIR);
            fixture(w, vec![Mutation::Create(pair.into())])
        })
    };
    let join = |c: &mut Custody, key: &CustodialKey, pair: &CustodianPair| {
        let pair = threshold.then(|| pair.clone());
        c.cluster
            .engine
            .acquire_custody(20, who.node, holder, key.clone(), None, pair)
    };

    let one = c.mint(13, &who, &first)?;
    let two = c.mint(14, &who, &second)?;
    assert_eq!(c.cluster.engine.current_key(space_scope(1))?, one.key.key);
    assert_eq!(c.cluster.engine.current_key(space_scope(2))?, two.key.key);
    let pairs = c.cluster.engine.records::<CustodianPair>()?;
    match &one.pair {
        None => {
            assert!(!threshold && pairs.is_empty());
            assert_eq!(
                one.source.holder,
                CustodySourceHolder::CustodyEntitlementId(who.entitlement.unwrap())
            );
            let key = two.key.key.clone();
            let e = &mut c.cluster.engine;
            let again = e.acquire_custody(14, who.node, holder, key, None, None)?;
            assert_eq!(again, two.source);
            assert!(!e.has_pending_writes());
        }
        Some(pair) => {
            assert!(threshold && pairs.len() == 3);
            assert_eq!(pair.holder(), holder);
            assert_eq!(
                one.source.holder,
                CustodySourceHolder::CustodianPairId(pair.id)
            );
        }
    }

    c.decide(15, |d| {
        d.update_entitlement(who.principal, vec![exact(space_scope(1))])
    })?;
    if threshold {
        let e = &c.cluster.engine;
        assert!(e.custody_pair(two.key.key.id, holder)?.is_none());
        assert_eq!(e.custody_pair(one.key.key.id, holder)?, one.pair);
        assert_eq!(c.key(space_scope(2)), two.key.key);
    } else {
        let next = c.key(space_scope(2));
        assert_eq!(next.epoch, PositiveU64(2));
        assert!(next.public_key().is_none());
        denied(c.mint(16, &who, &next));
    }
    assert_eq!(c.key(space_scope(1)), one.key.key);
    let lost = c.loose_pair(&two.key.key, holder);
    denied(join(&mut c, &two.key.key, &lost));
    breaks(stray(&mut c, lost), &law::CUSTODIAN_PAIR_LIVE_HOLDER);

    c.decide(17, |d| d.delete_entitlement(who.principal))?;
    assert!(::control::entitlement(c.state(), who.principal).is_none());
    if threshold {
        let e = &c.cluster.engine;
        assert!(e.custody_pair(one.key.key.id, holder)?.is_none());
        assert_eq!(e.records::<CustodianPair>()?.len(), 1);
        assert_eq!(c.key(space_scope(1)), one.key.key);
    } else {
        let next = c.key(space_scope(1));
        assert_eq!(next.epoch, PositiveU64(2));
        assert!(next.public_key().is_none());
        assert_eq!(c.key(space_scope(2)).epoch, PositiveU64(2));
    }
    let dead = c.loose_pair(&one.key.key, holder);
    denied(join(&mut c, &one.key.key, &dead));
    breaks(stray(&mut c, dead), &law::CUSTODIAN_PAIR_LIVE_HOLDER);
    let latest = c.key(space_scope(1));
    denied(c.mint(18, &who, &latest));
    assert!(!c.cluster.engine.has_pending_writes());
    c.replays()
}

#[test]
fn an_entitlement_is_granted_narrowed_and_revoked() -> Result<()> {
    SUITES.into_iter().try_for_each(entitlement_lifecycle)
}

#[test]
fn a_key_request_under_another_head_is_stale() -> Result<()> {
    let mut c = Custody::found("key-request", CustodySuite::Standard);
    c.space(9, "global");
    let key = c.space(10, "example");
    let who = c.custodian(11, 2, vec![exact(space_scope(2))]);
    let other = c.custodian(12, 3, vec![exact(Scope::Ingress)]);
    let plain = c.unbound(13, 4);
    let key = c.mint(14, &who, &key)?.key.key;
    let receiver = Receiver::new().unwrap();
    let ask = |c: &Custody, who: &Member| {
        let seat = Seat {
            cluster: c.tenant,
            principal: who.principal,
            suite: CustodySuite::Standard,
            entitlement: who.entitlement.unwrap(),
            key: &key,
        };
        let head = c.control().control_head;
        seat.request(&receiver, head, &who.keys.signer())
            .unwrap()
            .request
    };
    let signer = who.keys.signer();
    let check = |c: &Custody, node: u64, request: &KeyRequest| {
        c.cluster.engine.check_key_request(node, request)
    };

    let request = ask(&c, &who);
    assert_eq!(
        check(&c, who.node, &request)?,
        cluster::signing_key(&signer)
    );

    denied(check(&c, other.node, &request));
    denied(check(&c, plain.node, &request));
    denied(check(&c, other.node, &ask(&c, &other)));
    let mut unsigned = request.clone();
    unsigned.signature = [0; 64];
    denied(check(&c, who.node, &unsigned));
    let forged = sign_request(request.clone(), &c.tenant, &other.keys.signer());
    denied(check(&c, who.node, &forged));
    let stated = |c: &Custody, edit: &dyn Fn(&mut KeyRequest)| {
        let mut request = request.clone();
        edit(&mut request);
        check(c, who.node, &sign_request(request, &c.tenant, &signer))
    };
    let share = |entitlement_id, key_id| {
        KeyRequestMaterial::ScopeShare(ScopeShare {
            entitlement_id,
            key_id,
        })
    };
    let ingress = c.key(Scope::Ingress).id;
    let leader_key = c.key(Scope::Leader).id;
    let own = who.entitlement.unwrap();
    for material in [
        share(other.entitlement.unwrap(), key.id),
        share(own, ingress),
        share(own, leader_key),
        share(own, 99),
        KeyRequestMaterial::GuardKeyId(1),
        KeyRequestMaterial::CustodianPairId(1),
        KeyRequestMaterial::LeaderScopeKey(LeaderScopeKey { key_id: leader_key }),
    ] {
        denied(stated(&c, &|r| r.material = material.clone()));
        denied(stated(&c, &|r| {
            r.material = material.clone();
            r.standby_assignment_id = Some(1);
        }));
    }
    denied(stated(&c, &|r| r.standby_assignment_id = Some(1)));
    assert!(stated(&c, &|_| {}).is_ok());

    assert!(check(&c, who.node, &request).is_ok());
    c.decide(15, |d| {
        d.update_entitlement(other.principal, vec![all_spaces()])
    })?;
    stale(check(&c, who.node, &request));
    assert_ne!(request.control_head, c.control().control_head);
    stale(stated(&c, &|_| {}));
    let renewed = ask(&c, &who);
    assert!(check(&c, who.node, &renewed).is_ok());
    assert!(check(&c, other.node, &ask(&c, &other)).is_ok());

    let mut assignment = 0;
    c.decide(16, |d| assignment = d.create_standby(other.principal))?;
    let standby = other.keys.signer();
    let wanted = |c: &Custody, material: &KeyRequestMaterial, appointment: Option<u32>| {
        let mut request = ask(c, &other);
        request.material = material.clone();
        request.standby_assignment_id = appointment;
        check(c, other.node, &sign_request(request, &c.tenant, &standby))
    };
    for material in [
        KeyRequestMaterial::GuardKeyId(1),
        KeyRequestMaterial::CustodianPairId(1),
        KeyRequestMaterial::LeaderScopeKey(LeaderScopeKey { key_id: leader_key }),
    ] {
        assert_eq!(
            wanted(&c, &material, Some(assignment))?,
            cluster::signing_key(&standby)
        );
        denied(wanted(&c, &material, None));
        denied(wanted(&c, &material, Some(assignment + 1)));
        let mut request = ask(&c, &who);
        request.material = material;
        request.standby_assignment_id = Some(assignment);
        let request = sign_request(request, &c.tenant, &signer);
        denied(check(&c, who.node, &request));
    }
    let own = share(other.entitlement.unwrap(), key.id);
    assert!(wanted(&c, &own, None).is_ok());
    denied(wanted(&c, &own, Some(assignment)));
    stale(check(&c, who.node, &renewed));

    // Deletion leaves the control head and entitlement unchanged. Both
    // transfer participants must still refuse a request for this scope.
    let request = ask(&c, &who);
    let mut verifier = crate::verifier::CoreVerifier::default();
    for block in &c.cluster.log.blocks {
        verifier.apply(&datamodel::wire::CoreStreamFrame::from_block(block))?;
    }
    verifier.transfer_admission(&request)?;
    let delete = Mutation::Delete {
        entity_type: EntityType::Space,
        id: 2,
        version: 2,
    };
    c.cluster
        .engine
        .submit_fixture(17, op(vec![delete]).at(17), |_, _| Ok(()))?;
    let deleted = c.commit();
    verifier.apply(&datamodel::wire::CoreStreamFrame::from_block(&deleted))?;
    denied(check(&c, who.node, &request));
    denied(verifier.transfer_admission(&request));
    Ok(())
}

fn offer_laws(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("mint-offer", suite);
    let key = c.space(10, "first");
    c.space(11, "second");
    let who = c.custodian(12, 2, vec![exact(space_scope(1))]);
    let peer = c.custodian(13, 3, vec![exact(space_scope(2))]);
    let recipient = c.custody_recipient();
    let leader = c.leader_keys.signer();

    let refused = |c: &mut Custody, edit: &dyn Fn(&mut MintTerms), law: &'static Law| {
        let (share, mut offer) = c.offer(&key, who.holder());
        edit(&mut offer.terms);
        c.sign_offer(&mut offer, &leader);
        breaks(c.take(20, &who, share, &offer, &recipient), law);
        assert!(!c.cluster.engine.has_pending_writes());
    };
    let current = &law::CUSTODIAN_CONTRIBUTION_CURRENT_OFFER;
    refused(&mut c, &|t| t.cluster = [0; 32], current);
    refused(&mut c, &|t| t.leader = who.principal, current);
    refused(&mut c, &|t| t.leadership_epoch.0 += 1, current);
    let holder = &law::CUSTODIAN_CONTRIBUTION_OFFER_HOLDER;
    refused(
        &mut c,
        &|t| t.holder = Holder::Entitlement(99).into(),
        holder,
    );
    refused(&mut c, &|t| t.holder = peer.holder().into(), holder);
    refused(
        &mut c,
        &|t| t.holder = Holder::LeaderAndStandbys.into(),
        holder,
    );

    let (share, mut offer) = c.offer(&key, who.holder());
    c.sign_offer(&mut offer, &who.keys.signer());
    denied(c.take(20, &who, share, &offer, &recipient));

    let (_, mut offer) = c.offer(&key, who.holder());
    offer.terms.recovery_key_hash = [0; 32];
    c.sign_offer(&mut offer, &leader);
    breaks(
        crate::custody::check_offer(c.control(), 1, &offer),
        &law::CUSTODIAN_CONTRIBUTION_RECOVERY_RECIPIENT,
    );

    let (share, mut former) = c.offer(&key, who.holder());
    c.sign_offer(&mut former, &leader);
    c.replace_recipients(21)?;
    breaks(
        c.take(22, &who, share, &former, &recipient),
        &law::CUSTODIAN_CONTRIBUTION_RECOVERY_RECIPIENT,
    );
    assert!(c.cluster.engine.current_key(space_scope(1)).is_err());

    let (share, mut offer) = c.offer(&key, who.holder());
    c.sign_offer(&mut offer, &leader);
    let recipient = c.custody_recipient();
    let minted = c.take(23, &who, share, &offer, &recipient)?;
    let e = &c.cluster.engine;
    assert_eq!(e.current_key(space_scope(1))?, minted.key.key);
    let evidence = e.records::<CustodianContribution>()?;
    assert_eq!(evidence.last().unwrap().offer, offer);
    let copies = e.records::<CustodialKeyRecovery>()?;
    let copy = copies.last().unwrap();
    assert_eq!(copy.unredacted.key_id, minted.key.key.id);
    assert_eq!(copy.unredacted.recipient, offer.terms.recovery_recipient);
    assert_eq!(copy.unredacted.recipient, WrappingKeyRef::from(&recipient));
    c.replays()
}

#[test]
fn a_mint_offer_binds_leader_epoch_holder_and_recipient() -> Result<()> {
    SUITES.into_iter().try_for_each(offer_laws)
}

fn second_establishment(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("establish-once", suite);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![exact(space_scope(1))]);
    let peer = c.custodian(12, 3, vec![all_spaces()]);
    let join = |c: &mut Custody, key: CustodialKey| {
        let pair = (suite == CustodySuite::Tdh2a).then(|| c.loose_pair(&key, peer.holder()));
        c.cluster
            .engine
            .acquire_custody(20, peer.node, peer.holder(), key, None, pair)
    };
    let stating = |key: &CustodialKey, public_key| {
        let mut key = key.clone();
        key.state = CustodialKeyState::Established(Established { public_key });
        key
    };

    let early = stating(&pending, c.key(Scope::Leader).public_key().unwrap());
    assert!(matches!(join(&mut c, early), Err(Error::Unavailable)));

    let (share, mut offer) = c.offer(&pending, peer.holder());
    c.sign_offer(&mut offer, &c.leader_keys.signer());
    let key = c.mint(14, &who, &pending)?.key.key;
    let recipient = c.custody_recipient();
    let late = &law::CUSTODIAN_CONTRIBUTION_PENDING_EPOCH;
    breaks(c.take(15, &peer, share, &offer, &recipient), late);
    breaks(c.mint(15, &peer, &key), late);

    let other = stating(&key, c.key(Scope::Leader).public_key().unwrap());
    breaks(join(&mut c, other), &law::CUSTODIAL_KEY_ESTABLISH_ONCE);
    let e = &c.cluster.engine;
    assert!(!e.has_pending_writes());
    assert_eq!(e.current_key(space_scope(1))?, key);
    assert_eq!(e.records::<CustodianContribution>()?.len(), 2);
    c.replays()
}

#[test]
fn an_established_key_takes_no_second_mint_and_no_other_public_key() -> Result<()> {
    SUITES.into_iter().try_for_each(second_establishment)
}

#[test]
fn a_node_bound_to_no_principal_is_denied_custody() -> Result<()> {
    let mut c = Custody::found("unbound-node", CustodySuite::Standard);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let holder = who.holder();
    let mut plain = c.unbound(12, 3);
    plain.entitlement = who.entitlement;
    plain.principal = who.principal;

    denied(c.mint(13, &plain, &pending));
    let key = c.mint(14, &who, &pending)?.key.key;
    let join = |c: &mut Custody, node: u64| {
        c.cluster
            .engine
            .acquire_custody(15, node, holder, key.clone(), None, None)
    };
    denied(join(&mut c, plain.node));
    assert!(join(&mut c, who.node).is_ok());

    let seat = Seat {
        cluster: c.tenant,
        principal: who.principal,
        suite: CustodySuite::Standard,
        entitlement: who.entitlement.unwrap(),
        key: &key,
    };
    let head = c.control().control_head;
    let request = seat
        .request(&Receiver::new().unwrap(), head, &who.keys.signer())
        .unwrap()
        .request;
    denied(c.cluster.engine.check_key_request(plain.node, &request));
    assert!(
        c.cluster
            .engine
            .check_key_request(who.node, &request)
            .is_ok()
    );

    let (copy, _) = c.copy(&who.keys, &key, holder, &c.custody_recipient());
    let write = c.rewrap(16, plain.node, &who.keys.signer(), copy);
    denied(c.cluster.engine.rewrap_custody(16, plain.node, write, None));
    Ok(())
}

fn leader_rotation(suite: CustodySuite) -> Result<()> {
    use datamodel::protocols::{KeyWork, KeyWorkKind, KeyWorkMaterial};
    let mut c = Custody::found("leader-rotation", suite);
    let who = c.principal(10, 2);
    c.decide(11, |d| {
        d.create_standby(who.principal);
    })?;
    c.report_leader(12)?;
    let keys = &c.leader_keys;
    let e = &mut c.cluster.engine;
    let unchanged = e.inventory_report(12, |k, p, g| keys.inventory(k, p, g))?;
    assert!(unchanged.is_none() && !e.has_pending_writes());
    let first = c.key(Scope::Leader);
    let unminted = KeyWork {
        kind: KeyWorkKind::NeedsOperator,
        principal_id: None,
        material: KeyWorkMaterial::CustodialKeyId(c.key(Scope::Ingress).id),
    };
    assert_eq!(c.cluster.engine.key_work()?.0, vec![unminted.clone()]);

    c.decide(13, |d| d.delete_standby(who.principal))?;
    let pending = c.key(Scope::Leader);
    assert_eq!(pending.epoch, PositiveU64(2));
    assert!(pending.public_key().is_none());
    let version = PositiveU32(2);
    let reserved = GuardKey {
        id: 2,
        version,
        commitment: None,
    };
    let e = &c.cluster.engine;
    assert_eq!(e.pending_guard_key()?, Some(reserved.clone()));
    assert_eq!(e.guard_key()?.id, 1);
    assert!(matches!(
        e.current_key(Scope::Leader),
        Err(Error::Unavailable)
    ));
    let mints = KeyWork {
        kind: KeyWorkKind::Acquire,
        principal_id: Some(c.leader()),
        material: KeyWorkMaterial::CustodialKeyId(pending.id),
    };
    assert_eq!(e.key_work()?.0, vec![mints, unminted.clone()]);

    let signer = c.leader_keys.signer();
    let mint = || LeaderMint::new(c.context(&pending), c.control(), 14, &signer);
    let other = mint().unwrap();
    let mint = mint().unwrap();
    let group = Holder::LeaderAndStandbys;
    let establish = |c: &mut Custody, node: u64, holder: Holder, mint: &LeaderMint| {
        c.cluster.engine.acquire_custody(
            14,
            node,
            holder,
            mint.key.key.clone(),
            Some((mint.recovery.clone(), mint.write.clone())),
            mint.pair.clone(),
        )
    };
    denied(establish(&mut c, who.node, group, &mint));
    denied(establish(&mut c, 1, Holder::Entitlement(1), &mint));
    establish(&mut c, 1, group, &mint)?;
    breaks(
        establish(&mut c, 1, group, &other),
        &law::CUSTODIAN_CONTRIBUTION_PENDING_EPOCH,
    );
    for share in mint.shares {
        c.leader_keys.keep(share).unwrap();
    }
    c.commit();
    let e = &mut c.cluster.engine;
    assert_eq!(e.current_key(Scope::Leader)?, mint.key.key);
    let points = e.leader_scope_points()?;
    let expected: Vec<_> = [&first, &mint.key.key]
        .into_iter()
        .map(|key| {
            let pair = e.custody_pair(key.id, group).unwrap();
            assert_eq!(pair.is_some(), suite == CustodySuite::Tdh2a);
            let point = pair.map_or(key.public_key().unwrap(), |pair| pair.custodian_point);
            (key.id, point)
        })
        .collect();
    assert_eq!(points, expected);

    let guard_recipient = c.guard_recipient();
    let wrap = |c: &Custody| {
        c.leader_keys
            .guard_copy(&c.tenant, version, &guard_recipient)
            .unwrap()
    };
    let commitment = c.leader_keys.generate_guard(version).unwrap();
    let sealed = wrap(&c);
    let e = &mut c.cluster.engine;
    breaks(
        e.rewrap_guard_key(15, 2, sealed.clone()),
        &law::GUARD_KEY_RECOVERY_ESTABLISHED_VERSION,
    );
    e.establish_guard_key(15, 2, commitment, sealed)?;
    c.commit();
    let established = GuardKey {
        commitment: Some(commitment),
        ..reserved
    };
    assert_eq!(c.cluster.engine.guard_key()?, established);
    assert_eq!(c.cluster.engine.pending_guard_key()?, None);
    c.report_leader(16)?;
    let (work, coverage) = c.cluster.engine.key_work()?;
    assert_eq!(work, vec![unminted]);
    let covered: Vec<_> = coverage
        .keys
        .iter()
        .map(|k| (k.key_id, k.current))
        .collect();
    assert_eq!(covered, vec![(first.id, true), (mint.key.key.id, true)]);
    let covered: Vec<_> = coverage
        .guard_keys
        .iter()
        .map(|k| (k.guard_key_id, k.current))
        .collect();
    assert_eq!(covered, vec![(1, true), (2, true)]);
    c.replays()
}

#[test]
fn the_leader_establishes_the_rotation_that_a_departure_reserves() -> Result<()> {
    SUITES.into_iter().try_for_each(leader_rotation)
}

/// The parts of a mint as its holder and the leader made them, in no
/// write yet.
struct Parts {
    write: ProposedWrite,
    evidence: CustodianContribution,
    key: CustodialKey,
    recovery: CustodialKeyRecovery,
    pair: Option<CustodianPair>,
}

impl Custody {
    /// `stated` is the pending key as the offer states it.
    fn parts(&self, now: i64, who: &Member, stated: &CustodialKey) -> Parts {
        let (share, mut offer) = self.offer(stated, who.holder());
        self.sign_offer(&mut offer, &self.leader_keys.signer());
        let recipient = self.custody_recipient();
        let head = self.control().control_head;
        let (_, _, confirmation) = auth::vault::accept_mint(
            &offer,
            &recipient,
            head,
            u64::from(who.principal),
            now,
            &who.keys.signer(),
        )
        .unwrap();
        let evidence = confirmation.evidence().unwrap();
        let (key, pair) =
            ::custody::confirm_mint(&offer, share.as_ref(), &evidence.confirmation(), head)
                .unwrap();
        let recovery = auth::vault::mint_recovery(
            &offer,
            &recipient,
            &key,
            confirmation.recovery,
            pair.as_ref(),
            share.as_ref(),
        )
        .unwrap();
        Parts {
            write: confirmation.write,
            evidence,
            key: key.key,
            recovery,
            pair,
        }
    }

    /// A second pair of an established key that the leader makes alone. The
    /// points sum to the key and the leader share is its own, but nobody
    /// holds the custodian share.
    fn forged_pair(&self, key: &CustodialKey, who: &Member) -> CustodianPair {
        let context = self.context(key);
        let head = self.control().control_head;
        let entitlement = who.entitlement.unwrap();
        let join = Receiver::new()
            .unwrap()
            .join(head, who.principal, entitlement, key.id, self.suite)
            .unwrap();
        let source = CustodySource {
            holder: CustodySourceHolder::CustodyEntitlementId(entitlement),
        };
        let request = ::custody::transfer_request(context.clone(), who.principal, &join, source);
        let transfer = Share::generate(self.suite)
            .unwrap()
            .transfer(&request)
            .unwrap();
        let (_, offer) =
            ::custody::join_offer(None, context, who.principal, &join, transfer).unwrap();
        let leader = offer.leader.unwrap();
        let point = |bytes| CompressedRistretto(bytes).decompress().unwrap();
        let rest = point(key.public_key().unwrap()) - point(leader.point);
        CustodianPair {
            id: 0,
            key_id: key.id,
            holder: who.holder().into(),
            custodian_point: rest.compress().to_bytes(),
            leader_point: leader.point,
            custodian_proof: leader.proof.clone(),
            leader_proof: leader.proof,
        }
    }

    /// The points that the leader and `who` hold, proven for a holder under a
    /// control head.
    fn proven(
        &self,
        who: &Member,
        pair: &CustodianPair,
        key: &CustodialKey,
        of: Holder,
        head: [u8; 32],
    ) -> CustodianPair {
        let leader = self.leader_keys.share(pair.leader_point).unwrap();
        let held = who.keys.share(pair.custodian_point).unwrap();
        leader
            .initial_record(&held, &self.context(key), of, head)
            .unwrap()
    }

    /// A write of a leader that checks nothing of what it writes, in a
    /// block of its own.
    fn forge(
        &mut self,
        now: i64,
        operation_id: u32,
        changes: impl FnOnce(&WriteContext<'_>) -> Result<Vec<Mutation>>,
    ) {
        let wrote = self.cluster.engine.write(now, |w| {
            let delta = w.prepare_changes(changes(w)?)?;
            w.apply_unchecked(w.leader_header(operation_id), None, delta);
            Ok(())
        });
        wrote.unwrap();
        self.commit();
    }

    /// The two writes of a mint from its parts, with no check of the leader.
    fn forge_mint(&mut self, now: i64, parts: Parts) {
        let Parts {
            write,
            mut evidence,
            key,
            mut recovery,
            pair,
        } = parts;
        let wrote = self.cluster.engine.write(now, |w| {
            evidence.id = w.next_id(CUSTODIAN_CONTRIBUTION);
            let delta = w.prepare_changes([Mutation::Create(evidence.into())])?;
            w.apply_unchecked(write.header.into(), write.signature, delta);
            let mut established = w.view().require::<CustodialKey>(key.id)?;
            established.state = key.state;
            recovery.unredacted.id = w.next_id(CUSTODIAL_KEY_RECOVERY);
            let mut changes = vec![w.put(established)?, Mutation::Create(recovery.into())];
            if let Some(mut pair) = pair {
                pair.id = w.next_id(CUSTODIAN_PAIR);
                changes.push(Mutation::Create(pair.into()));
            }
            let delta = w.prepare_changes(changes)?;
            w.apply_unchecked(
                w.leader_header(operations::system::ACQUIRE_CUSTODY),
                None,
                delta,
            );
            Ok(())
        });
        wrote.unwrap();
        self.commit();
    }
}

fn establishment(
    suite: CustodySuite,
    alter: impl FnOnce(&Custody, &Member, &mut Parts),
    law: Option<&'static Law>,
) -> Result<()> {
    let mut c = Custody::found("forged-establishment", suite);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![exact(pending.scope())]);
    let mut parts = c.parts(12, &who, &pending);
    alter(&c, &who, &mut parts);
    c.forge_mint(12, parts);
    match law {
        Some(law) => c.verdict().breaks(law),
        None => c.replays()?,
    }
    Ok(())
}

#[test]
fn an_establishment_is_the_one_that_its_contribution_states() -> Result<()> {
    use operations::system::ACQUIRE_CUSTODY;
    // The leader alone establishes a reserved key.
    let mut c = Custody::found("lone-establishment", CustodySuite::Standard);
    let key = c.space(10, "first");
    c.forge(11, ACQUIRE_CUSTODY, |w| {
        let mut key = w.view().require::<CustodialKey>(key.id)?;
        key.state = CustodialKeyState::Established(Established {
            public_key: [9; 32],
        });
        Ok(vec![w.put(key)?])
    });
    c.verdict().breaks(&law::CUSTODIAL_KEY_ATOMIC_ESTABLISHMENT);

    for suite in SUITES {
        establishment(suite, |_, _, _| {}, None)?;
        // Another public key than the holder contributed to.
        establishment(
            suite,
            |c, who, parts| {
                let other = c.loose_pair(&parts.key, who.holder());
                parts.key.state = CustodialKeyState::Established(Established {
                    public_key: other.custodian_point,
                });
            },
            Some(&law::CUSTODIAN_CONTRIBUTION_ESTABLISHMENT),
        )?;
        // The wrap of another share than the one the holder contributed.
        establishment(
            suite,
            |c, who, parts| {
                use datamodel::partitions::redacted::CustodialKeyRecoveryMaterial as Hidden;
                let mut pending = parts.key.clone();
                pending.state = CustodialKeyState::Pending(Pending {});
                let other = c.parts(12, who, &pending).recovery.redacted.material;
                match (&mut parts.recovery.redacted.material, other) {
                    (Hidden::Standard(wrap), Hidden::Standard(other)) => *wrap = other,
                    (Hidden::Threshold(shares), Hidden::Threshold(other)) => {
                        shares.wrapped_custodian_share = other.wrapped_custodian_share
                    }
                    _ => unreachable!(),
                }
            },
            Some(&law::CUSTODIAL_KEY_RECOVERY_ORIGINAL_WRAP),
        )?;
    }
    // Under TDH2a the establishment holds the pair of the offer.
    establishment(
        CustodySuite::Tdh2a,
        |_, _, parts| parts.pair = None,
        Some(&law::CUSTODIAN_CONTRIBUTION_SUITE),
    )
}

#[test]
fn a_mint_is_judged_by_the_scope_of_its_key() -> Result<()> {
    let mut c = Custody::found("stated-scope", CustodySuite::Standard);
    let key = c.space(10, "first");
    let who = c.custodian(11, 2, vec![exact(Scope::Ingress)]);
    assert!(!::control::may_hold(
        c.state(),
        who.principal,
        &key.scope.kind
    ));
    // The offer names the pending key of the space and states the scope
    // that the holder is entitled to.
    let mut stated = key.clone();
    stated.scope = Scope::Ingress.into();
    let (_, mut offer) = c.offer(&stated, who.holder());
    c.sign_offer(&mut offer, &c.leader_keys.signer());
    let recipient = c.custody_recipient();
    breaks(
        c.take(12, &who, None, &offer, &recipient),
        &law::CUSTODIAL_KEY_FIXED_SCOPE,
    );
    let parts = c.parts(12, &who, &stated);
    c.forge_mint(12, parts);
    c.verdict()
        .breaks(&law::CUSTODIAN_CONTRIBUTION_PENDING_EPOCH);
    Ok(())
}

#[test]
fn a_copy_under_acquire_custody_belongs_to_the_establishment_of_its_key() -> Result<()> {
    let mut c = Custody::found("lone-copy", CustodySuite::Standard);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![exact(pending.scope())]);
    let key = c.mint(12, &who, &pending)?.key.key;
    c.replace_recipients(13)?;
    let recipient = c.custody_recipient();
    let (mut copy, _) = c.copy(&who.keys, &key, who.holder(), &recipient);
    c.forge(14, operations::system::ACQUIRE_CUSTODY, |w| {
        copy.unredacted.id = w.next_id(CUSTODIAL_KEY_RECOVERY);
        Ok(vec![Mutation::Create(copy.into())])
    });
    c.verdict().breaks(&law::CUSTODIAL_KEY_ATOMIC_ESTABLISHMENT);
    Ok(())
}

#[test]
fn a_rewrap_carries_the_proof_of_the_node_of_its_holder() -> Result<()> {
    let mut c = Custody::found("forged-rewrap", CustodySuite::Standard);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![exact(pending.scope())]);
    let key = c.mint(12, &who, &pending)?.key.key;
    c.replace_recipients(13)?;
    let recipient = c.custody_recipient();
    let (mut copy, _) = c.copy(&who.keys, &key, who.holder(), &recipient);
    // The leader signs in the name of the node of the holder.
    let forged = c.rewrap(14, who.node, &c.leader_keys.signer(), copy.clone());
    let mut unsigned = forged.clone();
    unsigned.signature = None;
    let e = &mut c.cluster.engine;
    denied(e.rewrap_custody(14, who.node, forged.clone(), None));
    denied(e.rewrap_custody(14, who.node, unsigned, None));
    e.write(14, |w| {
        copy.unredacted.id = w.next_id(CUSTODIAL_KEY_RECOVERY);
        let delta = w.prepare_changes([Mutation::Create(copy.into())])?;
        w.apply_unchecked(forged.header.into(), forged.signature, delta);
        Ok(())
    })?;
    c.commit();
    let verdict = c.verdict();
    denied(verdict.full);
    denied(verdict.checked);
    // A verifier with no policy authenticates no write.
    verdict.plain
}

#[test]
fn a_pair_is_the_one_verified_pair_of_its_holder_for_an_established_key() -> Result<()> {
    let found = |name: &str| {
        let mut c = Custody::found(name, CustodySuite::Tdh2a);
        let first = c.space(10, "first");
        let second = c.space(11, "second");
        let who = c.custodian(12, 2, vec![all_spaces()]);
        let peer = c.custodian(13, 3, vec![all_spaces()]);
        let minted = c.mint(14, &who, &first).unwrap();
        (c, minted, second, who, peer)
    };
    let forge = |c: &mut Custody, mut pair: CustodianPair, law: &'static Law| {
        c.forge(15, operations::system::ACQUIRE_CUSTODY, |w| {
            pair.id = w.next_id(CUSTODIAN_PAIR);
            Ok(vec![Mutation::Create(pair.into())])
        });
        c.verdict().breaks(law);
    };

    let (mut c, minted, ..) = found("pair-twin");
    forge(
        &mut c,
        minted.pair.unwrap(),
        &law::CUSTODIAN_PAIR_ONE_PER_ENTITLEMENT,
    );

    // The founding pair is under the founding head.
    let mut c = Custody::found("pair-leader-twin", CustodySuite::Tdh2a);
    let leader = c.key(Scope::Leader);
    let pair = c
        .cluster
        .engine
        .custody_pair(leader.id, Holder::LeaderAndStandbys)?;
    forge(&mut c, pair.unwrap(), &law::CUSTODIAN_PAIR_ONE_LEADER_PAIR);

    // The points of the pair of a peer do not sum to the key.
    let (mut c, minted, _, _, peer) = found("pair-points");
    let loose = c.loose_pair(&minted.key.key, peer.holder());
    forge(&mut c, loose, &law::CUSTODIAN_PAIR_VERIFIED_PAIR);

    let (mut c, _, second, who, _) = found("pair-pending");
    assert!(second.public_key().is_none());
    let early = c.loose_pair(&second, who.holder());
    forge(&mut c, early, &law::CUSTODIAN_PAIR_ESTABLISHED_KEY);

    let mut c = Custody::found("pair-standard", CustodySuite::Standard);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let key = c.mint(12, &who, &pending)?.key.key;
    let stray = c.loose_pair(&key, who.holder());
    forge(&mut c, stray, &law::CUSTODIAN_PAIR_THRESHOLD_SUITE);

    // The write that reserves a key retires pairs and makes none.
    let (mut c, _, _, _, peer) = found("pair-prepared");
    let key = c.key(space_scope(1));
    let mut pair = c.loose_pair(&key, peer.holder());
    c.forge(15, operations::system::PREPARE_CUSTODY, |w| {
        pair.id = w.next_id(CUSTODIAN_PAIR);
        Ok(vec![Mutation::Create(pair.into())])
    });
    let verdict = c.verdict();
    denied(verdict.full);
    denied(verdict.plain);
    denied(verdict.checked);
    Ok(())
}

#[test]
fn a_pair_carries_a_proof_of_possession_of_each_share() -> Result<()> {
    let mut c = Custody::found("forged-pair", CustodySuite::Tdh2a);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let peer = c.custodian(12, 3, vec![all_spaces()]);
    let key = c.mint(13, &who, &pending)?.key.key;
    let mut forged = c.forged_pair(&key, &peer);
    assert!(crate::custody::sums(
        forged.custodian_point,
        forged.leader_point,
        key.public_key().unwrap()
    ));
    let law = &law::CUSTODIAN_PAIR_VERIFIED_PAIR;
    let e = &mut c.cluster.engine;
    let pair = Some(forged.clone());
    breaks(
        e.acquire_custody(14, peer.node, peer.holder(), key, None, pair),
        law,
    );
    assert!(!e.has_pending_writes());
    c.forge(14, operations::system::ACQUIRE_CUSTODY, |w| {
        forged.id = w.next_id(CUSTODIAN_PAIR);
        Ok(vec![Mutation::Create(forged.into())])
    });
    c.verdict().breaks(law);
    Ok(())
}

/// A decision that no pair and no key depends on.
fn unrelated(d: &mut Decision<'_>) {
    d.create_principal(cluster::signing_key(&cluster::pair(40)));
}

#[test]
fn same_head_pair_retirement_survives_a_restart() -> Result<()> {
    let mut c = Custody::found("retired-same-head", CustodySuite::Tdh2a);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let minted = c.mint(12, &who, &pending)?;
    let mut old = minted.pair.unwrap();
    let head = c.control().control_head;
    c.cluster.engine.retire_pairs(13, &[old.id])?;
    c.commit();
    c.replays()?;
    c.cluster.engine.close()?;
    c.cluster.engine = c.cluster.file.reopen();
    assert_eq!(head, c.control().control_head);
    let epoch = c.cluster.engine.head().unwrap().epoch;
    c.cluster.engine.start_primary(1, epoch, 14)?;
    let law = &law::CUSTODIAN_PAIR_VERIFIED_PAIR;
    breaks(
        c.cluster.engine.acquire_custody(
            14,
            who.node,
            who.holder(),
            minted.key.key,
            None,
            Some(old.clone()),
        ),
        law,
    );
    c.forge(14, operations::system::ACQUIRE_CUSTODY, |w| {
        old.id = w.next_id(CUSTODIAN_PAIR);
        Ok(vec![Mutation::Create(old.into())])
    });
    c.verdict().breaks(law);
    Ok(())
}

#[test]
fn a_retired_pair_is_not_written_again() -> Result<()> {
    let law = &law::CUSTODIAN_PAIR_VERIFIED_PAIR;
    let mut c = Custody::found("retired-pair", CustodySuite::Tdh2a);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![exact(pending.scope())]);
    let holder = who.holder();
    let minted = c.mint(12, &who, &pending)?;
    let (key, mut retired) = (minted.key.key, minted.pair.unwrap());
    // The entitlement loses the space and regains it.
    let retire = |c: &mut Custody, now: i64| -> Result<()> {
        c.decide(now, |d| {
            d.update_entitlement(who.principal, vec![exact(Scope::Ingress)])
        })?;
        assert!(c.cluster.engine.custody_pair(key.id, holder)?.is_none());
        c.decide(now + 1, |d| {
            d.update_entitlement(who.principal, vec![exact(key.scope())])
        })?;
        Ok(())
    };
    let write = |c: &mut Custody, now: i64, pair: &CustodianPair| {
        let pair = Some(pair.clone());
        c.cluster
            .engine
            .acquire_custody(now, who.node, holder, key.clone(), None, pair)
    };

    retire(&mut c, 13)?;
    breaks(write(&mut c, 15, &retired), law);
    assert!(!c.cluster.engine.has_pending_writes());
    // Even fresh proofs under the new head cannot reinstate retired points.
    let head = c.control().control_head;
    let renewed = c.proven(&who, &retired, &key, holder, head);
    breaks(write(&mut c, 15, &renewed), law);
    c.replays()?;
    retired = renewed;
    c.forge(18, operations::system::ACQUIRE_CUSTODY, |w| {
        retired.id = w.next_id(CUSTODIAN_PAIR);
        Ok(vec![Mutation::Create(retired.into())])
    });
    c.verdict().breaks(law);
    Ok(())
}

#[test]
fn a_pair_and_a_recovery_copy_are_never_updated() -> Result<()> {
    let update = |entity: Entity| Mutation::Update { entity, version: 2 };
    for of_pair in [true, false] {
        let mut c = Custody::found("never-updated", CustodySuite::Tdh2a);
        let pending = c.space(10, "first");
        let who = c.custodian(11, 2, vec![exact(pending.scope())]);
        let minted = c.mint(12, &who, &pending)?;
        let engine = &c.cluster.engine;
        let (entity, law) = if of_pair {
            let head = c.control().control_head;
            let mut renewed = c.proven(
                &who,
                &minted.pair.unwrap(),
                &minted.key.key,
                who.holder(),
                head,
            );
            renewed.id = engine.records::<CustodianPair>()?.last().unwrap().id;
            (Entity::from(renewed), &law::CUSTODIAN_PAIR_NEVER_UPDATED)
        } else {
            let copy = engine.records::<CustodialKeyRecovery>()?.pop().unwrap();
            (copy.into(), &law::CUSTODIAL_KEY_RECOVERY_NEVER_UPDATED)
        };
        c.forge(13, operations::system::ACQUIRE_CUSTODY, |_| {
            Ok(vec![update(entity)])
        });
        let verdict = c.verdict();
        breaks(verdict.full, law);
        assert!(verdict.plain.is_err() && verdict.checked.is_err());
    }
    Ok(())
}

#[test]
fn a_live_pair_outlives_a_decision_that_does_not_touch_it() -> Result<()> {
    let mut c = Custody::found("kept-pair", CustodySuite::Tdh2a);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let minted = c.mint(12, &who, &pending)?;
    let head = c.control().control_head;
    let pairs = c.cluster.engine.records::<CustodianPair>()?;
    c.decide(13, unrelated)?;
    assert_ne!(c.control().control_head, head);
    // Later writes of the scope and of its holder stand on the pair.
    c.report(14, &who)?;
    let second = c.space(15, "second");
    c.mint(16, &who, &second)?;
    let e = &c.cluster.engine;
    let live = e.custody_pair(minted.key.key.id, who.holder())?;
    assert_eq!(live, minted.pair);
    assert_eq!(e.records::<CustodianPair>()?[..pairs.len()], pairs);
    assert_eq!(e.current_key(pending.scope())?, minted.key.key);
    c.replays()
}

#[test]
fn a_pair_after_a_decision_in_its_block_is_proven_under_the_new_head() -> Result<()> {
    let law = &law::CUSTODIAN_PAIR_VERIFIED_PAIR;
    for checked in [true, false] {
        let mut c = Custody::found("pair-in-the-block", CustodySuite::Tdh2a);
        let pending = c.space(10, "first");
        let who = c.custodian(11, 2, vec![all_spaces()]);
        let peer = c.custodian(12, 3, vec![all_spaces()]);
        let minted = c.mint(13, &who, &pending)?;
        let (key, pair) = (minted.key.key, minted.pair.unwrap());

        let decision = cluster::propose(&c.cluster, unrelated);
        let before = c.control();
        let after = ::control::prepare(before, &decision.changes).unwrap();
        let share = |s: &::custody::Share| {
            ::custody::Share::restore(CustodySuite::Tdh2a, &s.material()).unwrap()
        };
        let (held, leader) = share(&who.keys.share(pair.custodian_point).unwrap())
            .refresh(share(&c.leader_keys.share(pair.leader_point).unwrap()))
            .unwrap();
        let [mut old, new] = [before.control_head, after.control_head].map(|head| {
            leader
                .initial_record(&held, &c.context(&key), peer.holder(), head)
                .unwrap()
        });
        let seq = before.control_seq + 1;
        let e = &mut c.cluster.engine;
        e.apply_control(14, seq, decision, cluster::no_input())?;
        if checked {
            let mut join = |pair| {
                e.acquire_custody(14, peer.node, peer.holder(), key.clone(), None, Some(pair))
            };
            breaks(join(old), law);
            join(new)?;
            assert_eq!(c.commit().writes.len(), 2);
            c.replays()?;
        } else {
            c.forge(14, operations::system::ACQUIRE_CUSTODY, |w| {
                old.id = w.next_id(CUSTODIAN_PAIR);
                Ok(vec![Mutation::Create(old.into())])
            });
            assert_eq!(c.cluster.log.blocks.last().unwrap().writes.len(), 2);
            c.verdict().breaks(law);
        }
    }
    Ok(())
}

#[test]
fn a_decision_between_the_proof_of_a_mint_and_its_write_costs_a_threshold_mint() -> Result<()> {
    let law = &law::CUSTODIAN_CONTRIBUTION_ESTABLISHMENT;
    for suite in SUITES {
        let mut c = Custody::found("mint-head", suite);
        let pending = c.space(10, "first");
        let who = c.custodian(11, 2, vec![exact(pending.scope())]);
        let parts = c.parts(12, &who, &pending);
        c.decide(13, unrelated)?;
        let e = &mut c.cluster.engine;
        let written = e.acquire_custody(
            14,
            who.node,
            who.holder(),
            parts.key.clone(),
            Some((parts.recovery.clone(), parts.write.clone())),
            parts.pair.clone(),
        );
        match suite {
            // The proof of a whole key is over the attempt.
            CustodySuite::Standard => {
                written?;
                c.commit();
                c.replays()?;
            }
            CustodySuite::Tdh2a => {
                breaks(written, law);
                assert!(!e.has_pending_writes());
                c.forge_mint(14, parts);
                c.verdict().breaks(law);
            }
        }
    }
    Ok(())
}

#[test]
fn a_mint_proves_possession_of_the_point_that_it_contributes() -> Result<()> {
    for suite in SUITES {
        let mut c = Custody::found("mint-proof", suite);
        let pending = c.space(10, "first");
        let who = c.custodian(11, 2, vec![exact(pending.scope())]);
        let mut parts = c.parts(12, &who, &pending);
        parts.evidence.proof = c.parts(12, &who, &pending).evidence.proof;
        parts.write.mutations = vec![Mutation::Create(parts.evidence.clone().into()).into()];
        parts.write.signature = None;
        let signature = who.keys.signer().sign(&parts.write.node_digest(&c.tenant));
        parts.write.signature = Some(NonEmptyBytes(signature.as_ref().to_vec()));
        let law = &law::CUSTODIAN_CONTRIBUTION_ESTABLISHMENT;
        let e = &mut c.cluster.engine;
        breaks(
            e.acquire_custody(
                12,
                who.node,
                who.holder(),
                parts.key.clone(),
                Some((parts.recovery.clone(), parts.write.clone())),
                parts.pair.clone(),
            ),
            law,
        );
        assert!(!e.has_pending_writes());
        c.forge_mint(12, parts);
        c.verdict().breaks(law);
    }
    Ok(())
}

#[test]
fn a_custody_write_of_the_leader_updates_no_other_node() -> Result<()> {
    use operations::system::{ACQUIRE_CUSTODY, PREPARE_CUSTODY};
    for operation_id in [ACQUIRE_CUSTODY, PREPARE_CUSTODY] {
        let mut c = Custody::found("other-node", CustodySuite::Standard);
        let pending = c.space(10, "first");
        let who = c.custodian(11, 2, vec![exact(pending.scope())]);
        let key = c.mint(12, &who, &pending)?.key.key;
        c.report(13, &who)?;
        c.forge(14, operation_id, |w| {
            let mut node = w.view().require::<PrincipalInventory>(1)?;
            node.redacted
                .material
                .private_keys
                .retain(|id| *id != key.id);
            Ok(vec![w.put(node)?])
        });
        let verdict = c.verdict();
        denied(verdict.full);
        for redacted in [verdict.plain, verdict.checked] {
            assert!(matches!(
                redacted,
                Err(Error::Denied) | Err(Error::Chain("mutations do not match core operation"))
            ));
        }
    }
    Ok(())
}

#[test]
fn the_points_of_a_threshold_copy_sum_to_the_key() -> Result<()> {
    use datamodel::operation_id::client::REWRAP_RECOVERY;
    let mut c = Custody::found("copy-points", CustodySuite::Tdh2a);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let key = c.mint(12, &who, &pending)?.key.key;
    let from = c.custody_recipient();
    let held = c
        .cluster
        .engine
        .recovery_copies(&(&from).into(), &[key.id], &[])?;
    c.replace_recipients(13)?;
    let to = c.custody_recipient();
    let mut copy = c
        .root
        .rewrap_key_copy(&from, &to, &c.context(&key), &held.keys[0])
        .unwrap();
    let datamodel::partitions::unredacted::CustodialKeyRecoveryMaterial::Threshold(points) =
        &mut copy.unredacted.material
    else {
        panic!("a threshold copy");
    };
    points.leader_point = points.custodian_point;
    copy.unredacted.id = 0;
    let write = c.root_write(
        14,
        REWRAP_RECOVERY,
        vec![Mutation::Create(copy.clone().into())],
    );
    let binding = &law::CUSTODIAL_KEY_RECOVERY_BINDING;
    breaks(c.cluster.engine.rewrap_recovery(14, write.clone()), binding);
    c.cluster.engine.write(14, |w| {
        copy.unredacted.id = w.next_id(CUSTODIAL_KEY_RECOVERY);
        let delta = w.prepare_changes([Mutation::Create(copy.into())])?;
        w.apply_unchecked(write.header.into(), write.signature, delta);
        Ok(())
    })?;
    c.commit();
    c.verdict().breaks(binding);
    Ok(())
}

//! The control sequence through the engine: a decision as the first write of
//! its block, its effects in the same write, and the same block on a replica.
use super::*;
use crate::control::{APPLY_CONTROL, ControlInput, LeaderMaterial};
use ::control::Decision;
use cluster::{Cluster, Signer};
use datamodel::{
    block::{
        MutationKind::{self, Create, Delete, Update},
        WriteEvent,
    },
    control::{
        BlockReference, ControlChanges, ControlPermission, CustodyEntitlementSelectors as Selector,
        SignatureRole, WriteTrust,
    },
    laws::AccessLaw,
    protocols::ControlProposal,
};
use ring::signature::{Ed25519KeyPair, KeyPair};

fn breaks<T: std::fmt::Debug>(result: Result<T>, law: &'static Law) {
    assert!(
        matches!(&result, Err(Error::Law(refused)) if *refused == law),
        "{result:?} is not {}",
        law.name
    );
}

fn denies<T: std::fmt::Debug>(result: Result<T>, law: &'static AccessLaw) {
    assert!(
        matches!(&result, Err(Error::Access(refused)) if *refused == law),
        "{result:?} is not {}",
        law.name
    );
}

/// The series, the kind, the ID and the version of each mutation.
fn outline(event: &WriteEvent) -> Vec<(u32, MutationKind, u64, u32)> {
    event
        .mutations
        .iter()
        .map(|m| {
            let h = &m.header;
            (h.entity_type, h.kind, h.entity_id, h.version)
        })
        .collect()
}

/// The newest version of a node and its number.
fn stored(engine: &Engine, id: u64) -> (u32, Node) {
    let version = engine.latest::<Node>(id).unwrap().unwrap();
    (
        version.metadata.authorship.version.0,
        version.value.unwrap(),
    )
}

/// A second engine at the state of the first, which a test gives each
/// later block as a replica takes it. The blocks before the copy are not
/// replayed, so they may hold what only a fixture writes.
fn follower(c: &mut Cluster, name: &str) -> (File, Engine) {
    c.engine.sync().unwrap();
    let path = std::env::temp_dir().join(format!("engine-{}-{name}.mat", std::process::id()));
    std::fs::copy(&c.file.0, &path).unwrap();
    let mut engine = Engine::open(&path, PageSize::new(16384).unwrap()).unwrap();
    engine.fixture_unsigned = true;
    assert!(engine.control() == c.engine.control());
    (File(path), engine)
}

/// A replica authenticates the block, checks it and applies it.
fn follow(follower: &mut Engine, c: &Cluster, block: &Block) -> Result<()> {
    let leader = c.engine.control().unwrap();
    follower.authenticate(&leader.cluster_id, block)?;
    follower.verify_next(block)?;
    follower.replay(block)?;
    assert!(follower.control() == Some(leader));
    assert!(follower.head() == c.engine.head());
    Ok(())
}

/// The write of `changes`, signed by every root signer of the cluster.
fn signed(c: &Cluster, changes: ControlChanges) -> ControlWrite {
    let signers: Vec<_> = c.signers.iter().collect();
    cluster::sign(
        c.engine.control().unwrap(),
        changes,
        &signers,
        SignatureRole::Root,
    )
}

/// A decision that changes nothing outside control: a principal with the
/// key `pair(seed)` and a grant to it.
fn grant(seed: u8) -> impl Fn(&mut Decision<'_>) {
    move |d| {
        let principal = d.create_principal(cluster::signing_key(&cluster::pair(seed)));
        d.create_grant(principal, vec![ControlPermission::Promote]);
    }
}

/// The replacement of the machine of the leader, principal 2, on the head.
fn replacement(
    engine: &Engine,
    incoming: &Ed25519KeyPair,
    effects: Option<[u8; 32]>,
) -> ControlChanges {
    cluster::changes(engine, |d| {
        d.replace_principal_key(2, cluster::signing_key(incoming));
        d.set_leader(2, engine.block_reference().unwrap());
        if let Some(effects) = effects {
            d.set_effects(effects);
        }
    })
}

fn material<'a>(pairs: Option<Vec<CustodianPair>>) -> ControlInput<'a> {
    ControlInput {
        nodes: vec![],
        leader: Some(LeaderMaterial {
            tls_key_fingerprint: [55; 32],
            wg_public_key: [56; 32],
            pairs,
        }),
        seal: None,
    }
}

#[test]
fn a_decision_opens_its_block_and_governs_the_rest_of_it() -> Result<()> {
    let mut c = cluster::default_cluster("control-opens");
    let worker = cluster::pair(2);
    let node = cluster::add_member(&mut c, 5, cluster::member_node(&worker, 2, true))?;
    let appoint = |d: &mut Decision<'_>| {
        let principal = d.create_principal(cluster::signing_key(&worker));
        d.create_standby(principal);
    };
    let drain = |(version, mut node): (u32, Node)| {
        node.unredacted.status = NodeLifecycleStatus::MemberDraining;
        Mutation::Update {
            entity: node.into(),
            version: version + 1,
        }
    };

    let founding = &c.log.blocks[0].writes[0];
    let h = &founding.header;
    assert_eq!(
        (h.operation_id, h.author_kind, h.author),
        (APPLY_CONTROL, AuthorKind::Root, 0)
    );
    assert!(h.session.is_none() && h.nonce.is_none() && founding.signature.is_none());
    assert_eq!(
        outline(founding),
        [(CONTROL_WRITE, Create, 1, 1), (NODE, Create, 1, 1)]
    );
    assert_eq!(
        stored(&c.engine, 1).1.unredacted.signing_key,
        cluster::node_key(&c.leader)
    );

    // A decision is the first write of its block. Before it the node of
    // the worker may drain.
    let free = drain(stored(&c.engine, node));
    c.engine.write(10, |w| fixture(w, vec![free]))?;
    let write = cluster::propose(&c, appoint);
    assert!(matches!(
        c.engine
            .apply_control(10, 2, write.clone(), cluster::no_input()),
        Err(Error::Busy)
    ));
    c.engine.discard();
    c.engine
        .submit_fixture(10, op(vec![create("default")]).at(10), |_, _| Ok(()))?;
    c.engine.commit(&mut c.log)?;
    let (_copy, mut follower) = follower(&mut c, "control-opens-follower");

    // The state it results in is published with the block, and governs
    // the writes that follow it in the block: the node of the new standby
    // stays an active member.
    c.engine.apply_control(11, 2, write, cluster::no_input())?;
    assert_eq!(c.engine.control().unwrap().control_seq, 1);
    assert_eq!(c.engine.write(11, |w| Ok(w.verified().control_seq))?, 2);
    let bound = stored_pending(&mut c.engine, node)?;
    assert_eq!((bound.0, bound.1.unredacted.principal_id), (3, Some(3)));
    let held = drain(bound);
    breaks(
        c.engine.write(11, |w| fixture(w, vec![held])),
        &law::NODE_CONTROL_MEMBER_ACTIVE,
    );
    c.engine
        .submit_fixture(11, op(vec![create("web")]).at(11), |_, _| Ok(()))?;
    let block = c.engine.commit(&mut c.log)?.unwrap();
    assert_eq!(c.engine.control().unwrap().control_seq, 2);
    assert_eq!(c.engine.bound_node(3), Some(node));

    let decision = &block.writes[0];
    let h = &decision.header;
    assert_eq!(
        (h.operation_id, h.author_kind, h.author, h.author_time),
        (APPLY_CONTROL, AuthorKind::Node, 1, 11)
    );
    assert!(h.session.is_none() && h.nonce.is_none() && decision.signature.is_none());
    assert_eq!(
        outline(decision),
        [(CONTROL_WRITE, Update, 1, 2), (NODE, Update, node, 3)]
    );
    assert!(block.writes.len() > 1);
    assert!(
        block.writes[1..]
            .iter()
            .all(|w| w.header.operation_id != APPLY_CONTROL)
    );

    // A replica refuses a decision by another author, a second decision in
    // the block and a decision that is not its first write.
    let id = c.engine.control().unwrap().cluster_id;
    let mut other = block.clone();
    other.writes[0].header.author = node;
    denies(
        follower.verify_next(&other),
        &law::CONTROL_WRITE_APPLY_CONTROL,
    );
    let mut second = block.writes[0].clone();
    second.mutations.truncate(1);
    second.mutations[0].header.version = 3;
    let mut twice = block.clone();
    twice.writes.insert(1, second);
    let mut late = block.clone();
    late.writes.swap(0, 1);
    for misplaced in [twice, late] {
        for result in [
            follower.authenticate(&id, &misplaced),
            follower.verify_next(&misplaced),
        ] {
            breaks(result, &law::BLOCK_BLOCK_CONTROL_BOUNDARY);
        }
    }
    // The decision is the first mutation of its write and of no other.
    let mut again = block.writes[0].mutations[0].clone();
    again.header.version = 3;
    let mut copied = block.clone();
    copied.writes[1].mutations.push(again);
    let mut absent = block.clone();
    absent.writes[0].mutations.remove(0);
    for misplaced in [copied, absent] {
        for result in [
            follower.authenticate(&id, &misplaced),
            follower.verify_next(&misplaced),
        ] {
            breaks(result, &law::BLOCK_BLOCK_APPLY_CONTROL);
        }
    }
    follow(&mut follower, &c, &block)
}

/// The node as the block being built holds it.
fn stored_pending(engine: &mut Engine, id: u64) -> Result<(u32, Node)> {
    let now = engine.pending_time().unwrap();
    engine.write(now, |w| {
        let version = w.latest::<Node>(id)?.unwrap();
        Ok((
            version.metadata.authorship.version.0,
            version.value.unwrap(),
        ))
    })
}

#[test]
fn a_policy_only_decision_keeps_the_leadership_epoch() -> Result<()> {
    let mut c = cluster::default_cluster("control-epoch");
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut follower) = follower(&mut c, "control-epoch-follower");

    let write = cluster::propose(&c, grant(9));
    for control_seq in [1, 3] {
        assert!(matches!(
            c.engine
                .apply_control(10, control_seq, write.clone(), cluster::no_input()),
            Err(Error::Stale)
        ));
    }
    c.engine
        .apply_control(10, 2, write.clone(), cluster::no_input())?;
    let block = c.engine.commit(&mut c.log)?.unwrap();
    assert_eq!((block.epoch, c.engine.epoch()), (1, 1));
    let control = c.engine.control().unwrap();
    assert_eq!(control.control_seq, 2);
    assert_eq!(::control::leadership_epoch(&control.state), 1);
    assert_eq!(outline(&block.writes[0]), [(CONTROL_WRITE, Update, 1, 2)]);
    // The decision on the state it was signed for does not apply again.
    assert!(matches!(
        c.engine.apply_control(11, 2, write, cluster::no_input()),
        Err(Error::Stale)
    ));
    let mut ahead = block.clone();
    ahead.epoch = 2;
    breaks(
        follower.authenticate(&id, &ahead),
        &law::BLOCK_BLOCK_CONTROL_BOUNDARY,
    );
    follow(&mut follower, &c, &block)?;

    // A change of leader names the exact head.
    let incoming = cluster::pair(5);
    let effects = c.engine.control_effects(
        &replacement(&c.engine, &incoming, None),
        &mut material(None),
    )?;
    let head = c.engine.block_reference().unwrap();
    let older = cluster::resuming(
        replacement(&c.engine, &incoming, Some(effects)),
        BlockReference {
            block_seq: head.block_seq - 1,
            ..head.clone()
        },
    );
    breaks(
        c.engine
            .apply_control(20, 3, signed(&c, older), material(None)),
        &law::CONTROL_WRITE_LEADERSHIP,
    );

    // Its block is the first of the next epoch.
    let write = signed(&c, replacement(&c.engine, &incoming, Some(effects)));
    c.engine.apply_control(20, 3, write, material(None))?;
    c.log.signer = Some((id, cluster::pair(5)));
    let block = c.engine.commit(&mut c.log)?.unwrap();
    assert_eq!((block.epoch, c.engine.epoch()), (2, 2));
    assert_eq!(
        ::control::leadership_epoch(&c.engine.control().unwrap().state),
        2
    );
    let mut behind = block.clone();
    behind.epoch = 1;
    breaks(
        follower.authenticate(&id, &behind),
        &law::BLOCK_BLOCK_CONTROL_BOUNDARY,
    );
    follow(&mut follower, &c, &block)?;

    // The epoch stays for the blocks and the decisions that follow.
    let block = cluster::decide(&mut c, 30, grant(10), cluster::no_input())?;
    assert_eq!((block.epoch, c.engine.epoch()), (2, 2));
    follow(&mut follower, &c, &block)
}

#[test]
fn a_linked_key_change_rekeys_the_bound_node_in_the_same_write() -> Result<()> {
    let mut c = cluster::default_cluster("control-rekey");
    let worker = cluster::pair(2);
    let node = cluster::add_member(&mut c, 10, cluster::member_node(&worker, 2, true))?;
    let mut principal = 0;
    cluster::decide(
        &mut c,
        11,
        |d| principal = d.create_principal(cluster::signing_key(&worker)),
        cluster::no_input(),
    )?;
    assert_eq!(c.engine.bound_node(principal), Some(node));
    let (version, _) = stored(&c.engine, node);
    let other = cluster::pair(3);
    cluster::add_member(&mut c, 11, cluster::member_node(&other, 3, true))?;
    let (_copy, mut follower) = follower(&mut c, "control-rekey-follower");

    // The key of another member node is not free.
    let taken = cluster::signing_key(&other);
    breaks(
        cluster::decide(
            &mut c,
            12,
            |d| d.replace_principal_key(principal, taken),
            cluster::no_input(),
        ),
        &law::NODE_NODE_IDENTITY,
    );

    let next = cluster::pair(22);
    let block = cluster::decide(
        &mut c,
        12,
        |d| d.replace_principal_key(principal, cluster::signing_key(&next)),
        cluster::no_input(),
    )?;
    assert_eq!(
        outline(&block.writes[0]),
        [
            (CONTROL_WRITE, Update, 1, 3),
            (NODE, Update, node, version + 1)
        ]
    );
    let (_, rekeyed) = stored(&c.engine, node);
    assert_eq!(rekeyed.unredacted.signing_key, cluster::node_key(&next));
    assert_eq!(rekeyed.unredacted.principal_id, Some(principal));
    assert_eq!(c.engine.bound_node(principal), Some(node));

    // The decision and the node change together or not at all.
    let mut partial = block.clone();
    partial.writes[0].mutations.pop();
    breaks(
        follower.verify_next(&partial),
        &law::CONTROL_EFFECTS_COMPLETE,
    );
    follow(&mut follower, &c, &block)
}

fn replaces(trust: WriteTrust) -> Result<()> {
    let name = format!("control-replacement-{trust:?}");
    let mut c = cluster::trusting(&name, trust);
    let id = c.engine.control().unwrap().cluster_id;
    let mut reporting = stored_node();
    reporting.redacted.reported.key_material = Some(KeyMaterialStatus {
        guard_keys: vec![1],
        private_keys: vec![],
        leader_shares: vec![],
        custodian_shares: vec![],
    });
    let report = Mutation::Update {
        entity: reporting.into(),
        version: 2,
    };
    c.engine.write(5, |w| fixture(w, vec![report]))?;
    c.engine.commit(&mut c.log)?;
    let (_copy, mut follower) = follower(&mut c, &format!("{name}-follower"));

    let incoming = cluster::pair(5);
    let effects = c.engine.control_effects(
        &replacement(&c.engine, &incoming, None),
        &mut material(None),
    )?;
    let wrong = signed(&c, replacement(&c.engine, &incoming, Some([1; 32])));
    breaks(
        c.engine.apply_control(40, 2, wrong, material(None)),
        &law::CONTROL_WRITE_EFFECTS,
    );
    let write = signed(&c, replacement(&c.engine, &incoming, Some(effects)));
    breaks(
        c.engine
            .apply_control(40, 2, write.clone(), cluster::no_input()),
        &law::CONTROL_EFFECTS_LEADER_REPLACEMENT,
    );

    // The outgoing machine cannot seal the block.
    c.engine
        .apply_control(40, 2, write.clone(), material(None))?;
    assert!(matches!(c.engine.commit(&mut c.log), Err(Error::Denied)));
    assert_eq!(c.engine.control().unwrap().control_seq, 1);
    assert_eq!(c.engine.head().unwrap().block_seq.0, 2);

    // The replacement stays alone in the block that the leader builds.
    c.engine.apply_control(40, 2, write, material(None))?;
    assert!(matches!(
        c.engine
            .submit_fixture(40, op(vec![create("crowd")]).at(40), |_, _| Ok(())),
        Err(Error::Busy)
    ));
    assert!(matches!(c.engine.wake(40), Err(Error::Busy)));
    c.log.signer = Some((id, cluster::pair(5)));
    let block = c.engine.commit(&mut c.log)?.unwrap();
    assert_eq!((block.epoch, c.engine.epoch()), (2, 2));
    assert!(crate::control::replaces_leader(&block));
    assert_eq!(block.writes.len(), 1);
    assert_eq!(
        outline(&block.writes[0]),
        [(CONTROL_WRITE, Update, 1, 2), (NODE, Update, 1, 3)]
    );
    let hashes: Vec<_> = block.writes[0].mutations[1..]
        .iter()
        .map(datamodel::block_codec::mutation_hash)
        .collect();
    assert_eq!(::control::effects_commitment(&hashes), effects);
    let reference = crate::control::reference(block.block_seq.0, &block.seal);
    let control = c.engine.control().unwrap();
    crate::control::verify_seal(control, 2, &reference, true, &block.seal.signature)?;

    let (_, replaced) = stored(&c.engine, 1);
    let node = &replaced.unredacted;
    assert_eq!(node.signing_key, cluster::node_key(&incoming));
    assert_eq!(node.reported.tls_key_fingerprint, [55; 32]);
    assert_eq!(node.reported.wg_public_key, [56; 32]);
    assert_eq!(node.principal_id, Some(2));
    assert_eq!(replaced.redacted.reported.key_material, None);
    assert_eq!(c.engine.leader_node(), 1);

    // A replica takes the replacement alone in its block, sealed by the
    // incoming key.
    let mut crowded = block.clone();
    crowded.writes.push(c.log.blocks[1].writes[0].clone());
    assert!(matches!(
        follower.authenticate(&id, &crowded),
        Err(Error::Law(&law::BLOCK_BLOCK_CONTROL_BOUNDARY))
    ));
    let mut unsigned = block.clone();
    unsigned.seal.signature.clear();
    assert!(matches!(
        follower.authenticate(&id, &unsigned),
        Err(Error::Denied)
    ));
    let mut other = block.clone();
    other.writes[0].mutations.pop();
    breaks(
        follower.verify_next(&other),
        &law::CONTROL_EFFECTS_LEADER_REPLACEMENT,
    );
    follow(&mut follower, &c, &block)?;

    // The incoming machine leads the epoch that its block opened.
    c.engine
        .submit_fixture(41, op(vec![create("after")]).at(41), |_, _| Ok(()))?;
    let block = c.engine.commit(&mut c.log)?.unwrap();
    assert_eq!(block.epoch, 2);
    assert_eq!(
        block.seal.signature.is_empty(),
        trust == WriteTrust::TrustedLeader
    );
    Ok(())
}

/// A cluster under Tdh2a whose leader scope has a key that the leader
/// minted, and so one live pair, with the shares of that key.
fn shared(name: &str) -> Result<(Cluster, LeaderScope)> {
    let suite = CustodySuite::Tdh2a;
    let (file, mut engine) = cluster::blank(name);
    let mut bundle = cluster::bundle(&[&cluster::pair(200)], 1);
    bundle.custody = root_bundle().custody;
    bundle.guard = root_bundle().guard;
    let founding = cluster::founding(bundle, &cluster::pair(1), WriteTrust::TrustedLeader);
    let genesis = ::control::genesis(&founding.changes(), &[]).unwrap();
    let mut log = cluster::signed_log(&founding, cluster::pair(1));
    cluster::found_engine(&mut engine, &founding, vec![node()])?;
    let mut settings = config();
    settings.unredacted.custody_suite = suite;
    engine.provision_settings(0, settings)?;
    let scope = LeaderScope::found(&mut engine, 0, &genesis, suite, &cluster::pair(1))?;
    engine.commit(&mut log)?;
    let cluster = Cluster {
        file,
        engine,
        log,
        signers: vec![Signer {
            id: 1,
            key: cluster::pair(200),
        }],
        leader: cluster::pair(1),
    };
    Ok((cluster, scope))
}

/// A fresh sharing of the pair of `shared`, proven under a control head.
fn reshared(c: &Cluster, scope: &LeaderScope, head: [u8; 32]) -> Result<CustodianPair> {
    use datamodel::custody::{Holder, Scope};
    let suite = CustodySuite::Tdh2a;
    let key = c
        .engine
        .records::<CustodialKey>()?
        .into_iter()
        .find(|k| k.scope() == Scope::Leader)
        .unwrap();
    let context = datamodel::protocols::CustodyKeyContext {
        cluster: c.engine.control().unwrap().cluster_id,
        suite,
        key,
    };
    let share = |at: usize| ::custody::Share::restore(suite, &scope.shares[at].material()).unwrap();
    let (custodian, leader) = share(0).refresh(share(1)).unwrap();
    Ok(leader
        .initial_record(&custodian, &context, Holder::LeaderAndStandbys, head)
        .unwrap())
}

/// Under Tdh2a the incoming machine brings a fresh sharing of every pair.
fn replaces_with_fresh_pairs() -> Result<()> {
    let (mut c, scope) = shared("control-replacement-pairs")?;
    cluster::decide(&mut c, 30, grant(9), cluster::no_input())?;
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut follower) = follower(&mut c, "control-replacement-pairs-follower");

    let live = c.engine.records::<CustodianPair>()?;
    assert_eq!(live.len(), 1);
    let (version, _) = stored(&c.engine, 1);
    let fresh = reshared(&c, &scope, c.engine.control().unwrap().control_head)?;
    assert_ne!(fresh.leader_point, live[0].leader_point);

    let incoming = cluster::pair(5);
    let pairs = || Some(vec![fresh.clone()]);
    let effects = c.engine.control_effects(
        &replacement(&c.engine, &incoming, None),
        &mut material(pairs()),
    )?;
    // The commitment covers the pairs: the same decision without them
    // states other effects.
    let write = signed(&c, replacement(&c.engine, &incoming, Some(effects)));
    breaks(
        c.engine.apply_control(40, 3, write.clone(), material(None)),
        &law::CONTROL_WRITE_EFFECTS,
    );
    c.engine.apply_control(40, 3, write, material(pairs()))?;
    c.log.signer = Some((id, cluster::pair(5)));
    let block = c.engine.commit(&mut c.log)?.unwrap();
    let next = live[0].id + 1;
    assert_eq!(
        outline(&block.writes[0]),
        [
            (CONTROL_WRITE, Update, 1, 3),
            (NODE, Update, 1, version + 1),
            (CUSTODIAN_PAIR, Delete, live[0].id, 2),
            (CUSTODIAN_PAIR, Create, next, 1),
        ]
    );
    assert_eq!(
        c.engine.records::<CustodianPair>()?,
        [CustodianPair { id: next, ..fresh }]
    );
    let honest = &c.log.blocks[..c.log.blocks.len() - 1];
    redacted(honest, &block)?;
    follow(&mut follower, &c, &block)
}

#[test]
fn a_leader_replacement_commits_to_its_effects() -> Result<()> {
    replaces(WriteTrust::TrustedLeader)?;
    replaces(WriteTrust::VerifiedWrites)?;
    replaces_with_fresh_pairs()
}

fn promotes(trust: WriteTrust) -> Result<()> {
    use crate::replica::{Replication, Standby};
    use datamodel::protocols::messages::Connect;
    use std::sync::{Arc, mpsc};

    let leader_dir = appender::Directory::new(&format!("promotion-{trust:?}-leader"));
    let standby_dir = appender::Directory::new(&format!("promotion-{trust:?}-standby"));
    let (leader, standby_key) = (cluster::pair(1), cluster::pair(2));
    let root = Signer {
        id: 1,
        key: cluster::pair(200),
    };
    let grantee = Signer {
        id: 4,
        key: cluster::pair(9),
    };
    let mut founding = cluster::default_founding(trust);
    founding.standbys = vec![cluster::signing_key(&standby_key)];
    let id = ::control::genesis(&founding.changes(), &[])
        .unwrap()
        .cluster_id;
    let seal = |key: &Ed25519KeyPair, p: &Proposal| -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(
            key.sign(&p.seal_digest(&id)).as_ref().to_vec(),
        ))
    };
    let receipt = |digest: &[u8; 32]| NonEmptyBytes(standby_key.sign(digest).as_ref().to_vec());

    // Principal 2 leads on node 1 and principal 3 stands by on the
    // control-only node 2.
    let (log, leader_thread) = leader_dir.start()?;
    let fence = log.reader.clone();
    let mut writer = Committer::<()>::new(log);
    writer.attach(id, leader_dir.engine(1)?, |_, _| unreachable!())?;
    let nodes = vec![
        cluster::member_node(&standby_key, 2, false),
        cluster::leader_node(&leader, true),
    ];
    writer.run(
        id,
        |e| cluster::found_engine(e, &founding, nodes),
        |p| seal(&leader, p),
    )?;
    let first = writer.wait()?.unwrap().block;
    let e = writer.ready(&id).unwrap();
    assert_eq!((e.leader_node(), e.bound_node(3)), (1, Some(2)));

    let (log, standby_thread) = standby_dir.start()?;
    let mut standby = Standby::open(id, 2, standby_dir.engine(1)?, log)?;
    standby.receive(Connect::Full(Arc::new(first.clone())))?;
    assert!(standby.engine().control() == writer.ready(&id).unwrap().control());

    // The standby is the durability peer of the leader. The root gives a
    // principal the permission to promote.
    let (sender, replicated) = mpsc::channel();
    writer.require_replica(id, Replication { node: 2, sender })?;
    let decide = |e: &mut Engine| {
        let changes = cluster::changes(e, |d| {
            let principal = d.create_principal(cluster::signing_key(&grantee.key));
            assert_eq!(principal, grantee.id);
            d.create_grant(principal, vec![ControlPermission::Promote]);
        });
        let write = cluster::sign(e.control().unwrap(), changes, &[&root], SignatureRole::Root);
        e.apply_control(10, 2, write, cluster::no_input())
    };
    writer.run(id, decide, |p| seal(&leader, p))?;
    let done = loop {
        if let Some(done) = writer.try_accept()? {
            break done;
        }
        if let Ok(replicate) = replicated.try_recv() {
            replicate.persist(&mut standby, receipt);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert_eq!(done.block.block_seq.0, 2);
    assert!(standby.engine().control() == writer.ready(&id).unwrap().control());

    // The standby proposes its promotion from the block it has.
    let proposal = standby.proposal()?;
    assert_eq!(proposal.control_seq.0, 3);
    let current = writer.ready(&id).unwrap();
    let control = current.control().unwrap();
    crate::control::verify_proposal(control, current.epoch(), &proposal)?;
    let by = |signer: &Signer, changes: &ControlChanges| {
        cluster::sign(control, changes.clone(), &[signer], SignatureRole::Grantee)
    };
    let write = by(&grantee, &proposal.changes);

    // A proposal on an older head is refused: under verified writes by the
    // seal it carries, and in both modes where the old leader retires.
    let mut older = proposal.clone();
    older.changes = cluster::resuming(
        older.changes,
        crate::control::reference(first.block_seq.0, &first.seal),
    );
    if trust == WriteTrust::VerifiedWrites {
        assert!(matches!(
            crate::control::verify_proposal(control, current.epoch(), &older),
            Err(Error::Denied)
        ));
    }
    let stale = by(&grantee, &older.changes);
    // A decision that opens no epoch is no handover.
    let other = cluster::changes(current, grant(10));
    let staying = ControlProposal {
        changes: other.clone(),
        ..proposal.clone()
    };
    breaks(
        crate::control::verify_proposal(control, current.epoch(), &staying),
        &law::CONTROL_WRITE_LEADERSHIP,
    );
    let staying = cluster::sign(control, other, &[&root], SignatureRole::Root);
    let ungranted = by(
        &Signer {
            id: 3,
            key: cluster::pair(2),
        },
        &proposal.changes,
    );
    for refused in [&stale, &staying] {
        breaks(
            writer.retire(id, 3, refused),
            &law::CONTROL_WRITE_LEADERSHIP,
        );
    }
    denies(
        writer.retire(id, 3, &ungranted),
        &law::CONTROL_WRITE_GRANTEE_NEEDS_GRANT,
    );
    assert!(matches!(writer.retire(id, 2, &write), Err(Error::Stale)));
    assert!(!fence.fenced(&id, 1)?);

    // The old leader retires on the accepted decision: its epoch is fenced
    // in its log and it admits no write.
    let mut retired = writer.retire(id, 3, &write)?;
    assert!(fence.fenced(&id, 1)?);
    assert_eq!(retired.control().unwrap().control_seq, 2);
    assert!(matches!(
        retired.submit_fixture(15, op(vec![create("late")]).at(15), |_, _| Ok(())),
        Err(Error::Unavailable)
    ));

    // The standby commits the decision alone as the first block of the
    // next epoch, and then leads on its node.
    let mut promoted = standby.promote(write, 20, receipt)?;
    let head = promoted.head().unwrap().clone();
    assert_eq!((head.block_seq.0, head.epoch), (3, 2));
    assert_eq!(
        head.seal.signature.is_empty(),
        trust == WriteTrust::TrustedLeader
    );
    let promoted_control = promoted.control().unwrap().clone();
    let state = &promoted_control.state;
    assert_eq!(promoted_control.control_seq, 3);
    assert_eq!(::control::leader(state).id, 3);
    assert_eq!(::control::leadership_epoch(state), 2);
    assert_eq!(
        state.leader_assignment.value.resume_from,
        Some(crate::control::reference(2, &done.block.seal))
    );
    assert!(::control::standby_assignment(state, 2).is_some());
    assert!(::control::standby_assignment(state, 3).is_none());
    assert_eq!(
        (promoted.leader_node(), promoted.bound_node(2)),
        (2, Some(1))
    );
    assert!(matches!(
        promoted.start_primary(1, 2, 21),
        Err(Error::Denied)
    ));
    assert!(matches!(
        promoted.start_primary(2, 1, 21),
        Err(Error::Denied)
    ));
    promoted.start_primary(2, 2, 21)?;
    assert_eq!(promoted.epoch(), 2);

    drop((promoted, retired, writer));
    leader_thread.join().unwrap();
    standby_thread.join().unwrap();
    Ok(())
}

#[test]
fn a_standby_promotes_from_the_exact_head() -> Result<()> {
    promotes(WriteTrust::TrustedLeader)?;
    promotes(WriteTrust::VerifiedWrites)
}

/// A new principal with a key, appointed as a standby.
fn appoint<'a>(
    principal: &'a mut u32,
    key: &'a Ed25519KeyPair,
) -> impl FnOnce(&mut Decision<'_>) + 'a {
    move |d| {
        *principal = d.create_principal(cluster::signing_key(key));
        d.create_standby(*principal);
    }
}

#[test]
fn a_standby_principal_admits_a_control_only_node_and_leaves_with_a_rotation() -> Result<()> {
    use datamodel::custody::Scope;
    let mut c = cluster::default_cluster("control-standby");
    // The leader scope has a key, so that a departure reserves its next epoch.
    let key = c.engine.bootstrap_cluster(5)?;
    c.engine.write(5, |w| establish_key(w, key.id))?;
    c.engine.commit(&mut c.log)?;
    let (_copy, mut follower) = follower(&mut c, "control-standby-follower");

    let standby = cluster::pair(2);
    let mut principal = 0;
    let admitted = |worker| ControlInput {
        nodes: vec![cluster::member_node(&standby, 2, worker)],
        leader: None,
        seal: None,
    };
    // The host supplies the node, which has no capability.
    for input in [cluster::no_input(), admitted(true)] {
        breaks(
            cluster::decide(&mut c, 10, appoint(&mut principal, &standby), input),
            &law::CONTROL_EFFECTS_ADMIT_NODE,
        );
    }
    let block = cluster::decide(
        &mut c,
        10,
        appoint(&mut principal, &standby),
        admitted(false),
    )?;
    assert_eq!(
        outline(&block.writes[0]),
        [(CONTROL_WRITE, Update, 1, 2), (NODE, Create, 2, 1)]
    );
    let (_, node) = stored(&c.engine, 2);
    assert_eq!(node.unredacted.status, NodeLifecycleStatus::MemberActive);
    assert_eq!(node.unredacted.capabilities, NodeCapabilities::of(false));
    assert_eq!(node.unredacted.principal_id, Some(principal));
    assert_eq!(c.engine.bound_node(principal), Some(2));
    follow(&mut follower, &c, &block)?;

    // While it stands by its node is not evicted.
    let mut evicted = node.clone();
    evicted.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    let evict = op(vec![Mutation::Update {
        entity: evicted.into(),
        version: 2,
    }]);
    breaks(
        c.engine.submit_fixture(15, evict.at(15), |_, _| Ok(())),
        &law::NODE_EVICTION_NEEDS_NO_APPOINTMENT,
    );

    // It leaves: the same write reserves the next guard version and the
    // next epoch of the leader scope, and evicts its node.
    let block = cluster::decide(
        &mut c,
        20,
        |d| d.delete_standby(principal),
        cluster::no_input(),
    )?;
    assert_eq!(
        outline(&block.writes[0]),
        [
            (CONTROL_WRITE, Update, 1, 3),
            (GUARD_KEY, Create, 2, 1),
            (CUSTODIAL_KEY, Create, key.id + 1, 1),
            (NODE, Update, 2, 2),
        ]
    );
    let guard = c.engine.latest::<GuardKey>(2)?.unwrap().value.unwrap();
    assert_eq!((guard.version, guard.commitment), (PositiveU32(2), None));
    let next = c.engine.latest::<CustodialKey>(key.id + 1)?.unwrap();
    let next = next.value.unwrap();
    assert_eq!((next.scope(), next.epoch), (Scope::Leader, PositiveU64(2)));
    assert!(next.public_key().is_none());
    let (_, node) = stored(&c.engine, 2);
    assert_eq!(node.unredacted.status, NodeLifecycleStatus::MemberEvicted);
    assert_eq!(node.unredacted.principal_id, None);
    assert_eq!(c.engine.bound_node(principal), None);
    let mut partial = block.clone();
    partial.writes[0].mutations.pop();
    breaks(
        follower.verify_next(&partial),
        &law::CONTROL_EFFECTS_COMPLETE,
    );
    follow(&mut follower, &c, &block)
}

#[test]
fn a_principal_binds_one_node_and_holds_it_while_appointed() -> Result<()> {
    let mut c = cluster::default_cluster("control-binding");
    let worker = cluster::pair(2);
    let node = cluster::add_member(&mut c, 10, cluster::member_node(&worker, 2, true))?;
    assert_eq!(stored(&c.engine, node).1.unredacted.principal_id, None);
    let (_copy, mut follower) = follower(&mut c, "control-binding-follower");

    // A principal with the key of a member node is bound to it in the
    // write of the decision.
    let mut principal = 0;
    let block = cluster::decide(
        &mut c,
        11,
        |d| {
            principal = d.create_principal(cluster::signing_key(&worker));
            d.create_entitlement(
                principal,
                vec![Selector::AllSpaces(datamodel::control::AllSpaces {})],
            );
        },
        cluster::no_input(),
    )?;
    assert_eq!(
        outline(&block.writes[0]),
        [(CONTROL_WRITE, Update, 1, 2), (NODE, Update, node, 3)]
    );
    assert_eq!(c.engine.bound_node(principal), Some(node));
    let (_, bound) = stored(&c.engine, node);
    assert_eq!(bound.unredacted.principal_id, Some(principal));
    follow(&mut follower, &c, &block)?;

    // A node that is accepted with the key of a principal is bound then.
    let later = cluster::pair(3);
    let mut second = 0;
    let block = cluster::decide(
        &mut c,
        12,
        |d| second = d.create_principal(cluster::signing_key(&later)),
        cluster::no_input(),
    )?;
    assert_eq!(outline(&block.writes[0]), [(CONTROL_WRITE, Update, 1, 3)]);
    assert_eq!(c.engine.bound_node(second), None);
    let accepted = cluster::add_member(&mut c, 13, cluster::member_node(&later, 3, true))?;
    assert_eq!(c.engine.bound_node(second), Some(accepted));
    assert_eq!(
        stored(&c.engine, accepted).1.unredacted.principal_id,
        Some(second)
    );

    // A principal has one node.
    let mut twin = cluster::member_node(&later, 4, true);
    twin.unredacted.operator.name = Label("twin".into());
    breaks(
        cluster::add_member(&mut c, 14, twin),
        &law::NODE_ONE_NODE_PER_PRINCIPAL,
    );
    c.engine.discard();

    // The node of a principal with an entitlement is not evicted.
    let evict = |engine: &mut Engine, now: i64| {
        let (version, mut evicted) = stored(engine, node);
        evicted.unredacted.status = NodeLifecycleStatus::MemberEvicted;
        let change = op(vec![Mutation::Update {
            entity: evicted.into(),
            version: version + 1,
        }]);
        engine.submit_fixture(now, change.at(now), |_, _| Ok(()))
    };
    breaks(
        evict(&mut c.engine, 15),
        &law::NODE_EVICTION_NEEDS_NO_APPOINTMENT,
    );

    // The node loses its principal with the decision that deletes it, and
    // may then be evicted.
    let block = cluster::decide(
        &mut c,
        20,
        |d| {
            d.delete_entitlement(principal);
            d.delete_principal(principal);
        },
        cluster::no_input(),
    )?;
    assert_eq!(
        outline(&block.writes[0]),
        [(CONTROL_WRITE, Update, 1, 4), (NODE, Update, node, 4)]
    );
    assert_eq!(c.engine.bound_node(principal), None);
    let (_, unbound) = stored(&c.engine, node);
    assert_eq!(unbound.unredacted.principal_id, None);
    assert_eq!(unbound.unredacted.status, NodeLifecycleStatus::MemberActive);
    evict(&mut c.engine, 21)?;
    c.engine.commit(&mut c.log)?;
    assert_eq!(
        stored(&c.engine, node).1.unredacted.status,
        NodeLifecycleStatus::MemberEvicted
    );
    Ok(())
}

#[test]
fn a_trust_upgrade_revokes_temporary_keys_in_the_control_write() -> Result<()> {
    let mut c = cluster::default_cluster("control-trust");
    let id = c.engine.control().unwrap().cluster_id;
    let public = |seed| -> [u8; 32] {
        cluster::pair(seed)
            .public_key()
            .as_ref()
            .try_into()
            .unwrap()
    };
    let mut user = invites::invited("admin");
    user.unredacted.id = 1;
    user.unredacted.status = UserStatus::Active;
    user.unredacted.invite = None;
    let credential = UserKey {
        id: 1,
        user_id: 1,
        material: UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: public(5),
        }),
        status: UserKeyStatus::Active,
        label: String::new(),
    };
    let key = UserSigningKey {
        id: 1,
        user_id: 1,
        user_key_id: 1,
        public_key: public(6),
        lifetime: 976,
        status: UserSigningKeyStatus::Active,
    };
    let records = vec![
        Mutation::Create(user.into()),
        Mutation::Create(credential.into()),
        Mutation::Create(key.clone().into()),
    ];
    c.engine.write(10, |w| fixture(w, records))?;
    c.engine.commit(&mut c.log)?;
    let (_copy, mut follower) = follower(&mut c, "control-trust-follower");

    // A trusted leader states a write of a node without a signature, and
    // a replica takes a block with an unsigned write of a user.
    let stated = |name: &str, at: i64| {
        let mut write = op(vec![create(name)]).at(at);
        write.header.author_kind = AuthorKind::Node;
        write.header.author = 1;
        write
    };
    c.engine.fixture_unsigned = false;
    c.engine
        .submit_fixture(11, stated("stated", 11), |_, _| Ok(()))?;
    c.engine.fixture_unsigned = true;
    c.engine
        .submit_fixture(11, op(vec![create("unsigned")]).at(11), |_, _| Ok(()))?;
    let block = c.engine.commit(&mut c.log)?.unwrap();
    assert!(block.seal.signature.is_empty());
    follow(&mut follower, &c, &block)?;

    // The upgrade revokes the signing key in its own write, and the block
    // is sealed under the policy it sets.
    let block = cluster::decide(
        &mut c,
        30,
        |d| d.set_verification_policy(cluster::policy(WriteTrust::VerifiedWrites)),
        cluster::no_input(),
    )?;
    assert_eq!(
        outline(&block.writes[0]),
        [
            (CONTROL_WRITE, Update, 1, 2),
            (USER_SIGNING_KEY, Update, 1, 2)
        ]
    );
    let revoked = c.engine.latest::<UserSigningKey>(1)?.unwrap();
    assert_eq!(
        revoked.value.unwrap(),
        UserSigningKey {
            status: UserSigningKeyStatus::Revoked,
            ..key
        }
    );
    let reference = crate::control::reference(block.block_seq.0, &block.seal);
    let control = c.engine.control().unwrap();
    crate::control::verify_seal(control, 1, &reference, false, &block.seal.signature)?;
    assert!(!block.seal.signature.is_empty());
    let mut partial = block.clone();
    partial.writes[0].mutations.pop();
    breaks(
        follower.verify_next(&partial),
        &law::CONTROL_EFFECTS_COMPLETE,
    );
    let mut unsealed = block.clone();
    unsealed.seal.signature.clear();
    assert!(matches!(
        follower.authenticate(&id, &unsealed),
        Err(Error::Denied)
    ));
    follow(&mut follower, &c, &block)?;

    // Unsigned writes refuse after it, on the leader and on a replica.
    c.engine.fixture_unsigned = false;
    assert!(matches!(
        c.engine
            .submit_fixture(31, stated("late", 31), |_, _| Ok(())),
        Err(Error::Denied)
    ));
    c.engine.fixture_unsigned = true;
    c.engine
        .submit_fixture(31, op(vec![create("late")]).at(31), |_, _| Ok(()))?;
    let block = c.engine.commit(&mut c.log)?.unwrap();
    assert!(matches!(
        follower.authenticate(&id, &block),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn the_cluster_ca_and_its_secrets_change_in_one_control_write() -> Result<()> {
    use crate::cluster::Slot;
    let mut c = cluster::default_cluster("control-ca");
    found_unopened(&mut c.engine, 10)?;
    c.engine.commit(&mut c.log)?;
    let (_copy, mut follower) = follower(&mut c, "control-ca-follower");

    let slots = [
        Slot::CaCert,
        Slot::CaKey,
        Slot::PrimaryCert,
        Slot::PrimaryKey,
    ];
    let mut before = Vec::new();
    for slot in slots {
        before.push(c.engine.cluster_secret(slot)?);
    }
    let workload = c.engine.cluster_secret(Slot::WorkloadCaCert)?;
    let fresh = |id: u64| CustodialSealed {
        encrypted_value: NonEmptyBytes(vec![id as u8 + 100; 64]),
        ..before[0].1.clone()
    };
    let change = |d: &mut Decision<'_>| d.set_ca_fingerprint([10; 32]);

    // The host supplies the seals exactly when the decision changes the CA,
    // and each seal is another one than the secret holds.
    breaks(
        cluster::decide(&mut c, 20, change, cluster::no_input()),
        &law::CONTROL_EFFECTS_CLUSTER_CA,
    );
    let mut seal = |_: Slot, id: u64| -> Result<CustodialSealed> { Ok(fresh(id)) };
    let supplied = ControlInput {
        nodes: vec![],
        leader: None,
        seal: Some(&mut seal),
    };
    breaks(
        cluster::decide(&mut c, 20, grant(9), supplied),
        &law::CONTROL_EFFECTS_CLUSTER_CA,
    );
    let mut same = |_: Slot, _: u64| -> Result<CustodialSealed> { Ok(before[0].1.clone()) };
    let supplied = ControlInput {
        nodes: vec![],
        leader: None,
        seal: Some(&mut same),
    };
    breaks(
        cluster::decide(&mut c, 20, change, supplied),
        &law::CONTROL_EFFECTS_CLUSTER_CA,
    );

    let supplied = ControlInput {
        nodes: vec![],
        leader: None,
        seal: Some(&mut seal),
    };
    let block = cluster::decide(&mut c, 20, change, supplied)?;
    let mut expected = vec![(CONTROL_WRITE, Update, 1, 2)];
    expected.extend(before.iter().map(|(id, _)| (SECRET, Update, *id, 2)));
    assert_eq!(outline(&block.writes[0]), expected);
    for (slot, (id, old)) in slots.into_iter().zip(&before) {
        let (now, sealed) = c.engine.cluster_secret(slot)?;
        assert_eq!((now, &sealed), (*id, &fresh(*id)));
        assert_ne!(&sealed, old);
    }
    assert_eq!(c.engine.cluster_secret(Slot::WorkloadCaCert)?, workload);
    let state = &c.engine.control().unwrap().state;
    assert_eq!(
        state.cluster_identity.value.cluster_ca_fingerprint,
        [10; 32]
    );

    // A replica refuses the decision without one of its secrets.
    let mut partial = block.clone();
    partial.writes[0].mutations.pop();
    breaks(
        follower.verify_next(&partial),
        &law::CONTROL_EFFECTS_COMPLETE,
    );
    follow(&mut follower, &c, &block)
}

#[test]
fn control_state_follows_publication_and_reopens_by_replay() -> Result<()> {
    let Cluster {
        file,
        mut engine,
        mut log,
        signers,
        ..
    } = cluster::default_cluster("control-publication");
    let founded = engine.control().unwrap().clone();
    let signers: Vec<_> = signers.iter().collect();
    let write = cluster::sign(
        &founded,
        cluster::changes(&engine, grant(9)),
        &signers,
        SignatureRole::Root,
    );

    // A decision that is discarded, or whose block the log does not
    // acknowledge, leaves the control state where it was.
    engine.apply_control(10, 2, write.clone(), cluster::no_input())?;
    engine.discard();
    assert!(engine.control() == Some(&founded));
    log.fail = true;
    engine.apply_control(10, 2, write.clone(), cluster::no_input())?;
    assert!(matches!(engine.commit(&mut log), Err(Error::Log(_))));
    assert!(engine.control() == Some(&founded));
    assert!(matches!(
        engine.apply_control(11, 2, write.clone(), cluster::no_input()),
        Err(Error::RecoveryRequired)
    ));
    drop(engine);

    // The state file gives the state of its last block, and the tail of
    // the log the decision.
    let mut engine = file.reopen();
    assert!(engine.control() == Some(&founded));
    assert_eq!(engine.catch_up(&log.blocks)?, 1);
    let decided = engine.control().unwrap().clone();
    assert_eq!(decided.control_seq, 2);
    assert!(::control::grant(&decided.state, 3).is_some());
    engine.sync()?;
    engine.close()?;
    let mut engine = file.reopen();
    assert!(engine.control() == Some(&decided));
    assert_eq!(engine.control_block(2)?, 2);

    // A restated history states decisions that nothing authorised: the
    // control state follows the laws of their changes. A state file opens
    // only on decisions that its signers authorised.
    let restated = |write: ControlWrite, control_seq: u32, time: i64| WriteEvent {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            author_time: time,
            nonce: None,
            operation_id: APPLY_CONTROL,
        },
        mutations: vec![
            Mutation::Update {
                entity: write.into(),
                version: control_seq,
            }
            .into(),
        ],
        signature: None,
    };
    let third = cluster::sign(
        &decided,
        cluster::changes(&engine, grant(10)),
        &signers,
        SignatureRole::Root,
    );
    let block = engine.restate(1, 20, &[restated(third, 3, 20)])?;
    assert_eq!((block.block_seq.0, block.epoch), (3, 1));
    assert!(block.seal.signature.is_empty());
    let authorised = engine.control().unwrap().clone();
    assert_eq!(authorised.control_seq, 3);
    engine.sync()?;
    engine.close()?;
    let mut engine = file.reopen();
    assert!(engine.control() == Some(&authorised));

    let mut forged = cluster::sign(
        &authorised,
        cluster::changes(&engine, grant(11)),
        &signers,
        SignatureRole::Root,
    );
    forged.signatures[0].signature[0] ^= 1;
    engine.restate(1, 30, &[restated(forged, 4, 30)])?;
    assert_eq!(engine.control().unwrap().control_seq, 4);
    engine.sync()?;
    engine.close()?;
    denies(
        Engine::open(&file.0, PageSize::new(16384).unwrap()),
        &law::CONTROL_WRITE_VALID_SIGNATURES,
    );
    Ok(())
}

#[test]
fn a_checkpoint_rebuilt_by_replay_resumes_to_the_head() -> Result<()> {
    let mut c = cluster::default_cluster("control-checkpoint");
    cluster::decide(&mut c, 10, grant(9), cluster::no_input())?;
    c.engine
        .submit_fixture(15, op(vec![create("default")]).at(15), |_, _| Ok(()))?;
    c.engine.commit(&mut c.log)?;
    cluster::decide(&mut c, 20, grant(10), cluster::no_input())?;
    cluster::decide(
        &mut c,
        30,
        |d| d.update_grant(3, vec![ControlPermission::ManageStandbys]),
        cluster::no_input(),
    )?;
    let head = c.engine.control().unwrap().clone();
    assert_eq!(head.control_seq, 4);
    assert_eq!(
        [1, 2, 3, 4].map(|seq| c.engine.control_block(seq).unwrap()),
        [1, 2, 4, 5]
    );
    assert_eq!(c.engine.control_sequence(0)?.len(), 4);
    assert!(c.engine.control_sequence(4)?.is_empty());

    // A replica that replayed the log rebuilds the checkpoint of a decision.
    let path = std::env::temp_dir().join(format!(
        "engine-{}-control-checkpoint-replica.mat",
        std::process::id()
    ));
    let replica = Engine::rebuild(&path, PageSize::new(16384).unwrap(), &c.log.blocks)?;
    let _replica = File(path);
    assert!(replica.control() == Some(&head));

    for control_seq in 1..=4 {
        let block = &c.log.blocks[c.engine.control_block(control_seq)? as usize - 1];
        let reference = crate::control::reference(block.block_seq.0, &block.seal);
        let checkpoint = replica.control_checkpoint(control_seq, reference.clone())?;
        assert_eq!(
            checkpoint,
            c.engine
                .control_checkpoint(control_seq, reference.clone())?
        );
        assert_eq!(checkpoint.control_seq.0, control_seq);
        assert_eq!(checkpoint.block, reference);
        let digest = ::control::checkpoint_digest(&checkpoint);
        breaks(
            ::control::resume(checkpoint.clone(), &[7; 32]).map_err(Error::from),
            &law::CONTROL_CONTROL_CHECKPOINT_PINNED,
        );
        let mut altered = checkpoint.clone();
        altered.block.block_seq += 1;
        breaks(
            ::control::resume(altered, &digest).map_err(Error::from),
            &law::CONTROL_CONTROL_CHECKPOINT_PINNED,
        );

        // The decisions after it lead from the checkpoint to the head.
        let mut position = ::control::resume(checkpoint, &digest).map_err(Error::from)?;
        assert_eq!(position.control_seq, control_seq);
        let later = replica.control_sequence(control_seq)?;
        assert_eq!(later.len() as u32, 4 - control_seq);
        for write in later {
            position = ::control::accept(
                &position,
                position.control_seq + 1,
                &write.changes,
                &write.signatures,
                crate::control::verify_signing_key,
            )
            .map_err(Error::from)?;
        }
        assert!(position == head);
    }
    assert!(matches!(
        c.engine
            .control_checkpoint(5, c.engine.block_reference().unwrap()),
        Err(Error::Missing { .. })
    ));
    assert!(matches!(
        c.engine.control_block(5),
        Err(Error::Missing { .. })
    ));
    Ok(())
}

/// The next block of an engine with one write, sealed as a leader that
/// skips its own checks would seal it. Nothing is published.
fn unchecked(engine: &mut Engine, event: WriteEvent) -> Block {
    let epoch = engine.head().unwrap().epoch;
    sealed(engine, epoch, &[event], |_| {
        unreachable!("a trusted leader leaves the seal empty")
    })
}

fn sealed(
    engine: &mut Engine,
    epoch: u64,
    events: &[WriteEvent],
    sign: impl FnOnce(&Proposal) -> io::Result<NonEmptyBytes>,
) -> Block {
    let time = events[0].header.author_time;
    let mut open = engine.open_block(epoch, time).unwrap();
    for event in events {
        open.replay_event(event, crate::delta::Delta::default());
    }
    open.seal(sign).unwrap().block
}

#[derive(Debug, Clone, Copy)]
enum Opening {
    Promotion,
    Replacement,
}

fn new_space() -> Mutation {
    Mutation::Create(space(1, "team").into())
}

/// The status that the worker of a node reports, which no core frame holds.
fn node_status() -> Mutation {
    use datamodel::entities::reported::LogicalNodeReportedStatus;
    let status = NodeReportedStatus::from(LogicalNodeReportedStatus {
        node_id: 1,
        node_version: PositiveU32(1),
        missing_accounts: vec![],
        failures: Default::default(),
        proxy: None,
        runtime_versions: RuntimeVersions {
            containerd: Some(SoftwareVersion("1".into())),
            runc: None,
        },
        nvidia_driver_version: None,
        nvidia_container_toolkit_version: None,
    });
    Mutation::Create(status.into())
}

/// A core write and a reported-only write in blocks of their own.
fn ordinary_writes(c: &mut Cluster, now: i64) -> Result<[Block; 2]> {
    let mut commit = |change| -> Result<Block> {
        c.engine.write(now, |w| fixture(w, vec![change]))?;
        Ok(c.engine.commit(&mut c.log)?.unwrap())
    };
    Ok([commit(new_space())?, commit(node_status())?])
}

fn opens_alone(opening: Opening) -> Result<()> {
    let name = format!("control-alone-{opening:?}");
    let mut founding = cluster::default_founding(WriteTrust::TrustedLeader);
    founding.standbys = vec![cluster::signing_key(&cluster::pair(5))];
    let nodes = vec![
        cluster::member_node(&cluster::pair(5), 5, false),
        cluster::leader_node(&cluster::pair(1), true),
    ];
    let mut c = cluster::found_cluster(&name, &[200], &founding, 1, nodes);
    let id = c.engine.control().unwrap().cluster_id;
    let honest = c.log.blocks.clone();
    let (_replica, mut replica) = follower(&mut c, &format!("{name}-replica"));
    let (_dishonest, mut dishonest) = follower(&mut c, &format!("{name}-dishonest"));
    let (_incoming, incoming) = follower(&mut c, &format!("{name}-incoming"));
    c.engine = incoming;

    let head = c.engine.block_reference().unwrap();
    let (key, changes, input) = match opening {
        Opening::Promotion => {
            let changes = cluster::changes(&c.engine, |d| d.promote(3, head));
            (cluster::pair(5), changes, cluster::no_input())
        }
        Opening::Replacement => {
            let key = cluster::pair(6);
            let effects = c
                .engine
                .control_effects(&replacement(&c.engine, &key, None), &mut material(None))?;
            let changes = replacement(&c.engine, &key, Some(effects));
            (key, changes, material(None))
        }
    };
    assert_eq!(
        changes.effects.is_some(),
        matches!(opening, Opening::Replacement)
    );
    let write = signed(&c, changes);
    c.engine.apply_control(20, 2, write, input)?;
    let node = match opening {
        Opening::Promotion => 2,
        Opening::Replacement => 1,
    };
    // The writer role of the incoming leader admits nothing to the block.
    c.engine.scheduler = Some(crate::operators::scheduler::Scheduler {
        leader: node,
        epoch: 2,
        boot_seq: 1,
        released: Default::default(),
    });
    for change in [new_space(), node_status()] {
        assert!(matches!(
            c.engine.write(20, |w| fixture(w, vec![change])),
            Err(Error::Busy)
        ));
    }
    let seal = |p: &Proposal| {
        let signature = key.sign(&p.seal_digest(&id));
        Ok(NonEmptyBytes(signature.as_ref().to_vec()))
    };
    c.log.signer = Some((id, cluster::pair(if node == 2 { 5 } else { 6 })));
    let opened = c.engine.commit(&mut c.log)?.unwrap();
    assert_eq!((opened.epoch, opened.writes.len()), (2, 1));
    assert_eq!(c.engine.leader_node(), node);
    let [core, reported] = ordinary_writes(&mut c, 20)?;
    assert_eq!((core.epoch, reported.epoch), (2, 2));

    // The same writes in the block of the decision, sealed by the incoming
    // leader. No frame of the core branch holds the reported write.
    let decision = &opened.writes[0];
    let (core_write, reported_write) = (&core.writes[0], &reported.writes[0]);
    assert!(!reported_write.touches_core());
    for crowd in [
        vec![core_write],
        vec![reported_write],
        vec![core_write, reported_write],
    ] {
        let events: Vec<_> = std::iter::once(decision).chain(crowd).cloned().collect();
        let forged = sealed(&mut dishonest, 2, &events, seal);
        let law = &law::BLOCK_BLOCK_CONTROL_BOUNDARY;
        breaks(replica.authenticate(&id, &forged), law);
        breaks(replica.verify_next(&forged), law);
        breaks(redacted(&honest, &forged), law);
    }

    let mut before = honest;
    for block in [opened, core, reported] {
        redacted(&before, &block)?;
        replica.authenticate(&id, &block)?;
        replica.verify_next(&block)?;
        replica.replay(&block)?;
        before.push(block);
    }
    assert!(replica.head() == c.engine.head());
    assert!(replica.control() == c.engine.control());
    Ok(())
}

#[test]
fn a_decision_that_opens_an_epoch_is_alone_in_its_block() -> Result<()> {
    opens_alone(Opening::Promotion)?;
    opens_alone(Opening::Replacement)
}

#[test]
fn genesis_and_a_decision_that_opens_no_epoch_share_their_block() -> Result<()> {
    let founding = cluster::custodian_founding(WriteTrust::TrustedLeader);
    let mut log = cluster::signed_log(&founding, cluster::pair(1));
    let (_file, mut engine) = cluster::blank("control-shared");
    let nodes = vec![cluster::leader_node(&cluster::pair(1), true)];
    cluster::found_engine(&mut engine, &founding, nodes)?;
    engine.write(0, |w| fixture(w, vec![node_status()]))?;
    let first = engine.commit(&mut log)?.unwrap();
    let id = engine.control().unwrap().cluster_id;

    let root = Signer {
        id: 1,
        key: cluster::pair(200),
    };
    let changes = cluster::changes(&engine, grant(9));
    let write = cluster::sign(
        engine.control().unwrap(),
        changes,
        &[&root],
        SignatureRole::Root,
    );
    engine.apply_control(10, 2, write, cluster::no_input())?;
    engine.write(10, |w| fixture(w, vec![new_space()]))?;
    let second = engine.commit(&mut log)?.unwrap();

    let (_copy, mut replica) = cluster::blank("control-shared-replica");
    replica.fixture_unsigned = true;
    let mut before = vec![];
    for block in [first, second] {
        assert_eq!(block.epoch, 1);
        assert_eq!(block.writes[0].header.operation_id, APPLY_CONTROL);
        assert!(block.writes.len() > 1);
        redacted(&before, &block)?;
        replica.authenticate(&id, &block)?;
        replica.verify_next(&block)?;
        replica.replay(&block)?;
        before.push(block);
    }
    assert!(before[0].writes.iter().any(|w| !w.touches_core()));
    assert!(replica.head() == engine.head());
    Ok(())
}

/// A write of a user that states the next version of a node.
fn node_write(time: i64, node: Node, version: u32) -> WriteEvent {
    let update = Mutation::Update {
        entity: node.into(),
        version,
    };
    WriteEvent {
        header: EventHeader {
            author_time: time,
            ..header()
        },
        mutations: vec![update.into()],
        signature: None,
    }
}

/// A write of `System.ApplyControl` by node 1 with one mutation.
fn applies(time: i64, change: Mutation) -> WriteEvent {
    WriteEvent {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            author_time: time,
            nonce: None,
            operation_id: APPLY_CONTROL,
        },
        mutations: vec![change.into()],
        signature: None,
    }
}

#[test]
fn a_replica_holds_the_node_laws_on_every_write_of_a_node() -> Result<()> {
    let mut c = cluster::default_cluster("control-node-laws");
    let worker = cluster::pair(2);
    let node = cluster::add_member(&mut c, 10, cluster::member_node(&worker, 2, true))?;
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut replica) = follower(&mut c, "control-node-laws-replica");
    let (_other, mut dishonest) = follower(&mut c, "control-node-laws-dishonest");

    // A second node on the principal of the leader, the node of the leader
    // with no principal, and a worker on a principal whose key it has not.
    for (target, principal, law) in [
        (node, Some(2), &law::NODE_ONE_NODE_PER_PRINCIPAL),
        (1, None, &law::NODE_NODE_IDENTITY),
        (node, Some(1), &law::NODE_NODE_IDENTITY),
    ] {
        let (version, mut record) = stored(&c.engine, target);
        record.unredacted.principal_id = principal;
        let change = Mutation::Update {
            entity: record.clone().into(),
            version: version + 1,
        };
        breaks(c.engine.write(20, |w| fixture(w, vec![change])), law);
        c.engine.discard();

        let block = unchecked(&mut dishonest, node_write(20, record, version + 1));
        replica.authenticate(&id, &block)?;
        breaks(replica.verify_next(&block), law);
        assert!(!replica.has_pending_writes());
        assert!(replica.head() == c.engine.head());
        assert_eq!((replica.leader_node(), replica.bound_node(1)), (1, None));
    }

    let block = cluster::decide(&mut c, 30, grant(9), cluster::no_input())?;
    follow(&mut replica, &c, &block)
}

#[test]
fn a_standby_makes_no_block_durable_that_unbinds_the_leader() -> Result<()> {
    use crate::replica::Standby;
    use datamodel::protocols::messages::Connect;
    use std::sync::Arc;

    let mut c = cluster::default_cluster("control-node-laws-standby");
    let id = c.engine.control().unwrap().cluster_id;
    let dir = appender::Directory::new("node-laws-standby");
    let (log, thread) = dir.start()?;
    let durable = log.reader.clone();
    let mut standby = Standby::open(id, 2, dir.engine(1)?, log)?;
    standby.receive(Connect::Full(Arc::new(c.log.blocks[0].clone())))?;
    assert!(standby.engine().control() == c.engine.control());

    let (_copy, mut dishonest) = follower(&mut c, "control-node-laws-standby-dishonest");
    let (version, mut unbound) = stored(&c.engine, 1);
    unbound.unredacted.principal_id = None;
    let block = unchecked(&mut dishonest, node_write(20, unbound, version + 1));
    breaks(standby.begin(Arc::new(block)), &law::NODE_NODE_IDENTITY);
    assert_eq!(
        (standby.received, standby.durable, durable.head(&id)),
        (1, 1, 1)
    );

    let block = cluster::decide(&mut c, 30, grant(9), cluster::no_input())?;
    standby.receive(Connect::Full(Arc::new(block)))?;
    assert_eq!((standby.durable, durable.head(&id)), (2, 2));
    assert_eq!(standby.engine().leader_node(), 1);
    drop(standby);
    thread.join().unwrap();
    Ok(())
}

#[test]
fn a_control_member_stays_on_an_active_node_on_a_replica() -> Result<()> {
    let mut c = cluster::default_cluster("control-member-active");
    let worker = cluster::pair(2);
    let node = cluster::add_member(&mut c, 10, cluster::member_node(&worker, 2, true))?;
    let mut principal = 0;
    cluster::decide(
        &mut c,
        11,
        |d| {
            principal = d.create_principal(cluster::signing_key(&worker));
            d.create_entitlement(
                principal,
                vec![Selector::AllSpaces(datamodel::control::AllSpaces {})],
            );
        },
        cluster::no_input(),
    )?;
    let (version, mut draining) = stored(&c.engine, node);
    draining.unredacted.status = NodeLifecycleStatus::MemberDraining;
    let drain = Mutation::Update {
        entity: draining.into(),
        version: version + 1,
    };
    c.engine.write(12, |w| fixture(w, vec![drain]))?;
    c.engine.commit(&mut c.log)?;
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut replica) = follower(&mut c, "control-member-active-replica");
    let (_other, mut dishonest) = follower(&mut c, "control-member-active-dishonest");

    // The principal of a draining node does not become a standby: the
    // decision writes no node, so no law of a node refuses it.
    let appoint = |d: &mut Decision<'_>| {
        d.create_standby(principal);
    };
    breaks(
        cluster::decide(&mut c, 20, appoint, cluster::no_input()),
        &law::NODE_CONTROL_MEMBER_ACTIVE,
    );
    c.engine.discard();
    let decision = Mutation::Update {
        entity: cluster::propose(&c, appoint).into(),
        version: 3,
    };
    let block = unchecked(&mut dishonest, applies(20, decision));
    replica.authenticate(&id, &block)?;
    breaks(
        replica.verify_next(&block),
        &law::NODE_CONTROL_MEMBER_ACTIVE,
    );
    assert!(replica.head() == c.engine.head());
    Ok(())
}

#[test]
fn an_epoch_begins_after_the_exact_last_block() -> Result<()> {
    let mut c = cluster::default_cluster("control-resume");
    cluster::decide(&mut c, 10, grant(9), cluster::no_input())?;
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut replica) = follower(&mut c, "control-resume-replica");
    let (_other, mut dishonest) = follower(&mut c, "control-resume-dishonest");
    let incoming = cluster::pair(5);
    let head = c.engine.block_reference().unwrap();
    let honest = c.log.blocks.clone();

    let effects = c.engine.control_effects(
        &replacement(&c.engine, &incoming, None),
        &mut material(None),
    )?;
    let changes = replacement(&c.engine, &incoming, Some(effects));
    let mut references = vec![head.clone(); 4];
    references[0].block_seq -= 1;
    references[1].write_seq -= 1;
    references[2].core_head_hash[0] ^= 1;
    references[3].reported_head_hash[0] ^= 1;
    references.push(crate::control::reference(1, &honest[0].seal));
    let elsewhere: Vec<_> = references
        .into_iter()
        .map(|reference| signed(&c, cluster::resuming(changes.clone(), reference)))
        .collect();
    c.engine
        .apply_control(20, 3, signed(&c, changes), material(None))?;
    c.log.signer = Some((id, cluster::pair(5)));
    let block = c.engine.commit(&mut c.log)?.unwrap();

    let sign = |p: &Proposal| {
        let signature = incoming.sign(&p.seal_digest(&id));
        Ok(NonEmptyBytes(signature.as_ref().to_vec()))
    };
    for write in elsewhere {
        let mut event = block.writes[0].clone();
        event.mutations[0] = Mutation::Update {
            entity: write.into(),
            version: 3,
        }
        .into();
        let forged = sealed(&mut dishonest, 2, &[event], sign);
        breaks(
            replica.authenticate(&id, &forged),
            &law::CONTROL_WRITE_LEADERSHIP,
        );
        breaks(redacted(&honest, &forged), &law::CONTROL_WRITE_LEADERSHIP);
    }
    let behind = sealed(&mut dishonest, 1, &block.writes[..1], sign);
    breaks(
        redacted(&honest, &behind),
        &law::BLOCK_BLOCK_CONTROL_BOUNDARY,
    );

    redacted(&honest, &block)?;
    follow(&mut replica, &c, &block)?;
    let state = &replica.control().unwrap().state;
    assert_eq!(state.leader_assignment.value.resume_from, Some(head));
    Ok(())
}

#[test]
fn a_leader_replacement_takes_a_new_wireguard_key_and_every_live_pair() -> Result<()> {
    let law = &law::CONTROL_EFFECTS_LEADER_REPLACEMENT;
    let incoming = cluster::pair(5);

    // An empty sharing replaces none of the live pairs.
    let (mut c, _scope) = shared("control-replacement-no-pairs")?;
    let empty = || material(Some(vec![]));
    let changes = replacement(&c.engine, &incoming, None);
    breaks(c.engine.control_effects(&changes, &mut empty()), law);
    let write = signed(&c, replacement(&c.engine, &incoming, Some([1; 32])));
    breaks(c.engine.apply_control(40, 2, write, empty()), law);
    assert_eq!(c.engine.records::<CustodianPair>()?.len(), 1);

    // The WireGuard key that the node of the leader has is not a new one.
    let mut c = cluster::default_cluster("control-replacement-wireguard");
    let kept = stored(&c.engine, 1).1.unredacted.reported.wg_public_key;
    let same = || {
        let mut input = material(None);
        input.leader.as_mut().unwrap().wg_public_key = kept;
        input
    };
    let changes = replacement(&c.engine, &incoming, None);
    breaks(c.engine.control_effects(&changes, &mut same()), law);
    let write = signed(&c, replacement(&c.engine, &incoming, Some([1; 32])));
    breaks(c.engine.apply_control(40, 2, write, same()), law);
    Ok(())
}

#[test]
fn a_replica_refuses_a_leader_replacement_that_keeps_the_wireguard_key() -> Result<()> {
    let mut c = cluster::default_cluster("control-replacement-kept-key");
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut replica) = follower(&mut c, "control-replacement-kept-key-replica");
    let (_other, mut dishonest) = follower(&mut c, "control-replacement-kept-key-dishonest");

    // The node of the leader as a replacement writes it, but for its
    // WireGuard key, in a block that the incoming key seals.
    let incoming = cluster::pair(5);
    let (version, mut node) = stored(&c.engine, 1);
    node.unredacted.signing_key = cluster::node_key(&incoming);
    node.unredacted.reported.tls_key_fingerprint = [55; 32];
    node.redacted.reported.key_material = None;
    let kept: datamodel::block::Mutation = Mutation::Update {
        entity: node.into(),
        version: version + 1,
    }
    .into();
    let effects = ::control::effects_commitment(&[datamodel::block_codec::mutation_hash(&kept)]);
    let write = signed(&c, replacement(&c.engine, &incoming, Some(effects)));
    let mut event = applies(
        40,
        Mutation::Update {
            entity: write.into(),
            version: 2,
        },
    );
    event.mutations.push(kept);
    let block = sealed(&mut dishonest, 2, &[event], |p| {
        let signature = incoming.sign(&p.seal_digest(&id));
        Ok(NonEmptyBytes(signature.as_ref().to_vec()))
    });

    let law = &law::CONTROL_EFFECTS_LEADER_REPLACEMENT;
    replica.authenticate(&id, &block)?;
    breaks(replica.verify_next(&block), law);
    breaks(redacted(&c.log.blocks, &block), law);
    Ok(())
}

#[test]
fn a_leader_replacement_brings_pairs_with_their_proofs() -> Result<()> {
    let law = &law::CUSTODIAN_PAIR_VERIFIED_PAIR;
    let (mut c, scope) = shared("control-replacement-proofs")?;
    // Proofs under the head that the last decision replaced.
    let earlier = reshared(&c, &scope, c.engine.control().unwrap().control_head)?;
    cluster::decide(&mut c, 30, grant(9), cluster::no_input())?;
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut replica) = follower(&mut c, "control-replacement-proofs-replica");
    let (_other, mut dishonest) = follower(&mut c, "control-replacement-proofs-dishonest");
    let live = c.engine.records::<CustodianPair>()?.remove(0);
    let mut swapped = reshared(&c, &scope, c.engine.control().unwrap().control_head)?;
    swapped.custodian_proof = swapped.leader_proof.clone();

    let incoming = cluster::pair(5);
    for mut forged in [swapped, earlier] {
        let pairs = || material(Some(vec![forged.clone()]));
        let effects = c
            .engine
            .control_effects(&replacement(&c.engine, &incoming, None), &mut pairs())?;
        let write = signed(&c, replacement(&c.engine, &incoming, Some(effects)));
        breaks(c.engine.apply_control(40, 3, write.clone(), pairs()), law);

        let (version, mut node) = stored(&c.engine, 1);
        node.unredacted.signing_key = cluster::node_key(&incoming);
        node.unredacted.reported.tls_key_fingerprint = [55; 32];
        node.unredacted.reported.wg_public_key = [56; 32];
        node.redacted.reported.key_material = None;
        forged.id = live.id + 1;
        let mut event = applies(
            40,
            Mutation::Update {
                entity: write.into(),
                version: 3,
            },
        );
        event.mutations.extend([
            Mutation::Update {
                entity: node.into(),
                version: version + 1,
            }
            .into(),
            Mutation::Delete {
                entity_type: EntityType::CustodianPair,
                id: live.id,
                version: 2,
            }
            .into(),
            Mutation::Create(forged.into()).into(),
        ]);
        let block = sealed(&mut dishonest, 2, &[event], |p| {
            let signature = incoming.sign(&p.seal_digest(&id));
            Ok(NonEmptyBytes(signature.as_ref().to_vec()))
        });
        replica.authenticate(&id, &block)?;
        breaks(replica.verify_next(&block), law);
        breaks(redacted(&c.log.blocks, &block), law);
    }
    Ok(())
}

#[test]
fn a_leader_replacement_may_change_the_cluster_ca() -> Result<()> {
    use crate::cluster::Slot;
    let mut c = cluster::default_cluster("control-replacement-ca");
    found_unopened(&mut c.engine, 10)?;
    c.engine.commit(&mut c.log)?;
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut follower) = follower(&mut c, "control-replacement-ca-follower");
    let slots = crate::cluster::CLUSTER_CA_SLOTS;
    let mut before = Vec::new();
    for slot in slots {
        before.push(c.engine.cluster_secret(slot)?);
    }
    let fresh = |id: u64| CustodialSealed {
        encrypted_value: NonEmptyBytes(vec![id as u8 + 100; 64]),
        ..before[0].1.clone()
    };
    let mut seal = |_: Slot, id: u64| -> Result<CustodialSealed> { Ok(fresh(id)) };
    let incoming = cluster::pair(5);
    let both = |engine: &Engine, effects: Option<[u8; 32]>| {
        cluster::changes(engine, |d| {
            d.replace_principal_key(2, cluster::signing_key(&incoming));
            d.set_leader(2, engine.block_reference().unwrap());
            d.set_ca_fingerprint([10; 32]);
            if let Some(effects) = effects {
                d.set_effects(effects);
            }
        })
    };
    let (version, _) = stored(&c.engine, 1);

    let mut input = material(None);
    input.seal = Some(&mut seal);
    let effects = c
        .engine
        .control_effects(&both(&c.engine, None), &mut input)?;
    let write = signed(&c, both(&c.engine, Some(effects)));
    c.engine.apply_control(40, 2, write, input)?;
    c.log.signer = Some((id, cluster::pair(5)));
    let block = c.engine.commit(&mut c.log)?.unwrap();
    let mut expected = vec![
        (CONTROL_WRITE, Update, 1, 2),
        (NODE, Update, 1, version + 1),
    ];
    expected.extend(before.iter().map(|(id, _)| (SECRET, Update, *id, 2)));
    assert_eq!(outline(&block.writes[0]), expected);
    let hashes: Vec<_> = block.writes[0].mutations[1..]
        .iter()
        .map(datamodel::block_codec::mutation_hash)
        .collect();
    assert_eq!(::control::effects_commitment(&hashes), effects);
    for (slot, (id, _)) in slots.into_iter().zip(&before) {
        assert_eq!(c.engine.cluster_secret(slot)?, (*id, fresh(*id)));
    }
    follow(&mut follower, &c, &block)
}

/// The frames of honest blocks and then one block, as a redacted verifier
/// with no policy takes them.
fn redacted(honest: &[Block], block: &Block) -> Result<()> {
    use datamodel::wire::CoreStreamFrame;
    let mut verifier = crate::verifier::CoreVerifier::default();
    for block in honest {
        verifier.apply(&CoreStreamFrame::from_block(block))?;
    }
    verifier.apply(&CoreStreamFrame::from_block(block))
}

#[test]
fn a_ca_change_before_the_internal_secrets_exist_names_its_law() -> Result<()> {
    use crate::cluster::Slot;
    let mut c = cluster::default_cluster("control-ca-missing");
    let id = c.engine.control().unwrap().cluster_id;
    let (_copy, mut replica) = follower(&mut c, "control-ca-missing-replica");
    let (_other, mut dishonest) = follower(&mut c, "control-ca-missing-dishonest");
    let law = &law::CONTROL_EFFECTS_CLUSTER_CA;
    let change = |d: &mut Decision<'_>| d.set_ca_fingerprint([10; 32]);

    let mut seal = |_: Slot, _: u64| -> Result<CustodialSealed> { Ok(crate::tests::content(None)) };
    let supplied = ControlInput {
        nodes: vec![],
        leader: None,
        seal: Some(&mut seal),
    };
    breaks(cluster::decide(&mut c, 20, change, supplied), law);
    c.engine.discard();

    let decision = Mutation::Update {
        entity: cluster::propose(&c, change).into(),
        version: 2,
    };
    let block = unchecked(&mut dishonest, applies(20, decision));
    replica.authenticate(&id, &block)?;
    breaks(replica.verify_next(&block), law);
    breaks(redacted(&c.log.blocks, &block), law);
    Ok(())
}

#[test]
fn a_node_follows_the_new_key_of_its_principal_when_another_takes_its_key() -> Result<()> {
    let mut c = cluster::default_cluster("control-bind-rekey");
    let worker = cluster::pair(2);
    let node = cluster::add_member(&mut c, 10, cluster::member_node(&worker, 2, true))?;
    let mut first = 0;
    cluster::decide(
        &mut c,
        11,
        |d| {
            first = d.create_principal(cluster::signing_key(&worker));
            d.create_grant(first, vec![ControlPermission::Promote]);
        },
        cluster::no_input(),
    )?;
    assert_eq!(c.engine.bound_node(first), Some(node));
    let (_copy, mut follower) = follower(&mut c, "control-bind-rekey-follower");
    let (version, _) = stored(&c.engine, node);

    let mut second = 0;
    let block = cluster::decide(
        &mut c,
        12,
        |d| {
            d.replace_principal_key(first, cluster::signing_key(&cluster::pair(7)));
            second = d.create_principal(cluster::signing_key(&worker));
            d.create_grant(second, vec![ControlPermission::ManageStandbys]);
        },
        cluster::no_input(),
    )?;
    assert_eq!(
        outline(&block.writes[0]),
        [
            (CONTROL_WRITE, Update, 1, 3),
            (NODE, Update, node, version + 1)
        ]
    );
    let (_, kept) = stored(&c.engine, node);
    assert_eq!(kept.unredacted.principal_id, Some(first));
    assert_eq!(
        kept.unredacted.signing_key,
        cluster::node_key(&cluster::pair(7))
    );
    assert_eq!(
        (c.engine.bound_node(first), c.engine.bound_node(second)),
        (Some(node), None)
    );
    follow(&mut follower, &c, &block)?;
    assert_eq!(
        (follower.bound_node(first), follower.bound_node(second)),
        (Some(node), None)
    );
    Ok(())
}

#[test]
fn a_singleton_is_created_once() -> Result<()> {
    let mut c = cluster::default_cluster("control-singleton");
    let (_copy, mut replica) = follower(&mut c, "control-singleton-replica");
    let (_other, mut dishonest) = follower(&mut c, "control-singleton-dishonest");
    let founding = c.engine.latest::<ControlWrite>(1)?.unwrap().value.unwrap();
    let again = applies(20, Mutation::Create(founding.into()));
    let block = unchecked(&mut dishonest, again);
    breaks(replica.verify_next(&block), &law::CONTROL_WRITE_SINGLETON);

    c.engine.provision_settings(20, config())?;
    breaks(
        c.engine.provision_settings(21, config()),
        &law::SYSTEM_CONFIG_SINGLETON,
    );
    Ok(())
}

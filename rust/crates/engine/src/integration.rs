use crate::{series::*, *};
use datamodel::laws::Law;
use datamodel::{
    block::{AuthorKind, Block, EventHeader, EventHeaderSession},
    block_codec::encode_block,
    entities::{core::*, reported::*},
};
use matstate::PageSize;
use std::{io, path::PathBuf};

mod appender;
mod assets;
mod authorisation;
mod authority;
pub(crate) use authority::release_history;
mod chunks;
mod cluster;
mod control;
mod core_replay;
mod custody;
mod effects;
mod permissions;
mod reconcile;
mod recovery;

// These tests exercise individual operation handlers without provisioning
// sessions. End-to-end admission tests use Engine::submit with a real caller.
impl Engine {
    fn submit_fixture(
        &mut self,
        now: i64,
        operation: Operation,
        check: impl FnOnce(&WriteContext<'_>, &Operation) -> Result<()>,
    ) -> Result<Vec<datamodel::block::MutationHeader>> {
        self.write(now, |w| w.submit(operation, check))
    }
}
mod invites;
mod laws;
mod moves;
mod scheduler;
mod view_benchmark;
mod wakeup;

fn secret_placement(secret_id: u64, space_id: Option<SpaceNumber>, name: &str) -> SecretPlacement {
    SecretPlacement::from(LogicalSecretPlacement {
        secret_id,
        space_id,
        key: FileName(name.into()),
        directory_id: None,
    })
}

fn plain_placement(plain_value_id: u64, space: u64, name: &str) -> PlainValuePlacement {
    PlainValuePlacement::from(LogicalPlainValuePlacement {
        plain_value_id,
        space_id: SpaceNumber(space),
        key: FileName(name.into()),
        directory_id: None,
    })
}

fn asset_placement(asset_id: u64, space: u64, name: &str) -> AssetPlacement {
    AssetPlacement::from(LogicalAssetPlacement {
        asset_id,
        space_id: SpaceNumber(space),
        key: FileName(name.into()),
        directory_id: None,
    })
}

struct File(PathBuf);
impl File {
    /// A founded cluster: block 1 holds the founding decision, node 1 of
    /// the leader and the first guard version. The leader runs on node 1.
    fn create(name: &str) -> (Self, Engine) {
        let c = cluster::default_cluster(name);
        (c.file, c.engine)
    }
    fn reopen(&self) -> Engine {
        let mut engine = Engine::open(&self.0, PageSize::new(16384).unwrap()).unwrap();
        engine.fixture_unsigned = true;
        engine
    }
}
impl Drop for File {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).unwrap();
    }
}

#[derive(Default)]
struct Log {
    blocks: Vec<Block>,
    fail: bool,
    /// The cluster and the key of its leader, for a seal that is verified.
    signer: Option<([u8; 32], ring::signature::Ed25519KeyPair)>,
}
impl BlockLog for Log {
    fn sign(&mut self, p: &Proposal) -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(match &self.signer {
            Some((cluster, key)) => key.sign(&p.seal_digest(cluster)).as_ref().to_vec(),
            None => p.block_seq.0.to_be_bytes().to_vec(),
        }))
    }
    fn append(&mut self, b: &Block) -> io::Result<()> {
        self.blocks.push(b.clone());
        if self.fail {
            return Err(io::Error::other("lost acknowledgement"));
        }
        Ok(())
    }
}

fn header() -> EventHeader {
    EventHeader {
        author_kind: AuthorKind::User,
        author: 9,
        session: None,
        author_time: 0,
        nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
        operation_id: submission::ENTITY_WRITES,
    }
}
impl Operation {
    fn at(mut self, time: i64) -> Self {
        self.header.author_time = time;
        self
    }
}
fn op(changes: Vec<Mutation>) -> Operation {
    Operation {
        signing_context_hint: None,
        header: header(),
        changes: changes.into_iter().map(Into::into).collect(),
        signature: None,
    }
}

/// The change at a position with its entity edited as an owned record.
fn as_operation(write: datamodel::protocols::ProposedWrite) -> Operation {
    write.try_into().expect("well-formed proposal")
}

fn amend(op: &mut Operation, at: usize, edit: impl FnOnce(&mut Mutation)) {
    let mut change = op.changes[at].to_mutation();
    edit(&mut change);
    op.changes[at] = change.into();
}
fn close_user_session(e: &Engine, id: u64) -> Result<Operation> {
    let row = e.latest::<UserSession>(id)?.unwrap();
    let mut value = row.value.unwrap();
    let owner = value.unredacted.user_id;
    value.unredacted.status = UserSessionStatus::Revoked;
    let mut request = op(vec![Mutation::Update {
        entity: value.into(),
        version: row.metadata.authorship.version.0 + 1,
    }]);
    request.header.author = owner;
    request.header.operation_id = datamodel::operation_id::client::REVOKE_SESSION;
    Ok(request)
}

fn close_agent_session(e: &Engine, id: u64) -> Result<Operation> {
    let row = e.latest::<AgentSession>(id)?.unwrap();
    let mut value = row.value.unwrap();
    let owner = value.unredacted.user_id;
    value.unredacted.status = match value.unredacted.status {
        AgentSessionStatus::Pending => AgentSessionStatus::Rejected,
        _ => AgentSessionStatus::Revoked,
    };
    let mut request = op(vec![Mutation::Update {
        entity: value.into(),
        version: row.metadata.authorship.version.0 + 1,
    }]);
    request.header.author = owner;
    request.header.operation_id = datamodel::operation_id::client::REVOKE_AGENT_SESSION;
    Ok(request)
}

// Seed explicit IDs and versions without running an operation's operators.
fn fixture(w: &mut WriteContext<'_>, changes: Vec<Mutation>) -> Result<()> {
    let delta = w.prepare_changes(changes)?;
    w.apply(
        EventHeader {
            author_time: w.time(),
            ..header()
        },
        None,
        delta,
    )?;
    Ok(())
}

// Fixtures use key 1 for ingress, key 2 for the leader scope and key s + 2
// for space s, matching tests::content.
fn fixture_keys(w: &mut WriteContext<'_>, spaces: u64) -> Result<()> {
    w.prepare_custody(crate::custody::Changes {
        founding: true,
        ..Default::default()
    })?;
    w.prepare_custody(crate::custody::Changes {
        created: (1..=spaces).map(SpaceNumber).collect(),
        ..Default::default()
    })?;
    for id in 1..=spaces + 2 {
        establish_key(w, id)?;
    }
    Ok(())
}

/// Access records in the form of the founding write, in a later block.
fn found_access(w: &mut WriteContext<'_>, access: Vec<Entity>) -> Result<()> {
    let delta = w.prepare_changes(access.into_iter().map(Mutation::Create))?;
    w.apply(
        EventHeader {
            author_kind: AuthorKind::Root,
            author: 0,
            session: None,
            author_time: w.time(),
            nonce: None,
            operation_id: operations::system::BOOTSTRAP_ACCESS,
        },
        None,
        delta,
    )?;
    Ok(())
}

/// A mint as its two writes hold it: the contribution that the node of the
/// holder signed, then the established key, its recovery copy and the pair
/// under TDH2a. The records have no ID yet.
struct Mint {
    header: EventHeader,
    signature: Option<NonEmptyBytes>,
    contribution: CustodianContribution,
    key: CustodialKey,
    recovery: CustodialKeyRecovery,
    pair: Option<CustodianPair>,
}

/// Who mints a pending key and signs what: `leader` the offer, `signer`
/// the contribution of `node`.
struct Minter<'a> {
    holder: datamodel::custody::Holder,
    leader: &'a ring::signature::Ed25519KeyPair,
    signer: &'a ring::signature::Ed25519KeyPair,
}

impl Mint {
    fn new(
        control: &::control::Verified,
        suite: CustodySuite,
        pending: CustodialKey,
        now: i64,
        by: Minter<'_>,
    ) -> Self {
        let state = &control.state;
        let recipient = ::control::custody_recipient(state);
        let context = datamodel::protocols::CustodyKeyContext {
            cluster: control.cluster_id,
            suite,
            key: pending,
        };
        let (share, mut offer) = ::custody::mint_offer(
            context,
            recipient,
            ::control::leader(state).id,
            datamodel::control::EntityVersion(::control::leadership_epoch(state)),
            by.holder,
        )
        .unwrap();
        offer.signature = by
            .leader
            .sign(&offer.terms.digest())
            .as_ref()
            .try_into()
            .unwrap();
        let (_, _, confirmation) = auth::vault::accept_mint(
            &offer,
            recipient,
            control.control_head,
            u64::from(
                ::control::principal_by_key(state, &cluster::signing_key(by.signer))
                    .unwrap()
                    .id,
            ),
            now,
            by.signer,
        )
        .unwrap();
        let contribution = confirmation.evidence().unwrap();
        let (key, pair) = ::custody::confirm_mint(
            &offer,
            share.as_ref(),
            &contribution.confirmation(),
            control.control_head,
        )
        .unwrap();
        let recovery = auth::vault::mint_recovery(
            &offer,
            recipient,
            &key,
            confirmation.recovery,
            pair.as_ref(),
            share.as_ref(),
        )
        .unwrap();
        Self {
            header: confirmation.write.header.into(),
            signature: confirmation.write.signature,
            contribution,
            key: key.key,
            recovery,
            pair,
        }
    }
}

/// Mint a pending key under Standard as node 1 of a leader with the key
/// `pair(1)`: for the leader and the standbys in the leader scope, under
/// the entitlement of the leader in any other.
fn establish_key(w: &mut WriteContext<'_>, id: u64) -> Result<()> {
    establish_key_as(w, id, &cluster::pair(1))
}

fn establish_key_as(
    w: &mut WriteContext<'_>,
    id: u64,
    leader: &ring::signature::Ed25519KeyPair,
) -> Result<()> {
    use datamodel::custody::{Holder, Scope};
    let pending = w.view().require::<CustodialKey>(id)?;
    let control = w.verified().clone();
    let state = &control.state;
    let holder = match pending.scope() {
        Scope::Leader => Holder::LeaderAndStandbys,
        _ => Holder::Entitlement(
            ::control::entitlement(state, ::control::leader(state).id)
                .expect("the leader of the fixture is a custodian")
                .value
                .id,
        ),
    };
    let by = Minter {
        holder,
        leader,
        signer: leader,
    };
    let mut mint = Mint::new(&control, CustodySuite::Standard, pending, w.time(), by);
    mint.contribution.id = w.next_id(CUSTODIAN_CONTRIBUTION);
    mint.recovery.unredacted.id = w.next_id(CUSTODIAL_KEY_RECOVERY);
    let delta = w.prepare_changes([Mutation::Create(mint.contribution.into())])?;
    w.apply(mint.header, mint.signature, delta)?;
    let delta = w.prepare_changes([w.put(mint.key)?, Mutation::Create(mint.recovery.into())])?;
    w.apply(
        w.leader_header(operations::system::ACQUIRE_CUSTODY),
        None,
        delta,
    )?;
    Ok(())
}

/// Reserve the first epochs of a founded cluster and seal its internal
/// secrets, which no test opens. The leader `pair(1)` mints the key of the
/// leader scope.
fn found_unopened(e: &mut Engine, now: i64) -> Result<()> {
    let key = e.bootstrap_cluster(now)?;
    e.write(now, |w| establish_key(w, key.id))?;
    e.seal_cluster(now, |_, _| {
        Ok(CustodialSealed {
            key_id: key.id,
            ..crate::tests::content(None)
        })
    })
}

/// The shares of the leader scope of a founded cluster, as its leader
/// holds them: the share of the holder and, under Tdh2a, the leader's.
struct LeaderScope {
    shares: Vec<::custody::Share>,
}

impl LeaderScope {
    /// Reserve the first epochs as a host does and mint the key of the
    /// leader scope with the signing key of the leader, before any secret
    /// is sealed. `control` is the state that the founding decision gives,
    /// which block 1 has not published yet.
    fn found(
        e: &mut Engine,
        now: i64,
        control: &::control::Verified,
        suite: CustodySuite,
        signer: &ring::signature::Ed25519KeyPair,
    ) -> Result<Self> {
        let pending = e.bootstrap_cluster(now)?;
        let context = datamodel::protocols::CustodyKeyContext {
            cluster: control.cluster_id,
            suite,
            key: pending,
        };
        let mint = auth::custodian::LeaderMint::new(context, control, now, signer).unwrap();
        e.acquire_custody(
            now,
            e.leader(),
            datamodel::custody::Holder::LeaderAndStandbys,
            mint.key.key.clone(),
            Some((mint.recovery, mint.write)),
            mint.pair,
        )?;
        Ok(Self {
            shares: mint.shares,
        })
    }
}

/// A root with real recovery keys is one phrase, as its holder keeps it:
/// signer 1, custody recipient 1 and guard recipient 2.
static ROOT: std::sync::LazyLock<auth::vault::RootKeys> = std::sync::LazyLock::new(|| {
    auth::vault::RootKeys::of(&auth::vault::Phrase::generate().unwrap())
});

fn root_bundle() -> RootBundle {
    ROOT.bundle()
}

fn fixture_vault(w: &mut WriteContext<'_>) -> Result<()> {
    fixture(w, vec![Mutation::Create(space(1, "default").into())])?;
    fixture_keys(w, 1)
}

fn space(id: u64, name: &str) -> Space {
    Space {
        id: SpaceNumber(id),
        name: Label(name.into()),
    }
}
fn create(name: &str) -> Mutation {
    Mutation::Create(space(0, name).into())
}
fn rename(id: u64, name: &str, version: u32) -> Mutation {
    Mutation::Update {
        entity: space(id, name).into(),
        version,
    }
}

#[test]
fn staged_operations_are_atomic_and_release_claims_on_abort() -> Result<()> {
    let (_file, mut e) = File::create("staged");
    let mut b = e.open_block(1, 2)?;
    assert!(matches!(
        b.submit(op(vec![create("denied")]), |_, _| Err(Error::Denied)),
        Err(Error::Denied)
    ));
    let ids = b.submit(
        op(vec![create("default"), create("alpha"), create("beta")]),
        |_, _| Ok(()),
    )?;
    assert_eq!(ids[2].entity_id, 3);
    assert!(
        b.submit(op(vec![create("gamma"), create("alpha")]), |_, _| Ok(()))
            .is_err()
    );
    assert_eq!(b.next_id(SPACE), 4);
    assert!(!b.exists(SPACE, 4));
    assert_eq!(b.view().space(&Label("gamma".into())), None);
    assert!(matches!(
        b.submit(op(vec![rename(2, "bad", 3)]), |_, _| Ok(())),
        Err(Error::Version { .. })
    ));
    b.submit(
        op(vec![rename(2, "beta", 2), rename(3, "alpha", 2)]),
        |view, _| {
            assert_eq!(
                view.latest::<Space>(2)?.unwrap().value,
                Some(space(2, "alpha"))
            );
            Ok(())
        },
    )?;
    assert_eq!(b.view().space(&Label("beta".into())), Some(2));
    assert!(
        b.submit(
            op(vec![rename(2, "alpha", 3), rename(3, "default", 3)]),
            |_, _| Ok(())
        )
        .is_err()
    );
    assert_eq!(b.view().space(&Label("alpha".into())), Some(3));
    drop(b);
    let (_untouched, untouched) = File::create("staged-untouched");
    assert_eq!(e.indexes().laws, untouched.indexes().laws);
    assert!(e.latest::<Space>(2)?.is_none());
    Ok(())
}

#[test]
fn history_survives_sync_and_replay_recovers_the_unsynced_tail() -> Result<()> {
    let (file, mut e) = File::create("history");
    let mut log = Log::default();
    let mut b = e.open_block(1, 10)?;
    b.submit(op(vec![create("default"), create("alpha")]), |_, _| Ok(()))?;
    b.submit(op(vec![rename(2, "beta", 2)]), |_, _| Ok(()))?;
    let first = b.commit(&mut log)?;
    assert_eq!(first.seal.write_seq, 5);
    let events = &first.writes;
    assert_eq!(
        events[1].header.operation_id,
        crate::operations::system::PREPARE_CUSTODY
    );
    assert_eq!(events[1].header.author, 2);
    assert_eq!(events[1].mutations.len(), 2);
    assert!(matches!(
        e.current_key(datamodel::custody::Scope::Space(SpaceNumber(2))),
        Err(Error::Unavailable)
    ));
    assert_eq!(
        e.latest::<Space>(2)?.unwrap().metadata.acceptance.write_seq,
        5
    );
    e.sync()?;
    let mut b = e.open_block(2, 20)?;
    fixture(
        &mut b,
        vec![Mutation::Delete {
            entity_type: EntityType::Space,
            id: 2,
            version: 3,
        }],
    )?;
    let last = b.commit(&mut log)?;
    let history = e.history::<Space>(2)?;
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].value, Some(space(2, "alpha")));
    assert!(history[2].value.is_none());
    drop(e);
    let mut e = file.reopen();
    assert_eq!(e.head().unwrap().block_seq.0, 2);
    e.verify_next(&last)?;
    assert_eq!(e.history::<Space>(2)?.len(), 2);
    assert!(e.catch_up([&last]).is_err());
    assert_eq!(e.catch_up(&log.blocks)?, 1);
    assert_eq!(e.history::<Space>(2)?, history);
    e.close()?;
    let e = file.reopen();
    assert_eq!(&e.head().unwrap().seal, &last.seal);
    assert_eq!(e.indexes().laws.names.spaces.len(), 1);
    Ok(())
}

#[test]
fn replay_checks_bytes_events_and_roots_before_publishing() -> Result<()> {
    let (file, mut e) = File::create("replay");
    // A reopened state takes only requests that are newer than its head.
    let mut b = e.open_block(1, 1)?;
    b.submit(op(vec![create("default")]).at(1), |_, _| Ok(()))?;
    let first = b.commit(&mut Log::default())?;
    drop(e);
    let mut e = file.reopen();
    let mut corrupt = first.clone();
    corrupt.seal.core.state_root[0] ^= 1;
    assert!(e.replay(&corrupt).is_err());
    let mut corrupt = first.clone();
    corrupt.seal.write_seq += 1;
    assert!(e.replay(&corrupt).is_err());
    let mut bytes = vec![];
    encode_block(&first, &mut bytes);
    assert!(e.replay_encoded(&bytes[..bytes.len() - 1]).is_err());
    assert_eq!(e.head().unwrap().block_seq.0, 1);
    assert!(e.indexes().laws.names.spaces.is_empty());
    e.replay_encoded(&bytes)?;
    assert!(e.replay(&first).is_err());
    assert_eq!(e.head().unwrap().seal, first.seal);
    Ok(())
}

#[test]
fn uncertain_append_stops_publication_until_recovery() -> Result<()> {
    let cluster::Cluster {
        file,
        engine: mut e,
        mut log,
        ..
    } = cluster::default_cluster("append");
    log.fail = true;
    let mut b = e.open_block(1, 5)?;
    b.submit(op(vec![create("default")]).at(5), |_, _| Ok(()))?;
    assert!(matches!(b.commit(&mut log), Err(Error::Log(_))));
    assert_eq!(e.head().unwrap().block_seq.0, 1);
    assert!(e.indexes().laws.names.spaces.is_empty());
    assert!(matches!(e.open_block(1, 10), Err(Error::RecoveryRequired)));
    drop(e);
    let mut e = file.reopen();
    assert_eq!(e.catch_up(&log.blocks)?, 1);
    assert_eq!(e.indexes().laws.names.spaces.len(), 1);
    Ok(())
}

/// The record of node 1, which the founding decision of `File::create`
/// admits for the leader. The stored node names the leader principal.
fn node() -> Node {
    cluster::leader_node(&cluster::pair(1), true)
}

/// Node 1 as the founding write stores it: bound to the leader principal.
fn stored_node() -> Node {
    let node = node();
    node
}

fn inline_profile(user: &str, key: &str) -> NodeProfileChoice {
    NodeProfileChoice::InlineNodeProfile(InlineNodeProfile {
        ssh: Some(SshServer {
            password_authentication: false,
            mode: SshKeysMode::Exact,
            access: vec![SshAccess {
                users: vec![NonEmptyString(user.into())],
                authorized_keys: vec![AuthorizedKey {
                    key: NonEmptyString(key.into()),
                    comment: String::new(),
                }],
            }],
        }),
        sudo: Some(Sudo {
            passwordless_users: vec![NonEmptyString(user.into())],
        }),
    })
}

#[test]
fn primary_without_worker_cannot_host_deployments() -> Result<()> {
    let founding = cluster::default_founding(datamodel::control::WriteTrust::TrustedLeader);
    let primary = cluster::leader_node(&cluster::pair(1), false);
    let (_file, mut e) = cluster::found("primary-only", &founding, primary);
    let mut b = e.open_block(1, 100)?;
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(config().into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
        ],
    )?;
    let d = crate::tests::deployment(0, 1, 1);
    assert!(matches!(
        b.submit(op(vec![Mutation::Create(d.into())]), |_, _| Ok(())),
        Err(Error::Law(
            &law::DEPLOYMENT_AND_SCHEDULING_PLACEMENTS_ALLOWED
        ))
    ));
    Ok(())
}

#[test]
fn scheduler_and_reporters_share_the_block_and_replay_both_streams() -> Result<()> {
    let (file, mut e) = File::create("scheduler");
    let mut b = e.open_block(1, 100)?;
    let mut d = crate::tests::deployment(0, 1, 1);
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(config().into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
        ],
    )?;
    b.submit(
        op(vec![Mutation::Create(d.clone().into())]).at(100),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().pins().len(), 1);
    assert_eq!(
        b.view().require::<Instance>(2)?.state,
        InstanceTarget::RunServing
    );
    fixture(
        &mut b,
        vec![Mutation::Create(
            InstanceStatus::from(datamodel::entities::reported::LogicalInstanceStatus {
                instance_id: 2,
                updated_at: 100,
                preparer: None,
                runner: None,
            })
            .into(),
        )],
    )?;
    d.unredacted.id = 2;
    d.unredacted.scheduling.restart_generation = 1;
    b.submit(
        op(vec![Mutation::Update {
            entity: d.into(),
            version: 2,
        }])
        .at(100),
        |_, _| Ok(()),
    )?;
    let first = b.commit(&mut Log::default())?;
    assert_eq!(first.seal.write_seq, 8);
    assert_eq!(first.writes.len(), 6);
    assert!(first.writes[3].touches_reported());
    let mut bytes = vec![];
    encode_block(&first, &mut bytes);
    drop(e);
    let mut e = file.reopen();
    e.replay_encoded(&bytes)?;
    e.close()?;
    let mut e = file.reopen();
    assert_eq!(e.indexes().laws.deployments.pins.len(), 1);
    assert_eq!(
        e.latest::<InstanceStatus>(2)?
            .unwrap()
            .metadata
            .acceptance
            .write_seq,
        6
    );
    let instance = e.latest::<Instance>(2)?.unwrap().value.unwrap();
    assert_eq!(instance.state, InstanceTarget::Terminate);
    e.start_primary(1, 1, 101)?;
    let mut b = e.open_block(1, 101)?;
    let mut stopped = crate::tests::deployment(2, 1, 1);
    stopped.unredacted.scheduling.running = false;
    stopped.unredacted.scheduling.restart_generation = 1;
    let mut ended = instance;
    ended.state = InstanceTarget::Finalized;
    ended.ending = Some(InstanceEnding::Confirmed);
    fixture(
        &mut b,
        vec![
            Mutation::Update {
                entity: stopped.into(),
                version: 3,
            },
            Mutation::Update {
                entity: ended.into(),
                version: 3,
            },
        ],
    )?;
    let second = b.commit(&mut Log::default())?;
    assert_eq!(second.seal.reported, first.seal.reported);
    assert!(e.indexes().laws.deployments.pins.is_empty());
    assert_eq!(e.history::<Deployment>(2)?.len(), 3);
    assert_eq!(
        e.latest::<Instance>(2)?.unwrap().value.unwrap().state,
        InstanceTarget::Finalized
    );
    let mut b = e.open_block(1, 102)?;
    b.submit(
        op(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id: 2,
            version: 4,
        }])
        .at(102),
        |_, _| Ok(()),
    )?;
    b.commit(&mut Log::default())?;
    assert!(e.indexes().entities.deleted.contains(&(DEPLOYMENT, 2)));
    assert_eq!(e.indexes().entities.versions[&(DEPLOYMENT, 2)], 4);
    assert_eq!(e.indexes().entities.instances_of(2).count(), 1);
    Ok(())
}
#[test]
fn finite_retention_cannot_be_enabled_at_launch() -> Result<()> {
    let (_dir, mut e) = File::create("retention");
    let mut cfg = config();
    cfg.unredacted.settings.retention.logs.keep = RetentionKeep::Days(Days {
        days: PositiveU32(30),
    });
    assert!(matches!(
        e.provision_settings(0, cfg),
        Err(Error::Invalid("history retention must be forever"))
    ));
    assert!(!e.has_pending_writes());
    e.provision_settings(0, config())?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<SystemConfig>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .settings
            .retention,
        RetentionPolicy::forever()
    );
    Ok(())
}
fn config() -> SystemConfig {
    let text = StringSetting {
        value: StringSettingValue::String(String::new()),
    };
    SystemConfig::from(LogicalSystemConfig {
        custody_suite: CustodySuite::Standard,
        id: SingletonId(1),
        network_ula_prefix: [253, 1, 2, 3, 4, 5],
        settings: ClusterSettings {
            discovery: None,
            retention: RetentionPolicy::forever(),
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                public_origin: None,
            },
            host: ClusterSettingsHost::SelfHosted(SelfHosted {
                keep_local_copy: BoolSetting {
                    value: BoolSettingValue::Bool(false),
                },
                public: PublicListener {
                    hostnames: text,
                    listen: listen(":8080"),
                    tls: PublicListenerTls::PlainHttp(PlainHttp {}),
                },
                cluster: ClusterListener {
                    listen: listen(":9443"),
                },
                backup: SelfHostedBackup::BackupOff(BackupOff {}),
            }),
        },
    })
}

#[test]
fn entity_writes_cannot_reference_their_own_creates() -> Result<()> {
    let (_file, mut e) = File::create("same-write-references");
    let mut b = e.open_block(1, 2)?;
    let directory = |space| {
        Mutation::Create(
            VaultDirectory::from(LogicalVaultDirectory {
                id: 0,
                key: FileName("dir".into()),
                space_id: SpaceNumber(space),
                parent_id: None,
            })
            .into(),
        )
    };
    let guessed = b.next_id(SPACE);
    for changes in [
        vec![create("default"), directory(guessed)],
        vec![directory(guessed), create("default")],
        vec![create("default"), directory(1 << 52)],
    ] {
        assert!(matches!(
            b.submit(op(changes), |_, _| Ok(())),
            Err(Error::Missing { series: SPACE, .. })
        ));
    }
    assert!(b.is_empty());
    Ok(())
}

#[test]
fn directory_laws_see_the_whole_operation() -> Result<()> {
    let (_file, mut e) = File::create("directories");
    let mut b = e.open_block(1, 2)?;
    let space = b.submit(op(vec![create("default")]), |_, _| Ok(()))?[0].entity_id;
    let dir = |id, key: &str, parent_id| {
        Entity::from(VaultDirectory::from(LogicalVaultDirectory {
            id,
            key: FileName(key.into()),
            space_id: SpaceNumber(space),
            parent_id,
        }))
    };
    let parent =
        b.submit(op(vec![Mutation::Create(dir(0, "a", None))]), |_, _| Ok(()))?[0].entity_id;
    let child = b.submit(
        op(vec![Mutation::Create(dir(0, "b", Some(parent)))]),
        |_, _| Ok(()),
    )?[0]
        .entity_id;
    let cycle = Mutation::Update {
        entity: dir(parent, "a", Some(child)),
        version: 2,
    };
    assert!(matches!(
        b.submit(op(vec![cycle]), |_, _| Ok(())),
        Err(Error::Law(&law::VAULT_DIRECTORY_NO_PARENT_CYCLE))
    ));
    let delete = Mutation::Delete {
        entity_type: EntityType::VaultDirectory,
        id: parent,
        version: 2,
    };
    assert!(matches!(
        b.submit(op(vec![delete.clone()]), |_, _| Ok(())),
        Err(Error::Referenced { .. })
    ));
    let collision = Mutation::Create(
        PlainValue::from(LogicalPlainValue {
            id: 0,
            space_id: SpaceNumber(space),
            value: "text".into(),
        })
        .into(),
    );
    let placement = Mutation::Create(plain_placement(0, space, "a").into());
    assert!(
        b.submit(
            op(vec![collision.clone(), placement.clone()]),
            |_, _| Ok(())
        )
        .is_err()
    );
    b.submit(
        op(vec![
            delete,
            Mutation::Update {
                entity: dir(child, "b", None),
                version: 2,
            },
            collision,
            placement,
        ]),
        |_, _| Ok(()),
    )?;
    b.commit(&mut Log::default())?;
    assert!(e.latest::<VaultDirectory>(parent)?.unwrap().value.is_none());
    assert_eq!(e.indexes().laws.files.vault.len(), 2);
    Ok(())
}
fn allow_nodes() -> NodeAccessPolicy {
    NodeAccessPolicy {
        id: 1,
        name: Name("default".into()),
        disabled: false,
        builtin: NodeAccessBuiltin::Default,
        nodes: NodeAccessPolicyNodes::AllNodes(AllNodes { excluding: vec![] }),
        rule: NodeAccessRule {
            effect: NodeAccessEffect::Allow,
            selector: NodeAccessSelector {
                permissions: NodeAccessSelectorPermissions::ExactNodePermissions(
                    ExactNodePermissions {
                        permissions: vec![NodePermission::RunDeployments],
                    },
                ),
                spaces: NodeAccessSelectorSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
            },
        },
    }
}

#[test]
fn submitted_status_batch_is_ordered_owned_and_atomic() -> Result<()> {
    let (file, mut e) = File::create("statuses");
    let mut b = e.open_block(1, 10)?;
    let i = Instance {
        id: 2,
        node_id: 1,
        instance_ordinal: 0,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
            Mutation::Create(crate::tests::deployment(2, 1, 1).into()),
            Mutation::Create(i.into()),
        ],
    )?;
    let status = |time| {
        Entity::from(InstanceStatus::from(
            datamodel::entities::reported::LogicalInstanceStatus {
                instance_id: 2,
                updated_at: time,
                preparer: None,
                runner: None,
            },
        ))
    };
    let operation = |author, version| {
        let mut request = op(vec![
            Mutation::Create(status(100)),
            Mutation::Update {
                entity: status(110),
                version,
            },
        ]);
        request.header = EventHeader {
            author,
            author_kind: AuthorKind::Node,
            session: None,
            author_time: 1,
            nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
            operation_id: submission::INSTANCE_STATUSES,
        };
        request
    };
    assert!(matches!(
        b.submit(operation(2, 2), |_, _| Ok(())),
        Err(Error::Denied)
    ));
    assert!(matches!(
        b.submit(operation(1, 3), |_, _| Ok(())),
        Err(Error::Version { .. })
    ));
    assert!(b.latest::<InstanceStatus>(2)?.is_none());
    b.submit(operation(1, 2), |_, _| Ok(()))?;
    let block = b.commit(&mut Log::default())?;
    assert_eq!(
        block.writes.iter().filter(|w| w.touches_reported()).count(),
        1
    );
    drop(e);
    let mut e = file.reopen();
    e.replay(&block)?;
    assert_eq!(e.history::<InstanceStatus>(2)?.len(), 2);
    assert_eq!(
        e.latest::<InstanceStatus>(2)?.unwrap().value,
        Some(InstanceStatus::borrow(&status(110)).clone())
    );
    assert_eq!(e.indexes().entities.versions[&(INSTANCE_STATUS, 2)], 2);
    Ok(())
}

#[test]
fn sealed_secret_survives_a_rename_and_a_replay() -> Result<()> {
    // The fixture establishes its keys without a mint, so only the block
    // of the secret is replayed under its laws. A copy of the store
    // accepts only requests newer than its head.
    let (file, mut e) = File::create("secret");
    e.write(10, fixture_vault)?;
    e.commit(&mut Log::default())?;
    e.sync()?;
    let copy = File(file.0.with_extension("replay"));
    std::fs::copy(&file.0, &copy.0).unwrap();
    let mut b = e.open_block(1, 11)?;
    let mut secret = Secret::from(LogicalSecret {
        id: 0,
        space_id: Some(SpaceNumber(1)),
        purpose: None,
        ingress_hostname: None,
        sealed: None,
    });
    let mut request = op(vec![
        Mutation::Create(secret.clone().into()),
        Mutation::Create(secret_placement(0, Some(SpaceNumber(1)), "token").into()),
    ])
    .at(11);
    request.header.operation_id = submission::SECRET_VALUE;
    let sealed = crate::tests::content(Some(SpaceNumber(1)));
    b.submit_value(
        request,
        |_, _| Ok(()),
        |id, _| {
            assert_eq!(id, 1);
            Ok(sealed.clone())
        },
    )?;
    secret.unredacted.id = 1;
    let renamed = secret_placement(1, Some(SpaceNumber(1)), "renamed");
    let rename = |entity: SecretPlacement| {
        op(vec![Mutation::Update {
            entity: entity.into(),
            version: 2,
        }])
        .at(11)
    };
    b.submit(rename(renamed.clone()), |_, _| Ok(()))?;
    let stale = secret_placement(1, Some(SpaceNumber(1)), "stale");
    assert!(matches!(
        b.submit(rename(stale), |_, _| Ok(())),
        Err(Error::Version { .. })
    ));
    let block = b.commit(&mut Log::default())?;
    let mut bytes = vec![];
    encode_block(&block, &mut bytes);
    drop(e);
    let mut e = copy.reopen();
    e.replay_encoded(&bytes)?;
    secret.redacted.sealed = Some(sealed);
    assert_eq!(e.latest::<Secret>(1)?.unwrap().value, Some(secret));
    assert_eq!(e.history::<Secret>(1)?.len(), 1);
    assert_eq!(
        e.latest::<SecretPlacement>(1)?.unwrap().value,
        Some(renamed)
    );
    assert_eq!(e.history::<SecretPlacement>(1)?.len(), 2);
    Ok(())
}

fn domain_policy(id: u64) -> DomainAllocation {
    DomainAllocation {
        id,
        space_id: SpaceNumber(1),
        domains: vec![DomainPattern("example.org".into())],
    }
}

#[test]
fn policy_writes_recheck_current_ingresses_and_placements() -> Result<()> {
    let (_file, mut e) = File::create("policy");
    let mut b = e.open_block(1, 10)?;
    let d = crate::tests::deployment(0, 1, 1);
    let policy = domain_policy(0);
    let mut nodes = allow_nodes();
    nodes.builtin = NodeAccessBuiltin::None;
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(nodes.into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
        ],
    )?;
    b.submit(op(vec![Mutation::Create(d.into())]), |_, _| Ok(()))?;
    let create = Mutation::Create(crate::tests::https(2, "/").into());
    assert!(b.submit(op(vec![create.clone()]), |_, _| Ok(())).is_err());
    b.submit(op(vec![create, Mutation::Create(policy.into())]), |_, _| {
        Ok(())
    })?;
    assert_eq!(b.view().require::<Instance>(2)?.deployment.deployment_id, 2);
    for entity_type in [EntityType::DomainAllocation, EntityType::NodeAccessPolicy] {
        assert!(
            b.submit(
                op(vec![Mutation::Delete {
                    entity_type,
                    id: 1,
                    version: 2
                }]),
                |_, _| Ok(())
            )
            .is_err()
        );
    }
    assert!(b.view().can_run(1, SpaceNumber(1))?);
    assert!(b.view().can_publish(SpaceNumber(1), "example.org")?);
    b.submit(
        op(vec![
            Mutation::Delete {
                entity_type: EntityType::Ingress,
                id: 1,
                version: 2,
            },
            Mutation::Delete {
                entity_type: EntityType::DomainAllocation,
                id: 1,
                version: 2,
            },
        ]),
        |_, _| Ok(()),
    )?;
    assert!(!b.view().can_publish(SpaceNumber(1), "example.org")?);
    assert_eq!(
        b.view().require::<Instance>(2)?.state,
        InstanceTarget::RunServing
    );
    b.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn an_excluding_selector_covers_everything_but_what_it_names() -> Result<()> {
    let (_file, mut e) = File::create("policy-excluding");
    let mut b = e.open_block(1, 10)?;
    let mut nodes = allow_nodes();
    nodes.id = 0;
    nodes.builtin = NodeAccessBuiltin::None;
    nodes.nodes = NodeAccessPolicyNodes::AllNodes(AllNodes { excluding: vec![1] });
    let mut domains = domain_policy(0);
    domains.domains = vec![
        DomainPattern("*.internal.example.org".into()),
        DomainPattern("example.org".into()),
    ];
    fixture(&mut b, vec![Mutation::Create(space(1, "default").into())])?;
    let created = b.submit(
        op(vec![
            Mutation::Create(nodes.clone().into()),
            Mutation::Create(domains.into()),
        ]),
        |_, _| Ok(()),
    )?;
    nodes.id = created[0].entity_id;
    assert!(!b.view().can_run(1, SpaceNumber(1))?);
    let publish = |b: &WriteContext<'_>, host: &str| b.view().can_publish(SpaceNumber(1), host);
    assert!(publish(&b, "example.org")?);
    assert!(publish(&b, "db.internal.example.org")?);
    assert!(publish(&b, "a.db.internal.example.org")?);
    assert!(!publish(&b, "internal.example.org")?);
    assert!(!publish(&b, "other.example.org")?);

    let mut update = |nodes: &NodeAccessPolicy, version| {
        b.submit(
            op(vec![Mutation::Update {
                entity: nodes.clone().into(),
                version,
            }]),
            |_, _| Ok(()),
        )?;
        b.view().can_run(1, SpaceNumber(1))
    };
    nodes.nodes = NodeAccessPolicyNodes::AllNodes(AllNodes { excluding: vec![] });
    assert!(update(&nodes, 2)?);
    nodes.rule.selector.permissions =
        NodeAccessSelectorPermissions::AllNodePermissions(AllNodePermissions {
            excluding: vec![NodePermission::RunDeployments],
        });
    assert!(!update(&nodes, 3)?);
    nodes.rule.selector.permissions =
        NodeAccessSelectorPermissions::AllNodePermissions(AllNodePermissions { excluding: vec![] });
    assert!(update(&nodes, 4)?);
    Ok(())
}

#[test]
fn rebuilding_the_whole_log_matches_incremental_sync_across_pages() -> Result<()> {
    let cluster::Cluster {
        file,
        engine: mut e,
        mut log,
        ..
    } = cluster::default_cluster("multi");
    let mut b = e.open_block(1, 1)?;
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(config().into()),
        ],
    )?;
    b.commit(&mut log)?;
    for version in 1..=32 {
        let mut b = e.open_block(1, i64::from(version) + 1)?;
        let mut changes = vec![];
        for id in 1..=3 {
            let value = Entity::from(PlainValue::from(LogicalPlainValue {
                id: if version == 1 { 0 } else { id },
                space_id: SpaceNumber(1),
                value: format!("entry-{id}-version-{version}-").repeat(130),
            }));
            changes.push(if version == 1 {
                Mutation::Create(value)
            } else {
                Mutation::Update {
                    entity: value,
                    version,
                }
            });
            if version == 1 {
                changes.push(Mutation::Create(
                    plain_placement(0, 1, &format!("entry-{id}")).into(),
                ));
            }
        }
        b.submit(op(changes).at(b.time()), |_, _| Ok(()))?;
        b.commit(&mut log)?;
        if version % 8 == 0 {
            e.close()?;
            e = file.reopen();
            e.start_primary(1, 1, i64::from(version) + 1)?;
        }
    }
    let rebuilt = File(file.0.with_extension("rebuilt"));
    let other = Engine::rebuild(&rebuilt.0, PageSize::new(16384).unwrap(), &log.blocks)?;
    drop(other);
    let mut other = rebuilt.reopen();
    assert_eq!(other.head(), e.head());
    assert_eq!(other.indexes().laws, e.indexes().laws);
    assert_eq!(other.indexes().entities, e.indexes().entities);
    assert_eq!(other.history::<PlainValue>(3)?, e.history::<PlainValue>(3)?);
    assert_eq!(other.history::<PlainValue>(3)?.len(), 32);
    other.start_primary(1, 1, 50)?;
    assert_eq!(other.open_block(2, 50)?.next_id(PLAIN_VALUE), 4);
    Ok(())
}

#[test]
fn a_file_cannot_be_deleted_while_an_older_deployment_still_runs_it() -> Result<()> {
    let (_file, mut e) = File::create("pinned-file");
    let mut b = e.open_block(1, 100)?;
    let file = PlainValue::from(LogicalPlainValue {
        id: 1,
        space_id: SpaceNumber(2),
        value: "db".into(),
    });
    let mut d = crate::tests::deployment(2, 2, 1);
    d.unredacted.dependencies.plain_values.push(PlainValueRef {
        plain_value_id: 1,
        version: PositiveU32(1),
    });
    let spec = d.redacted.spec.as_container_mut();
    spec.container.runtime.env_vars.insert(
        EnvKey("DB".into()),
        ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
            plain_value_index: 0,
        }),
    );
    let mut i = Instance {
        id: 2,
        node_id: 1,
        instance_ordinal: 0,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(space(2, "app").into()),
            Mutation::Create(config().into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1, 2]).into()),
            Mutation::Create(file.into()),
            Mutation::Create(plain_placement(1, 2, "endpoint").into()),
            Mutation::Create(d.into()),
            Mutation::Create(i.clone().into()),
        ],
    )?;
    b.commit(&mut Log::default())?;
    let mut b = e.open_block(1, 200)?;
    let mut released = crate::tests::deployment(2, 2, 1);
    released.unredacted.scheduling.running = false;
    b.submit(
        op(vec![Mutation::Update {
            entity: released.into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    let remove_name = Mutation::Delete {
        entity_type: EntityType::PlainValuePlacement,
        id: 1,
        version: 2,
    };
    let delete = Mutation::Delete {
        entity_type: EntityType::PlainValue,
        id: 1,
        version: 2,
    };
    assert!(matches!(
        b.submit(op(vec![remove_name.clone(), delete.clone()]), |_, _| Ok(())),
        Err(Error::Referenced {
            series: PLAIN_VALUE,
            id: 1,
            ..
        })
    ));
    i.id = 2;
    i.state = InstanceTarget::Finalized;
    i.ending = Some(InstanceEnding::Confirmed);
    fixture(
        &mut b,
        vec![
            Mutation::Update {
                entity: i.into(),
                version: 3,
            },
            remove_name,
            delete,
            Mutation::Delete {
                entity_type: EntityType::Source,
                id: 1,
                version: 2,
            },
            Mutation::Delete {
                entity_type: EntityType::Deployment,
                id: 2,
                version: 3,
            },
            Mutation::Delete {
                entity_type: EntityType::Space,
                id: 2,
                version: 2,
            },
        ],
    )?;
    b.commit(&mut Log::default())?;
    assert_eq!(e.live(SPACE).count(), 1);
    assert!(!e.indexes().entities.live(DEPLOYMENT, 2));
    assert!(e.indexes().entities.deleted.contains(&(PLAIN_VALUE, 1)));
    Ok(())
}

#[test]
fn plain_value_names_follow_versions_across_moves_swaps_and_replay() -> Result<()> {
    let cluster::Cluster {
        file,
        mut engine,
        mut log,
        ..
    } = cluster::default_cluster("rename");
    let value = |id| {
        Mutation::Create(
            PlainValue::from(LogicalPlainValue {
                id,
                space_id: SpaceNumber(1),
                value: "unchanged".into(),
            })
            .into(),
        )
    };
    let placement = |plain_value_id, name: &str, directory_id| {
        PlainValuePlacement::from(LogicalPlainValuePlacement {
            plain_value_id,
            space_id: SpaceNumber(1),
            key: FileName(name.into()),
            directory_id,
        })
    };
    let key = |name: &str, dir| (Some(SpaceNumber(1)), dir, FileName(name.into()));
    let alpha = key("alpha", None);
    let beta = key("beta", Some(1));
    let mut b = engine.open_block(1, 1)?;
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(
                VaultDirectory::from(LogicalVaultDirectory {
                    id: 1,
                    space_id: SpaceNumber(1),
                    parent_id: None,
                    key: FileName("dir".into()),
                })
                .into(),
            ),
            value(6),
            Mutation::Create(placement(6, "alpha", None).into()),
            value(7),
            Mutation::Create(placement(7, "beta", Some(1)).into()),
        ],
    )?;
    b.commit(&mut log)?;
    engine.sync()?;
    let swap = || {
        op(vec![
            Mutation::Update {
                entity: placement(6, "beta", Some(1)).into(),
                version: 2,
            },
            Mutation::Update {
                entity: placement(7, "alpha", None).into(),
                version: 2,
            },
        ])
    };
    let mut b = engine.open_block(1, 2)?;
    b.submit(swap(), |before, _| {
        assert_eq!(
            before.view().vault_entry(&alpha),
            Some(VaultEntry::PlainValue(6))
        );
        Ok(())
    })?;
    assert_eq!(
        b.view().vault_entry(&alpha),
        Some(VaultEntry::PlainValue(7))
    );
    assert_eq!(b.view().vault_entry(&beta), Some(VaultEntry::PlainValue(6)));
    let held = b
        .latest_view::<PlainValuePlacement>(6)?
        .unwrap()
        .value
        .unwrap();
    assert_eq!(held.redacted().key(), "beta");
    drop(b);
    assert_eq!(
        engine
            .latest_view::<PlainValuePlacement>(6)?
            .unwrap()
            .value
            .unwrap()
            .redacted()
            .key(),
        "alpha"
    );
    assert_eq!(
        engine.indexes().laws.files.vault[&alpha],
        VaultEntry::PlainValue(6)
    );
    let mut b = engine.open_block(1, 2)?;
    b.submit(swap().at(2), |_, _| Ok(()))?;
    let rename = |name: &str| Mutation::Update {
        entity: placement(6, name, Some(1)).into(),
        version: 3,
    };
    let rejected = op(vec![
        rename("bad"),
        value(0),
        Mutation::Create(placement(0, "orphan", Some(99)).into()),
    ]);
    assert!(matches!(
        b.submit(rejected, |_, _| Ok(())),
        Err(Error::Missing {
            series: VAULT_DIRECTORY,
            id: 99
        })
    ));
    assert_eq!(b.next_id(PLAIN_VALUE), 8);
    assert_eq!(b.view().vault_entry(&beta), Some(VaultEntry::PlainValue(6)));
    assert_eq!(b.view().vault_entry(&key("bad", Some(1))), None);
    b.submit(op(vec![rename("gamma")]).at(2), |_, _| Ok(()))?;
    assert_eq!(
        b.view()
            .pinned_view::<PlainValuePlacement>(6, 1)?
            .redacted()
            .key(),
        "alpha"
    );
    assert_eq!(
        b.view()
            .pinned_view::<PlainValuePlacement>(6, 2)?
            .redacted()
            .key(),
        "beta"
    );
    assert_eq!(
        b.view()
            .require_view::<PlainValuePlacement>(6)?
            .redacted()
            .key(),
        "gamma"
    );
    assert_eq!(b.view().vault_entry(&beta), None);
    assert_eq!(
        b.view().vault_entry(&key("gamma", Some(1))),
        Some(VaultEntry::PlainValue(6))
    );
    let second = b.commit(&mut log)?;
    assert_eq!(second.writes.len(), 2);
    let vault = &engine.indexes().laws.files.vault;
    assert_eq!(vault[&alpha], VaultEntry::PlainValue(7));
    assert_eq!(vault[&key("gamma", Some(1))], VaultEntry::PlainValue(6));
    assert!(!vault.contains_key(&beta));
    assert_eq!(
        engine.version::<PlainValuePlacement>(6, 1)?.unwrap().value,
        Some(placement(6, "alpha", None))
    );
    assert_eq!(
        engine.version::<PlainValuePlacement>(6, 2)?.unwrap().value,
        Some(placement(6, "beta", Some(1)))
    );
    assert_eq!(engine.history::<PlainValue>(6)?.len(), 1);
    assert_eq!(engine.history::<PlainValue>(7)?.len(), 1);
    let snapshot = File(file.0.with_extension("snapshot"));
    std::fs::copy(&file.0, &snapshot.0).unwrap();
    let mut recovered = snapshot.reopen();
    recovered.verify_next(&second)?;
    assert_eq!(
        recovered.indexes().laws.files.vault[&alpha],
        VaultEntry::PlainValue(6)
    );
    recovered.catch_up(&log.blocks[1..])?;
    assert_eq!(recovered.indexes().laws, engine.indexes().laws);
    drop(recovered);
    let mut b = engine.open_block(1, 3)?;
    b.submit(
        op(vec![Mutation::Update {
            entity: placement(6, "last", None).into(),
            version: 4,
        }]),
        |_, _| Ok(()),
    )?;
    b.submit(
        op(vec![
            Mutation::Delete {
                entity_type: EntityType::PlainValuePlacement,
                id: 6,
                version: 5,
            },
            Mutation::Delete {
                entity_type: EntityType::PlainValue,
                id: 6,
                version: 2,
            },
        ]),
        |_, _| Ok(()),
    )?;
    b.commit(&mut log)?;
    engine.close()?;
    let engine = file.reopen();
    let rebuilt_path = file.0.with_extension("rebuilt");
    let rebuilt = Engine::rebuild(&rebuilt_path, PageSize::new(16384).unwrap(), &log.blocks)?;
    assert_eq!(rebuilt.indexes().laws, engine.indexes().laws);
    assert_eq!(rebuilt.indexes().entities, engine.indexes().entities);
    assert_eq!(
        rebuilt.history::<PlainValuePlacement>(6)?,
        engine.history::<PlainValuePlacement>(6)?
    );
    assert!(
        engine
            .latest::<PlainValuePlacement>(6)?
            .unwrap()
            .value
            .is_none()
    );
    assert!(engine.latest::<PlainValue>(6)?.unwrap().value.is_none());
    assert_eq!(held.redacted().key(), "beta");
    for store in [&engine, &rebuilt] {
        let history = store.history_view::<PlainValuePlacement>(6)?;
        let records = store.history::<PlainValuePlacement>(6)?;
        assert_eq!(history.len(), records.len());
        for (row, owned) in history.into_iter().zip(records) {
            assert_eq!(row.metadata, owned.metadata);
            assert_eq!(
                row.value.map(|v| v.to_owned_record()).transpose()?,
                owned.value
            );
        }
        assert!(
            store
                .latest_view::<PlainValuePlacement>(6)?
                .unwrap()
                .value
                .is_none()
        );
    }
    assert_eq!(engine.indexes().laws.files.vault.len(), 2);
    std::fs::remove_file(rebuilt_path).unwrap();
    Ok(())
}

#[test]
fn authored_shape_precedes_admission_and_replay_keeps_explicit_clone_ids() -> Result<()> {
    let (file, mut engine) = File::create("clone");
    let mut log = Log::default();
    let mut b = engine.open_block(1, 10)?;
    let source = Mutation::Create(space(3, "old").into());
    assert!(
        b.submit(op(vec![source.clone()]), |_, _| panic!(
            "invalid shape reached admission"
        ))
        .is_err()
    );
    fixture(&mut b, vec![source])?;
    let clone = Mutation::Clone {
        entity: space(42, "copy").into(),
        source_id: 3,
    };
    fixture(&mut b, vec![clone])?;
    let block = b.commit(&mut log)?;
    drop(engine);
    let mut e = file.reopen();
    e.replay(&block)?;
    assert_eq!(
        e.latest::<Space>(42)?.unwrap().value,
        Some(space(42, "copy"))
    );
    e.start_primary(1, 1, 11)?;
    assert_eq!(e.open_block(1, 11)?.next_id(SPACE), 43);
    Ok(())
}

#[test]
fn node_reports_can_only_change_the_authors_reported_fields() -> Result<()> {
    let (_file, mut e) = File::create("node-report");
    let mut b = e.open_block(1, 10)?;
    let mut held = stored_node();
    held.set_profile(Some(inline_profile("ops", "ssh-ed25519 AAAA")));
    fixture(
        &mut b,
        vec![Mutation::Update {
            entity: held.clone().into(),
            version: 2,
        }],
    )?;
    let mut n = held.clone();
    n.unredacted.reported.host_addresses =
        vec![NodeReportedHostAddresses::IPv4Address(IPv4Address {
            octets: [10, 0, 0, 9],
        })];
    let update = |n: Node| Mutation::Update {
        entity: n.into(),
        version: 3,
    };
    let report = |author, operation_id, mutation| {
        let mut r = op(vec![mutation]);
        r.header.author_kind = AuthorKind::Node;
        r.header.author = author;
        r.header.session = None;
        r.header.operation_id = operation_id;
        r
    };
    assert!(
        b.submit(op(vec![update(n.clone())]), |_, _| Ok(()))
            .is_err()
    );
    assert!(matches!(
        b.submit(
            report(2, submission::NODE_REPORT, update(n.clone())),
            |_, _| Ok(())
        ),
        Err(Error::Denied)
    ));
    let mut invalid = n.clone();
    invalid.unredacted.operator.name = Label("invalid".into());
    let mut rekeyed = n.clone();
    rekeyed.unredacted.reported.wg_public_key = [8; 32];
    let mut renamed = n.clone();
    renamed.unredacted.reported.tls_key_fingerprint = [8; 32];
    for fixed in [invalid, rekeyed, renamed] {
        assert!(matches!(
            b.submit(
                report(1, submission::NODE_REPORT, update(fixed)),
                |_, _| Ok(())
            ),
            Err(Error::Denied)
        ));
    }
    let mut edited = n.clone();
    edited.set_profile(Some(inline_profile("ops", "ssh-ed25519 BBBB")));
    assert!(matches!(
        b.submit(
            report(1, submission::NODE_REPORT, update(edited)),
            |_, _| Ok(())
        ),
        Err(Error::Law(&law::NODE_PROFILE_FROM_ENTITY_WRITE))
    ));
    b.submit(
        report(1, submission::NODE_REPORT, update(n.clone())),
        |_, _| Ok(()),
    )?;
    let status =
        NodeReportedStatus::from(datamodel::entities::reported::LogicalNodeReportedStatus {
            node_id: 1,
            node_version: PositiveU32(3),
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
    b.submit(
        report(
            1,
            submission::NODE_STATUS,
            Mutation::Create(status.clone().into()),
        ),
        |_, _| Ok(()),
    )?;
    b.commit(&mut Log::default())?;
    assert_eq!(e.latest::<Node>(1)?.unwrap().value, Some(n));
    assert_eq!(
        e.latest::<NodeReportedStatus>(1)?.unwrap().value,
        Some(status)
    );
    Ok(())
}

#[test]
fn members_hold_distinct_wireguard_keys_and_report_addresses_in_form() -> Result<()> {
    use NodeLifecycleStatus::*;
    let (_file, mut e) = File::create("node-wg-key");
    let mut b = e.open_block(1, 10)?;
    let row = |id: u64, status, key: u8| {
        let mut n = node();
        n.unredacted.id = id;
        n.unredacted.signing_key = cluster::node_key(&cluster::pair(id as u8 + 10));
        n.unredacted.status = status;
        n.unredacted.operator.name = Label(format!("node-{id}"));
        n.unredacted.reported.tls_key_fingerprint = [id as u8; 32];
        n.unredacted.reported.wg_public_key = [key; 32];
        n
    };
    let update = |n: Node, version| Mutation::Update {
        entity: n.into(),
        version,
    };
    let report = |n: Node, version| {
        let mut r = op(vec![update(n, version)]);
        r.header.author_kind = AuthorKind::Node;
        r.header.author = 2;
        r.header.session = None;
        r.header.operation_id = submission::NODE_REPORT;
        r
    };
    let taken = |r: Result<()>| matches!(r, Err(Error::Law(&law::NODE_MEMBER_WG_PUBLIC_KEY)));
    let outcome = |r: Result<_>| r.map(|_: Vec<datamodel::block::MutationHeader>| ());

    let mut pending = row(3, EnrollmentRequested, 7);
    pending.unredacted.operator.enrolled_time = None;
    let mut cancelled = pending.clone();
    cancelled.unredacted.id = 4;
    cancelled.unredacted.status = EnrollmentCancelled;
    cancelled.unredacted.operator.name = Label("node-4".into());
    cancelled.unredacted.reported.tls_key_fingerprint = [4; 32];
    fixture(
        &mut b,
        vec![
            Mutation::Create(row(2, MemberActive, 2).into()),
            Mutation::Create(pending.clone().into()),
            Mutation::Create(cancelled.into()),
            Mutation::Create(row(5, MemberEvicted, 7).into()),
        ],
    )?;
    b.commit(&mut Log::default())?;
    let mut b = e.open_block(1, 11)?;
    for status in [MemberActive, MemberDraining] {
        assert!(taken(fixture(
            &mut b,
            vec![Mutation::Create(row(6, status, 2).into())]
        )));
    }

    let mut accepted = pending;
    accepted.unredacted.status = MemberActive;
    accepted.unredacted.operator.enrolled_time = Some(10);
    assert!(taken(outcome(
        b.submit(op(vec![update(accepted, 2)]), |_, _| Ok(()))
    )));

    let held = row(2, MemberActive, 2);
    let mut rekeyed = held.clone();
    rekeyed.unredacted.reported.wg_public_key = [3; 32];
    assert!(matches!(
        b.submit(report(rekeyed, 2), |_, _| Ok(())),
        Err(Error::Denied)
    ));

    let v4 = |octets| NodeReportedHostAddresses::IPv4Address(IPv4Address { octets });
    let mapped = std::net::Ipv4Addr::new(10, 0, 0, 1)
        .to_ipv6_mapped()
        .octets();
    let mut mapped_underlay = held.clone();
    mapped_underlay.unredacted.reported.underlay_address =
        NodeReportedUnderlayAddress::IPv6Address(IPv6Address { octets: mapped });
    let hosts = |addresses| {
        let mut n = held.clone();
        n.unredacted.reported.host_addresses = addresses;
        n
    };
    for refused in [
        mapped_underlay,
        hosts(vec![NodeReportedHostAddresses::IPv6Address(IPv6Address {
            octets: mapped,
        })]),
        hosts(vec![v4([10, 0, 0, 2]), v4([10, 0, 0, 1])]),
        hosts(vec![v4([10, 0, 0, 1]), v4([10, 0, 0, 1])]),
        hosts(vec![v4([10, 0, 0, 9]), v4([10, 0, 0, 10])]),
    ] {
        assert!(matches!(
            b.submit(report(refused, 2), |_, _| Ok(())),
            Err(Error::Rule(Rule::NodeReportForm))
        ));
    }

    let mut moved = hosts(vec![v4([10, 0, 0, 10]), v4([10, 0, 0, 9])]);
    b.submit(report(moved.clone(), 2), |_, _| Ok(()))?;

    moved.unredacted.status = MemberEvicted;
    fixture(&mut b, vec![update(moved, 3)])?;
    fixture(
        &mut b,
        vec![Mutation::Create(row(6, MemberActive, 2).into())],
    )?;
    b.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Node>(6)?.unwrap().value,
        Some(row(6, MemberActive, 2))
    );
    Ok(())
}

#[test]
fn signing_failure_discards_the_block_and_keeps_the_committed_owner() -> Result<()> {
    struct FailedSigner;
    impl BlockLog for FailedSigner {
        fn sign(&mut self, _: &Proposal) -> io::Result<NonEmptyBytes> {
            Err(io::Error::other("signing failed"))
        }
        fn append(&mut self, _: &Block) -> io::Result<()> {
            unreachable!()
        }
    }
    // Only a leader whose writes are verified signs the seal of each block.
    let cluster::Cluster {
        file: _file,
        engine: mut e,
        mut log,
        ..
    } = cluster::trusting(
        "failed-signature",
        datamodel::control::WriteTrust::VerifiedWrites,
    );
    let mut b = e.open_block(1, 10)?;
    b.submit(op(vec![create("default"), create("alpha")]), |_, _| Ok(()))?;
    b.commit(&mut log)?;
    let mut b = e.open_block(1, 11)?;
    b.submit(op(vec![rename(2, "beta", 2)]), |_, _| Ok(()))?;
    b.submit(op(vec![create("alpha")]), |_, _| Ok(()))?;
    let alpha = Label("alpha".into());
    let beta = Label("beta".into());
    assert_eq!(b.view().space(&alpha), Some(3));
    assert_eq!(b.view().space(&beta), Some(2));
    assert_eq!(b.engine.indexes().laws.names.spaces[&alpha], 2);
    assert!(matches!(b.commit(&mut FailedSigner), Err(Error::Log(_))));
    let mut next = e.open_block(1, 12)?;
    assert_eq!(next.view().space(&alpha), Some(2));
    assert_eq!(next.view().space(&beta), None);
    assert_eq!(next.next_id(SPACE), 3);
    next.submit(op(vec![rename(2, "beta", 2)]), |_, _| Ok(()))?;
    next.commit(&mut log)?;
    assert_eq!(e.indexes().laws.names.space(&beta), Some(2));
    Ok(())
}

#[test]
fn the_node_of_the_leader_stays_an_active_member_in_authored_and_internal_node_writes() -> Result<()>
{
    use NodeLifecycleStatus::{MemberDraining, MemberEvicted};
    let (_file, mut e) = File::create("control-member-active");
    let primary = stored_node();
    let mut worker = cluster::member_node(&cluster::pair(2), 2, true);
    worker.unredacted.id = 2;
    let mut b = e.open_block(1, 10)?;
    fixture(&mut b, vec![Mutation::Create(worker.clone().into())])?;
    b.commit(&mut Log::default())?;

    let mut b = e.open_block(1, 11)?;
    let update = |mut node: Node, status| {
        node.unredacted.status = status;
        Mutation::Update {
            entity: node.into(),
            version: 2,
        }
    };
    for (status, law) in [
        (MemberDraining, &law::NODE_CONTROL_MEMBER_ACTIVE),
        (MemberEvicted, &law::NODE_EVICTION_NEEDS_NO_APPOINTMENT),
    ] {
        let invalid = update(primary.clone(), status);
        let batch = op(vec![
            update(worker.clone(), MemberDraining),
            invalid.clone(),
        ]);
        assert!(matches!(
            b.submit(batch, |_, _| Ok(())),
            Err(Error::Law(refused)) if refused == law
        ));
        assert!(matches!(
            fixture(&mut b, vec![invalid]),
            Err(Error::Law(refused)) if refused == law
        ));
        assert!(b.is_empty());
        assert_eq!(b.view().latest::<Node>(1)?, Some(primary.clone()));
        assert_eq!(b.view().latest::<Node>(2)?, Some(worker.clone()));
    }
    // The record of an evicted node states no principal. The refusal reads
    // the principal of the version before.
    let unbound = primary.clone();
    assert!(matches!(
        fixture(&mut b, vec![update(unbound, MemberEvicted)]),
        Err(Error::Law(&law::NODE_EVICTION_NEEDS_NO_APPOINTMENT))
    ));
    b.submit(op(vec![update(worker, MemberDraining)]), |_, _| Ok(()))?;
    b.commit(&mut Log::default())?;
    assert_eq!(e.history::<Node>(1)?.len(), 1);
    assert_eq!(
        e.latest::<Node>(2)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        MemberDraining
    );
    Ok(())
}

#[test]
fn deployment_mounts_see_the_complete_proposal_in_both_directions() -> Result<()> {
    let (_file, mut e) = File::create("deployment-mounts");
    let mut b = e.open_block(1, 100)?;
    let mut consumer = crate::tests::deployment(2, 1, 1);
    let mut provider = crate::tests::deployment(3, 1, 1);
    provider.unredacted.name = DeploymentName("data".into());
    consumer
        .unredacted
        .dependencies
        .volumes
        .push(DeploymentVolume {
            deployment_id: provider.unredacted.id,
        });
    let spec = consumer.redacted.spec.as_container_mut();
    spec.container
        .runtime
        .cross_deployment_mounts
        .push(CrossDeploymentMount {
            volume_index: 0,
            container_path: ContainerPath("/shared".into()),
            permission: FilePermission::ReadOnly,
        });
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
            Mutation::Create(consumer.into()),
            Mutation::Create(provider.clone().into()),
        ],
    )?;
    b.commit(&mut Log::default())?;

    e.start_primary(1, 1, 101)?;
    let mut b = e.open_block(1, 101)?;
    (
        provider
            .redacted
            .spec
            .as_container_mut()
            .container
            .runtime
            .default_volume,
        provider
            .unredacted
            .spec
            .as_container_mut()
            .container
            .runtime
            .default_volume,
    ) = datamodel::partitions::split_container_runtime_default_volume(
        ContainerRuntimeDefaultVolume::NoVolume(NoVolume {}),
    );
    let disable = Mutation::Update {
        entity: provider.into(),
        version: 2,
    };
    assert!(matches!(
        b.submit(op(vec![disable.clone()]), |_, _| Ok(())),
        Err(Error::Referenced {
            series: DEPLOYMENT,
            id: 3,
            ..
        })
    ));
    let unmount = Mutation::Update {
        entity: crate::tests::deployment(2, 1, 1).into(),
        version: 2,
    };
    b.submit(op(vec![disable, unmount]), |_, _| Ok(()))?;
    assert_eq!(
        b.view().referring_to(DEPLOYMENT, 3).collect::<Vec<_>>(),
        [(INSTANCE, 3)]
    );
    b.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn a_serving_ordinal_can_change_owners_in_one_operation() -> Result<()> {
    let (_file, mut e) = File::create("serving-ordinal");
    let mut b = e.open_block(1, 100)?;
    let mut first = Instance {
        id: 2,
        node_id: 1,
        instance_ordinal: 0,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
            Mutation::Create(crate::tests::deployment(2, 1, 1).into()),
            Mutation::Create(first.clone().into()),
        ],
    )?;

    let replace = Mutation::Create(
        Instance {
            id: 3,
            ..first.clone()
        }
        .into(),
    );
    assert!(matches!(
        fixture(&mut b, vec![replace.clone()]),
        Err(Error::Law(&law::INSTANCE_SERVING_SLOT))
    ));
    first.state = InstanceTarget::RunDraining;
    fixture(
        &mut b,
        vec![
            replace,
            Mutation::Update {
                entity: first.into(),
                version: 2,
            },
        ],
    )?;
    b.commit(&mut Log::default())?;
    assert_eq!(e.indexes().laws.deployments.serving[&(2, 0)], 3);
    Ok(())
}

#[test]
fn stream_root_binds_stored_counters_even_after_the_last_record_is_gone() -> Result<()> {
    use datamodel::storage::{EntitySeriesFacts, PrunedCount};
    use sha2::{Digest, Sha256};
    // All cases write the same space. Only the earlier facts of a series
    // that holds no record differ.
    let digest = |sum: Option<&NonEmptyBytes>, next: u64, entities: u64, versions: u64| {
        let mut input = sum.map_or_else(Vec::new, |v| v.0.clone());
        for n in [next, entities, versions] {
            input.extend(n.to_be_bytes());
        }
        <[u8; 32]>::from(Sha256::digest(input))
    };
    let mut roots = std::collections::BTreeSet::new();
    for sum in [None, Some(NonEmptyBytes(vec![0; 32]))] {
        for (next, entities, versions) in [(0, 0, 0), (7, 0, 0), (0, 1, 0), (0, 0, 1), (7, 2, 5)] {
            let (file, mut e) = File::create("root-counters");
            let facts = EntitySeriesFacts {
                group_hash: sum.clone(),
                next_entity_id: (next != 0).then_some(PositiveU64(next)),
                pruned: PrunedCount { entities, versions },
            };
            let mut bytes = vec![];
            facts.encode(&mut bytes);
            let state = e.db.state.facts.to_vec();
            let mut write = e.db.begin_write();
            write.set_facts(PLAIN_VALUE, bytes);
            write.commit(state)?;
            // The counter is a prospective retention input. Seal it before
            // reopening, since an unsealed change invalidates a checkpoint.
            assert_eq!(e.series_facts(PLAIN_VALUE), facts);
            let mut w = e.open_block(1, 1)?;
            fixture(&mut w, vec![Mutation::Create(space(1, "default").into())])?;
            let block = w.commit(&mut Log::default())?;
            let root = block.seal.core.state_root;
            assert!(roots.insert(root));
            assert_eq!(block.seal.reported.state_root, [0; 32]);
            let mut expected = Sha256::new();
            let mut bound = 0;
            for spec in series().into_iter().filter(|spec| !reported(spec.id)) {
                let stored = e.series_facts(spec.id);
                let stated = match spec.id {
                    PLAIN_VALUE if sum.is_none() && (next, entities, versions) == (0, 0, 0) => {
                        continue;
                    }
                    PLAIN_VALUE => digest(sum.as_ref(), next, entities, versions),
                    SPACE => digest(stored.group_hash.as_ref(), 2, 0, 0),
                    _ if stored == EntitySeriesFacts::decode(&[]).unwrap() => continue,
                    _ => digest(
                        stored.group_hash.as_ref(),
                        stored.next_entity_id.map_or(0, |n| n.0),
                        stored.pruned.entities,
                        stored.pruned.versions,
                    ),
                };
                expected.update(spec.id.to_be_bytes());
                expected.update(stated);
                bound += 1;
            }
            // The founding block wrote four series before the space.
            assert!(bound >= 5);
            let retained = <[u8; 32]>::from(expected.finalize());
            assert_eq!(root, e.authorisation.root(retained));
            e.close()?;
            assert_eq!(file.reopen().series_facts(PLAIN_VALUE), facts);
        }
    }
    Ok(())
}

#[test]
fn upload_confirmation_rechecks_content_and_inventory_coverage() -> Result<()> {
    use crate::archive::*;
    let (_dir, mut e) = File::create("metrics-inventory");
    let mut cfg = config();
    (cfg.redacted.settings.host, cfg.unredacted.settings.host) =
        datamodel::partitions::split_cluster_settings_host(ClusterSettingsHost::ManagedHost(
            ManagedHost {},
        ));
    cfg.redacted.settings.archive = ClusterSettingsArchive::ArchiveOn(ArchiveOn {
        store: ArchiveOnStore::HostStore(HostStore {}),
    });
    e.write(1, |w| fixture(w, vec![Mutation::Create(cfg.into())]))?;
    let location = ChunkLocation {
        local: true,
        archive: None,
    };
    let row = |hash| {
        NodeMetricsChunk::from(datamodel::entities::reported::LogicalNodeMetricsChunk {
            id: 0,
            node_id: 0,
            day: 2,
            seq: PositiveU32(1),
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(2),
            sha256: [hash; 32],
            location: location.clone(),
        })
    };
    let inventory = |rows| Inventory {
        from_day: 1,
        to_day: 2,
        node_metrics: Some(rows),
        ..Default::default()
    };
    let mut initial = inventory(vec![row(1)]);
    initial.deployment_metrics = Some(vec![DeploymentMetricsChunk::from(
        datamodel::entities::reported::LogicalDeploymentMetricsChunk {
            id: 0,
            node_id: 0,
            day: 1,
            deployment_id: 2,
            seq: PositiveU32(1),
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(2),
            sha256: [5; 32],
            location: location.clone(),
        },
    )]);
    assert_eq!(e.sync_chunks(1, 1, initial)?.created, 2);
    assert_eq!(e.sync_chunks(1, 1, inventory(vec![row(1)]))?.created, 0);
    let b = e.commit(&mut Log::default())?.unwrap();
    assert_eq!(
        b.writes.last().unwrap().header.operation_id,
        operations::system::RECONCILE_CHUNKS
    );
    let mut candidates = e.upload_candidates(1, WorkRequest::default())?;
    assert_eq!(candidates[0].reference().kind, Kind::DeploymentMetrics);
    let stale = candidates.pop().unwrap();
    assert!(
        e.sync_chunks(2, 1, inventory(vec![row(2), row(2)]))
            .is_err()
    );
    e.sync_chunks(2, 1, inventory(vec![row(2)]))?;
    assert_eq!(e.mark_archived(2, 1, PositiveU32(1), vec![stale])?, 0);
    assert_eq!(
        e.mark_archived(2, 1, PositiveU32(2), candidates.clone())?,
        0
    );
    assert_eq!(
        e.mark_archived(2, 1, PositiveU32(1), candidates.clone())?,
        1
    );
    let b = e.commit(&mut Log::default())?.unwrap();
    assert_eq!(
        b.writes[1].header.operation_id,
        operations::system::ARCHIVE_CHUNKS
    );
    let pending = e.upload_candidates(1, WorkRequest::default())?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].digest(), [2; 32]);
    assert!(
        e.upload_candidates(
            1,
            WorkRequest {
                exclude: vec![pending[0].reference()],
                limit: 1
            }
        )?
        .is_empty()
    );
    assert_eq!(e.sync_chunks(3, 1, inventory(vec![]))?.released, 1);
    assert_eq!(e.mark_archived(3, 1, PositiveU32(1), pending)?, 0);
    e.commit(&mut Log::default())?;
    assert!(e.upload_candidates(1, WorkRequest::default())?.is_empty());
    assert!(
        e.latest::<DeploymentMetricsChunk>(1)?
            .unwrap()
            .value
            .unwrap()
            .redacted
            .location
            .archive
            .is_some()
    );
    Ok(())
}

#[test]
fn a_node_pins_a_release_and_a_proxy_release() {
    use datamodel::laws as law;
    let held = node();
    let mut update = held.clone();
    let version = |v: &str| NonEmptyString(v.into());
    let check = |n: &Node| {
        validation::validate_operator_update(
            &datamodel::views::of(&held),
            &datamodel::views::of(n),
            1_000_000,
        )
    };
    let refused = |n: &Node, law: &'static law::Law| match check(n) {
        Err(Error::Law(found)) if std::ptr::eq(found, law) || found == law => {}
        other => panic!("expected the refusal {law:?}, found {other:?}"),
    };
    let release = NodeRelease {
        version: version("v0.2.1"),
        agent_sha256: [1; 32],
        reconciler_sha256: [2; 32],
        time: 1_000_000,
    };
    let proxy = |v: &str, sha256| NodeCapabilities {
        containers: Some(ContainerCapability {
            proxy: Some(ProxyRelease {
                version: version(v),
                sha256,
            }),
        }),
    };
    update.unredacted.release = Some(release.clone());
    update.unredacted.capabilities = proxy("v0.2.0", [3; 32]);
    check(&update).unwrap();

    // One release has one reconciler binary.
    update.unredacted.capabilities = proxy("v0.2.1", [3; 32]);
    refused(&update, &law::NODE_ONE_RECONCILER_OF_A_RELEASE);
    update.unredacted.capabilities = proxy("v0.2.1", [2; 32]);
    check(&update).unwrap();

    for bad in ["not/a/version", "-v1"] {
        update.unredacted.capabilities = proxy("v0.2.0", [3; 32]);
        update.unredacted.release.as_mut().unwrap().version = version(bad);
        refused(&update, &law::NODE_RELEASE_RELEASE_VERSION);
        update.unredacted.release = Some(release.clone());
        update.unredacted.capabilities = proxy(bad, [3; 32]);
        refused(&update, &law::PROXY_RELEASE_RELEASE_VERSION);
    }

    // The time of a stated release is the time of its block, within five
    // minutes.
    update.unredacted.capabilities = held.unredacted.capabilities.clone();
    for (time, accepted) in [
        (700_000, true),
        (1_300_000, true),
        (699_999, false),
        (1_300_001, false),
    ] {
        update.unredacted.release.as_mut().unwrap().time = time;
        if accepted {
            check(&update).unwrap();
        } else {
            refused(&update, &law::NODE_RELEASE_NEEDS_CURRENT_TIME);
        }
    }

    // A change of the proxy alone restates no release, so its time stands.
    let mut pinned = held.clone();
    pinned.unredacted.release = Some(NodeRelease { time: 5, ..release });
    let mut next = pinned.clone();
    next.unredacted.capabilities = proxy("v0.2.0", [3; 32]);
    validation::validate_operator_update(
        &datamodel::views::of(&pinned),
        &datamodel::views::of(&next),
        1_000_000,
    )
    .unwrap();

    // The capabilities of a node are fixed.
    let mut control = held.clone();
    control.unredacted.capabilities = NodeCapabilities::of(false);
    refused(&control, &law::NODE_CAPABILITIES_FIXED);
}
fn listen(value: &str) -> ListenAddress {
    value.parse().unwrap()
}
fn hosted(s: &mut ClusterSettings) -> &mut SelfHosted {
    let ClusterSettingsHost::SelfHosted(h) = &mut s.host else {
        unreachable!()
    };
    h
}
fn setting(value: &str) -> StringSetting {
    StringSetting {
        value: StringSettingValue::String(value.into()),
    }
}

fn private_host(c: &mut SystemConfig) -> &mut datamodel::partitions::redacted::SelfHosted {
    let datamodel::partitions::redacted::ClusterSettingsHost::SelfHosted(host) =
        &mut c.redacted.settings.host
    else {
        unreachable!()
    };
    host
}

#[test]
fn domain_allocations_exclude_competing_wildcards_and_exact_names() -> Result<()> {
    let (_file, mut e) = File::create("domain-overlap");
    let mut b = e.open_block(1, 100)?;
    let allocation = |space, domain: &str| {
        Mutation::Create(
            DomainAllocation {
                id: 0,
                space_id: SpaceNumber(space),
                domains: vec![DomainPattern(domain.into())],
            }
            .into(),
        )
    };
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(space(2, "test").into()),
        ],
    )?;
    b.submit(op(vec![allocation(1, "*.test.example.org")]), |_, _| Ok(()))?;
    for conflict in [
        "a.b.test.example.org",
        "*.example.org",
        "*.a.test.example.org",
        "*.test.example.org",
    ] {
        assert!(
            matches!(b.submit(op(vec![allocation(2,conflict)]), |_,_| Ok(())),
            Err(Error::Law(l)) if l == &law::DOMAIN_ALLOCATION_EXCLUSIVE)
        );
    }
    b.submit(op(vec![allocation(2, "test.example.org")]), |_, _| Ok(()))?;
    assert!(b.view().can_publish(SpaceNumber(2), "test.example.org")?);
    assert!(
        !b.view()
            .can_publish(SpaceNumber(2), "sub.test.example.org")?
    );
    Ok(())
}

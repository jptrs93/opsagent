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
mod authority;
mod core_replay;
mod permissions;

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
mod wakeup;

struct File(PathBuf);
impl File {
    fn create(name: &str) -> (Self, Engine) {
        let path = std::env::temp_dir().join(format!("engine-{}-{name}.mat", std::process::id()));
        let mut engine = Engine::create(&path, PageSize::new(16384).unwrap()).unwrap();
        engine.start_primary(1, 1, 0).unwrap();
        (Self(path), engine)
    }
    fn reopen(&self) -> Engine {
        Engine::open(&self.0, PageSize::new(16384).unwrap()).unwrap()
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
}
impl BlockLog for Log {
    fn sign(&mut self, p: &Proposal) -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(p.block_seq.0.to_be_bytes().to_vec()))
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
        session: Some(EventHeaderSession::UserSessionId(7)),
        author_time: 23,
        operation_id: submission::ENTITY_WRITES,
    }
}
fn op(changes: Vec<Mutation>) -> Operation {
    Operation {
        header: header(),
        changes,
        signature: None,
    }
}
// Seed explicit IDs and versions without running an operation's operators.
fn fixture(w: &mut WriteContext<'_>, changes: Vec<Mutation>) -> Result<()> {
    let delta = w.prepare_changes(changes)?;
    w.apply(header(), None, delta)?;
    Ok(())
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
    assert_eq!(e.indexes().laws, LawIndexes::default());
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
    assert_eq!(first.seal.core.write_seq, 3);
    let events = &first.core.as_ref().unwrap().events;
    assert_eq!(
        events[1].header.operation_id,
        crate::operations::system::PREPARE_CUSTODY
    );
    assert_eq!(events[1].header.author, 1);
    assert_eq!(events[1].mutations.len(), 2);
    assert!(matches!(
        e.current_key(Some(SpaceNumber(2))),
        Err(Error::Unavailable)
    ));
    assert_eq!(
        e.latest::<Space>(2)?.unwrap().metadata.acceptance.write_seq,
        3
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
    assert_eq!(e.head().unwrap().block_seq.0, 1);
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
    let mut b = e.open_block(0, 0)?;
    b.submit(op(vec![create("default")]), |_, _| Ok(()))?;
    let first = b.commit(&mut Log::default())?;
    drop(e);
    let mut e = file.reopen();
    let mut corrupt = first.clone();
    corrupt.seal.core.state_root[0] ^= 1;
    assert!(e.replay(&corrupt).is_err());
    let mut corrupt = first.clone();
    corrupt.reported = corrupt.core.take();
    assert!(e.replay(&corrupt).is_err());
    let mut bytes = vec![];
    encode_block(&first, &mut bytes);
    assert!(e.replay_encoded(&bytes[..bytes.len() - 1]).is_err());
    assert!(e.head().is_none());
    assert!(e.indexes().laws.names.spaces.is_empty());
    e.replay_encoded(&bytes)?;
    assert!(e.replay(&first).is_err());
    assert_eq!(e.head().unwrap().seal, first.seal);
    Ok(())
}

#[test]
fn uncertain_append_stops_publication_until_recovery() -> Result<()> {
    let (file, mut e) = File::create("append");
    let mut log = Log {
        fail: true,
        ..Default::default()
    };
    let mut b = e.open_block(1, 5)?;
    b.submit(op(vec![create("default")]), |_, _| Ok(()))?;
    assert!(matches!(b.commit(&mut log), Err(Error::Log(_))));
    assert!(e.head().is_none());
    assert!(e.indexes().laws.names.spaces.is_empty());
    assert!(matches!(e.open_block(1, 10), Err(Error::RecoveryRequired)));
    drop(e);
    let mut e = file.reopen();
    assert_eq!(e.catch_up(&log.blocks)?, 1);
    assert_eq!(e.indexes().laws.names.spaces.len(), 1);
    Ok(())
}

fn node() -> Node {
    Node::from(LogicalNode {
        signing_public_key: NonEmptyBytes(vec![1; 32]),
        id: 1,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label("primary".into()),
            enrolled_time: Some(0),
        },
        reported: NodeReported {
            key_material: None,
            identifier: "one".into(),
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [127, 0, 0, 1],
            }),
            wg_public_key: "public".into(),
            host_addresses: vec![],
            architecture: None,
            capacity: None,
            release: None,
        },
        invite: None,
        release: None,
        profile: None,
        capabilities: NodeCapabilities::of(true),
    })
}

#[test]
fn primary_without_worker_cannot_host_deployments() -> Result<()> {
    let (_file, mut e) = File::create("primary-only");
    let mut b = e.open_block(1, 100)?;
    let mut primary = node();
    primary.unredacted.capabilities = NodeCapabilities::of(false);
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(primary.into()),
            Mutation::Create(config().into()),
            Mutation::Create(allow_nodes().into()),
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
            Mutation::Create(node().into()),
            Mutation::Create(config().into()),
            Mutation::Create(allow_nodes().into()),
        ],
    )?;
    b.submit(op(vec![Mutation::Create(d.clone().into())]), |_, _| Ok(()))?;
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
        }]),
        |_, _| Ok(()),
    )?;
    let first = b.commit(&mut Log::default())?;
    assert_eq!(
        (first.seal.core.write_seq, first.seal.reported.write_seq),
        (5, 1)
    );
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
        1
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
        }]),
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
    let flag = BoolSetting {
        value: BoolSettingValue::Bool(false),
    };
    let text = StringSetting {
        value: StringSettingValue::String(String::new()),
    };
    SystemConfig::from(LogicalSystemConfig {
        custody_suite: CustodySuite::Standard,
        id: SingletonId(1),
        network_ula_prefix: [253, 1, 2, 3, 4, 5],
        settings: ClusterSettings {
            retention: RetentionPolicy::forever(),
            repo: RepoSettings { github_token: None },
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                require_passkey: flag,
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
            key: FileName("a".into()),
            directory_id: None,
            space_id: SpaceNumber(space),
            value: "text".into(),
        })
        .into(),
    );
    assert!(
        b.submit(op(vec![collision.clone()]), |_, _| Ok(()))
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
            Mutation::Create(node().into()),
            Mutation::Create(allow_nodes().into()),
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
    assert_eq!(block.seal.reported.write_seq, 1);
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
fn sealed_secret_survives_a_rename_without_logging_plaintext() -> Result<()> {
    let (file, mut e) = File::create("secret");
    let mut b = e.open_block(1, 10)?;
    b.submit(op(vec![create("default")]), |_, _| Ok(()))?;
    let plaintext = b"example plaintext";
    let mut secret = Secret::from(LogicalSecret {
        id: 0,
        space_id: Some(SpaceNumber(1)),
        key: FileName("token".into()),
        directory_id: None,
        value: Some(NonEmptyBytes(plaintext.to_vec())),
        sealed: None,
    });
    let mut request = op(vec![Mutation::Create(secret.clone().into())]);
    request.header.operation_id = submission::SECRET_VALUE;
    let sealed = crate::tests::content(Some(SpaceNumber(1)));
    b.submit_secret(
        request,
        |_, _| Ok(()),
        |id, bytes| {
            assert_eq!(id, 1);
            assert_eq!(bytes, plaintext);
            Ok(sealed.clone())
        },
    )?;
    secret.unredacted.id = 1;
    secret.redacted.value = None;
    secret.unredacted.key = FileName("renamed".into());
    let mut request = op(vec![Mutation::Update {
        entity: secret.clone().into(),
        version: 2,
    }]);
    request.header.operation_id = submission::SECRET_PLACEMENT;
    b.submit(request, |_, _| Ok(()))?;
    let block = b.commit(&mut Log::default())?;
    let mut bytes = vec![];
    encode_block(&block, &mut bytes);
    assert!(!bytes.windows(plaintext.len()).any(|w| w == plaintext));
    drop(e);
    let mut e = file.reopen();
    e.replay_encoded(&bytes)?;
    secret.redacted.sealed = Some(sealed);
    assert_eq!(e.latest::<Secret>(1)?.unwrap().value, Some(secret));
    Ok(())
}

fn domain_policy(id: u64) -> SpaceDomainPolicy {
    SpaceDomainPolicy {
        id,
        name: Name("published".into()),
        disabled: false,
        rule: SpaceDomainRule {
            effect: SpaceDomainEffect::Allow,
            selector: SpaceDomainSelector {
                spaces: SpaceDomainSelectorSpaces::AuthzSpaceValues(AuthzSpaceValues {
                    values: vec![SpaceNumber(1)],
                }),
                domains: SpaceDomainSelectorDomains::ExactDomains(ExactDomains {
                    domains: vec![DomainPattern("example.org".into())],
                }),
            },
        },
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
            Mutation::Create(node().into()),
            Mutation::Create(nodes.into()),
        ],
    )?;
    b.submit(op(vec![Mutation::Create(d.into())]), |_, _| Ok(()))?;
    let create = Mutation::Create(crate::tests::https(2, "/").into());
    assert!(b.submit(op(vec![create.clone()]), |_, _| Ok(())).is_err());
    b.submit(op(vec![create, Mutation::Create(policy.into())]), |_, _| {
        Ok(())
    })?;
    assert_eq!(b.view().require::<Instance>(2)?.deployment.deployment_id, 2);
    for entity_type in [EntityType::SpaceDomainPolicy, EntityType::NodeAccessPolicy] {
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
    assert!(
        b.view()
            .can_publish(SpaceNumber(1), &Hostname("example.org".into()))?
    );
    b.submit(
        op(vec![
            Mutation::Delete {
                entity_type: EntityType::Ingress,
                id: 1,
                version: 2,
            },
            Mutation::Delete {
                entity_type: EntityType::SpaceDomainPolicy,
                id: 1,
                version: 2,
            },
        ]),
        |_, _| Ok(()),
    )?;
    assert!(
        !b.view()
            .can_publish(SpaceNumber(1), &Hostname("example.org".into()))?
    );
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
    domains.rule.selector.domains = SpaceDomainSelectorDomains::AllDomains(AllDomains {
        excluding: vec![DomainPattern("*.internal.example.org".into())],
    });
    fixture(
        &mut b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(node().into()),
        ],
    )?;
    let created = b.submit(
        op(vec![
            Mutation::Create(nodes.clone().into()),
            Mutation::Create(domains.into()),
        ]),
        |_, _| Ok(()),
    )?;
    nodes.id = created[0].entity_id;
    assert!(!b.view().can_run(1, SpaceNumber(1))?);
    let publish = |b: &WriteContext<'_>, host: &str| {
        b.view().can_publish(SpaceNumber(1), &Hostname(host.into()))
    };
    assert!(publish(&b, "example.org")?);
    assert!(!publish(&b, "db.internal.example.org")?);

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
    let (file, mut e) = File::create("multi");
    let mut log = Log::default();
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
                key: FileName(format!("entry-{id}")),
                directory_id: None,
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
        }
        b.submit(op(changes), |_, _| Ok(()))?;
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
        key: FileName("endpoint".into()),
        directory_id: None,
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
            Mutation::Create(node().into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(file.into()),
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
    let delete = Mutation::Delete {
        entity_type: EntityType::PlainValue,
        id: 1,
        version: 2,
    };
    assert!(matches!(
        b.submit(op(vec![delete.clone()]), |_, _| Ok(())),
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
            delete,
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
    let (file, mut engine) = File::create("rename");
    let mut log = Log::default();
    let value = |id, name: &str, directory_id| {
        PlainValue::from(LogicalPlainValue {
            id,
            space_id: SpaceNumber(1),
            key: FileName(name.into()),
            directory_id,
            value: "unchanged".into(),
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
            Mutation::Create(value(6, "alpha", None).into()),
            Mutation::Create(value(7, "beta", Some(1)).into()),
        ],
    )?;
    b.commit(&mut log)?;
    engine.sync()?;
    let swap = || {
        op(vec![
            Mutation::Update {
                entity: value(6, "beta", Some(1)).into(),
                version: 2,
            },
            Mutation::Update {
                entity: value(7, "alpha", None).into(),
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
    drop(b);
    assert_eq!(
        engine.indexes().laws.files.vault[&alpha],
        VaultEntry::PlainValue(6)
    );
    let mut b = engine.open_block(1, 2)?;
    b.submit(swap(), |_, _| Ok(()))?;
    let rename = |name: &str| Mutation::Update {
        entity: value(6, name, Some(1)).into(),
        version: 3,
    };
    let rejected = op(vec![
        rename("bad"),
        Mutation::Create(value(0, "orphan", Some(99)).into()),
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
    b.submit(op(vec![rename("gamma")]), |_, _| Ok(()))?;
    assert_eq!(b.view().vault_entry(&beta), None);
    assert_eq!(
        b.view().vault_entry(&key("gamma", Some(1))),
        Some(VaultEntry::PlainValue(6))
    );
    let second = b.commit(&mut log)?;
    assert_eq!(second.core.as_ref().unwrap().events.len(), 2);
    let vault = &engine.indexes().laws.files.vault;
    assert_eq!(vault[&alpha], VaultEntry::PlainValue(7));
    assert_eq!(vault[&key("gamma", Some(1))], VaultEntry::PlainValue(6));
    assert!(!vault.contains_key(&beta));
    assert_eq!(
        engine.version::<PlainValue>(6, 1)?.unwrap().value,
        Some(value(6, "alpha", None))
    );
    assert_eq!(
        engine.version::<PlainValue>(6, 2)?.unwrap().value,
        Some(value(6, "beta", Some(1)))
    );
    let snapshot = File(file.0.with_extension("snapshot"));
    std::fs::copy(&file.0, &snapshot.0).unwrap();
    let mut recovered = snapshot.reopen();
    recovered.verify_next(&second)?;
    assert_eq!(
        recovered.indexes().laws.files.vault[&alpha],
        VaultEntry::PlainValue(6)
    );
    recovered.catch_up(&log.blocks)?;
    assert_eq!(recovered.indexes().laws, engine.indexes().laws);
    drop(recovered);
    let mut b = engine.open_block(1, 3)?;
    b.submit(
        op(vec![Mutation::Update {
            entity: value(6, "last", None).into(),
            version: 4,
        }]),
        |_, _| Ok(()),
    )?;
    b.submit(
        op(vec![Mutation::Delete {
            entity_type: EntityType::PlainValue,
            id: 6,
            version: 5,
        }]),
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
        rebuilt.history::<PlainValue>(6)?,
        engine.history::<PlainValue>(6)?
    );
    assert!(engine.latest::<PlainValue>(6)?.unwrap().value.is_none());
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
    fixture(&mut b, vec![Mutation::Create(node().into())])?;
    let mut n = node();
    n.unredacted.reported.wg_public_key = "new".into();
    let update = |n: Node| Mutation::Update {
        entity: n.into(),
        version: 2,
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
    assert!(matches!(
        b.submit(
            report(1, submission::NODE_REPORT, update(invalid)),
            |_, _| Ok(())
        ),
        Err(Error::Denied)
    ));
    b.submit(
        report(1, submission::NODE_REPORT, update(n.clone())),
        |_, _| Ok(()),
    )?;
    let status =
        NodeReportedStatus::from(datamodel::entities::reported::LogicalNodeReportedStatus {
            node_id: 1,
            node_version: PositiveU32(2),
            missing_accounts: vec![],
            failures: vec![],
            proxy: None,
            runtime_versions: "1".into(),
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
    let (_file, mut e) = File::create("failed-signature");
    let mut b = e.open_block(1, 10)?;
    b.submit(op(vec![create("default"), create("alpha")]), |_, _| Ok(()))?;
    b.commit(&mut Log::default())?;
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
    next.commit(&mut Log::default())?;
    assert_eq!(e.indexes().laws.names.space(&beta), Some(2));
    Ok(())
}

#[test]
fn primary_not_drained_applies_to_authored_and_internal_node_writes() -> Result<()> {
    use NodeLifecycleStatus::{MemberDraining, MemberEvicted};
    let (_file, mut e) = File::create("primary-not-drained");
    let primary = node();
    let mut worker = node();
    worker.unredacted.id = 2;
    worker.unredacted.capabilities = NodeCapabilities::of(true);
    worker.unredacted.operator.name = Label("worker".into());
    worker.unredacted.reported.identifier = "two".into();
    let mut b = e.open_block(1, 10)?;
    fixture(
        &mut b,
        vec![
            Mutation::Create(primary.clone().into()),
            Mutation::Create(worker.clone().into()),
        ],
    )?;
    b.commit(&mut Log::default())?;

    let mut b = e.open_block(1, 11)?;
    let update = |mut node: Node, status| {
        node.unredacted.status = status;
        Mutation::Update {
            entity: node.into(),
            version: 2,
        }
    };
    for status in [MemberDraining, MemberEvicted] {
        let invalid = update(primary.clone(), status);
        let batch = op(vec![
            update(worker.clone(), MemberDraining),
            invalid.clone(),
        ]);
        assert!(matches!(
            b.submit(batch, |_, _| Ok(())),
            Err(Error::Law(&law::NODE_PRIMARY_NOT_DRAINED))
        ));
        assert!(matches!(
            fixture(&mut b, vec![invalid]),
            Err(Error::Law(&law::NODE_PRIMARY_NOT_DRAINED))
        ));
        assert!(b.is_empty());
        assert_eq!(b.view().latest::<Node>(1)?, Some(primary.clone()));
        assert_eq!(b.view().latest::<Node>(2)?, Some(worker.clone()));
    }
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
            Mutation::Create(node().into()),
            Mutation::Create(allow_nodes().into()),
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
            Mutation::Create(node().into()),
            Mutation::Create(allow_nodes().into()),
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
    // All cases write the same space. Only the earlier NODE series facts differ.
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
            let mut write = e.db.begin_write();
            write.set_facts(NODE, bytes);
            write.commit(vec![])?;
            e.close()?;
            let mut e = file.reopen();
            assert_eq!(e.series_facts(NODE), facts);
            let mut w = e.open_block(1, 1)?;
            fixture(&mut w, vec![Mutation::Create(space(1, "default").into())])?;
            let block = w.commit(&mut Log::default())?;
            let root = block.seal.core.state_root;
            assert!(roots.insert(root));
            assert_eq!(block.seal.reported.state_root, [0; 32]);
            let mut expected = Sha256::new();
            if sum.is_some() || (next, entities, versions) != (0, 0, 0) {
                let mut input = sum.as_ref().map_or_else(Vec::new, |v| v.0.clone());
                for n in [next, entities, versions] {
                    input.extend(n.to_be_bytes());
                }
                expected.update(NODE.to_be_bytes());
                expected.update(Sha256::digest(input));
            }
            let space = e.series_facts(SPACE);
            let mut input = space.group_hash.unwrap().0;
            input.extend(2u64.to_be_bytes());
            input.extend([0; 16]);
            expected.update(SPACE.to_be_bytes());
            expected.update(Sha256::digest(input));
            assert_eq!(root, <[u8; 32]>::from(expected.finalize()));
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
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(node().into()),
                Mutation::Create(cfg.into()),
            ],
        )
    })?;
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
        b.reported.unwrap().events[0].header.operation_id,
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
        b.reported.unwrap().events[1].header.operation_id,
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
    let check = |n: &Node| validation::validate_operator_update(&held, n, 1_000_000);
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
    validation::validate_operator_update(&pinned, &next, 1_000_000).unwrap();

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

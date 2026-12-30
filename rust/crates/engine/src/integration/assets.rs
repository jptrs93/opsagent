use super::permissions::bootstrap;
use super::*;

const ALICE: Caller = Caller::UserSession(7);

fn asset(id: u64, content_id: u64) -> Asset {
    Asset {
        id,
        space_id: SpaceNumber(1),
        content_id,
    }
}

fn attach(name: &str, content_id: u64) -> Vec<Mutation> {
    vec![
        Mutation::Create(asset(0, content_id).into()),
        Mutation::Create(asset_placement(0, 1, name).into()),
    ]
}

fn register(e: &mut Engine, key: &str) -> Result<u64> {
    let (upload, bucket) = e.prepare_upload(ALICE, 2)?;
    assert!(bucket.is_none());
    let stored = e.register_asset_content(ALICE, 2, upload, key.repeat(64), [4; 32], 23)?;
    assert_eq!(stored.expires_at, 100);
    Ok(stored.content_id)
}

#[test]
fn claims_are_session_bound_atomic_and_single_use() -> Result<()> {
    let (file, mut e) = File::create("asset-claims");
    bootstrap(&mut e)?;
    let mut log = Log::default();
    e.submit(1, ALICE, op(vec![create("one")]))?;
    let mut another = e.latest::<UserSession>(7)?.unwrap().value.unwrap();
    another.unredacted.id = 9;
    another.unredacted.session_id = NonEmptyString("second".into());
    another.redacted.token_hash = Some(NonEmptyBytes(vec![123]));
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(another.into()),
                Mutation::Create(permissions::local_admin(1, 9, 1).into()),
            ],
        )
    })?;
    e.commit(&mut log)?;
    assert!(e.prepare_upload(Caller::UserSession(8), 2).is_err());
    let first = register(&mut e, "a")?;
    assert!(register(&mut e, "a").is_err());
    let other = register(&mut e, "b")?;
    assert_ne!(first, other);
    e.commit(&mut log)?;
    e.sync()?;
    let mut forged = e.latest::<AssetContent>(first)?.unwrap().value.unwrap();
    forged.unredacted.id = 0;
    forged.redacted.storage_key = NonEmptyString("c".repeat(64));
    assert!(
        e.submit(3, ALICE, op(vec![Mutation::Create(forged.into())]))
            .is_err()
    );
    let wrong = op(attach("x", first));
    assert!(matches!(
        e.submit(3, Caller::UserSession(9), wrong),
        Err(Error::Denied)
    ));
    assert!(e.submit(3, ALICE, op(attach("x", 999))).is_err());
    assert!(
        e.submit(
            3,
            ALICE,
            op([attach("x", first), attach("y", first)].concat())
        )
        .is_err()
    );
    assert!(
        e.submit(
            3,
            ALICE,
            op([attach("x", first), attach("x", other)].concat())
        )
        .is_err()
    );
    let receipts = e.submit(3, ALICE, op(attach("x", first)).at(3))?;
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[0].entity_id, receipts[1].entity_id);
    assert!(e.submit(3, ALICE, op(attach("y", first))).is_err());
    let block = e.commit(&mut log)?.unwrap();
    let events = &block.writes;
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[1].header.operation_id,
        operations::system::ATTACH_ASSET_CONTENT
    );
    drop(e);
    let mut e = file.reopen();
    e.replay(&block)?;
    e.start_primary(1, 1, 4)?;
    let replace = |id, version| {
        op(vec![Mutation::Update {
            entity: asset(1, id).into(),
            version,
        }])
        .at(4)
    };
    e.submit(
        4,
        ALICE,
        op(vec![Mutation::Update {
            entity: asset_placement(1, 1, "rename").into(),
            version: 2,
        }])
        .at(4),
    )?;
    e.submit(4, ALICE, replace(other, 2))?;
    assert!(e.submit(4, ALICE, replace(first, 3)).is_err());
    e.commit(&mut log)?;
    for (version, expected) in [(1, first), (2, other)] {
        let pinned = e.download_asset(
            ALICE,
            5,
            AssetRef {
                asset_id: 1,
                version: PositiveU32(version),
            },
        )?;
        let (content, bucket) = e.asset_content(pinned)?;
        assert_eq!(content.unredacted.id, expected);
        assert!(bucket.is_none());
        assert!(matches!(
            content.unredacted.state,
            AssetContentState::Attached(_)
        ));
    }
    e.submit(
        6,
        ALICE,
        op(vec![
            Mutation::Delete {
                entity_type: EntityType::AssetPlacement,
                id: 1,
                version: 3,
            },
            Mutation::Delete {
                entity_type: EntityType::Asset,
                id: 1,
                version: 3,
            },
        ])
        .at(6),
    )?;
    e.commit(&mut log)?;
    assert_eq!(e.live(ASSET_CONTENT).count(), 2);
    Ok(())
}

#[test]
fn upload_rechecks_session_and_deadline_without_pruning() -> Result<()> {
    let (_file, mut e) = File::create("asset-deadline");
    bootstrap(&mut e)?;
    let mut session = e.latest::<UserSession>(7)?.unwrap().value.unwrap();
    session.unredacted.id = 9;
    session.unredacted.session_id = NonEmptyString("long".into());
    session.redacted.token_hash = Some(NonEmptyBytes(vec![123]));
    session.unredacted.lifetime = datamodel::authority::MAX_USER_SESSION_LIFETIME;
    let caller = Caller::UserSession(9);
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "one").into()),
                Mutation::Create(permissions::local_admin(1, 9, 1).into()),
                Mutation::Create(session.clone().into()),
            ],
        )
    })?;
    e.commit(&mut Log::default())?;
    let (upload, _) = e.prepare_upload(caller, 2)?;
    let stored = e.register_asset_content(caller, 2, upload, "a".repeat(64), [0; 32], 0)?;
    e.commit(&mut Log::default())?;
    assert_eq!(stored.expires_at, 2 + 86_400_000);
    let late = op(attach("late", stored.content_id)).at(stored.expires_at);
    assert!(e.submit(stored.expires_at, caller, late).is_err());
    assert_eq!(e.live(ASSET_CONTENT).count(), 1);
    let (upload, _) = e.prepare_upload(caller, stored.expires_at)?;
    session.unredacted.status = UserSessionStatus::Revoked;
    e.write(stored.expires_at, |w| fixture(w, vec![w.put(session)?]))?;
    assert!(matches!(
        e.register_asset_content(
            caller,
            stored.expires_at,
            upload,
            "b".repeat(64),
            [0; 32],
            0
        ),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn bucket_uses_pinned_settings_and_secrets() -> Result<()> {
    let (_file, mut e) = File::create("asset-settings");
    bootstrap(&mut e)?;
    let mut cfg = config();
    let original = S3Target {
        access_key_id: setting(""),
        secret_access_key: Some(SecretRef {
            secret_id: 1,
            version: PositiveU32(1),
        }),
        bucket: StringSetting {
            value: StringSettingValue::PlainValueRef(PlainValueRef {
                plain_value_id: 1,
                version: PositiveU32(1),
            }),
        },
        region: setting(""),
        endpoint: setting(""),
        path: setting("recovery"),
    };
    private_host(&mut cfg).backup = SelfHostedBackup::BackupOn(BackupOn {
        target: original.clone(),
        assets_path: setting("assets"),
        archive_path: setting("observations"),
    });
    cfg.redacted.settings.archive = ClusterSettingsArchive::ArchiveOn(ArchiveOn {
        store: ArchiveOnStore::HostStore(HostStore {}),
    });
    let secret = Secret::from(LogicalSecret {
        id: 1,
        space_id: None,
        purpose: Some(SystemSecretPurpose::Administrator),
        ingress_hostname: None,
        sealed: Some(crate::tests::content(None)),
    });
    let plain = PlainValue::from(LogicalPlainValue {
        id: 1,
        space_id: SpaceNumber(1),
        value: "original".into(),
    });
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "one").into()),
                Mutation::Create(permissions::local_admin(1, 9, 1).into()),
            ],
        )?;
        fixture_keys(w, 1)?;
        fixture(
            w,
            vec![
                Mutation::Create(secret.into()),
                Mutation::Create(secret_placement(1, None, "key").into()),
                Mutation::Create(plain.into()),
                Mutation::Create(plain_placement(1, 1, "bucket").into()),
                Mutation::Create(cfg.clone().into()),
            ],
        )
    })?;
    let mut log = Log::default();
    e.commit(&mut log)?;
    let (upload, target) = e.prepare_upload(ALICE, 2)?;
    let target = target.unwrap();
    let destination = e.backup_bucket()?.unwrap();
    assert_eq!(destination.name, "original");
    assert_eq!(destination.prefix, "recovery");
    assert_eq!(destination.secret.0, 1);
    let archive = e.archive_bucket()?.unwrap();
    assert_eq!(archive.name, destination.name);
    assert_eq!(archive.secret, destination.secret);
    assert_eq!(archive.prefix, "observations");
    assert_eq!(target.name, "original");
    assert_eq!(target.prefix, "assets");
    assert_eq!(target.secret.0, 1);
    assert!(!upload.keep_local());
    let stored = e.register_asset_content(ALICE, 2, upload, "a".repeat(64), [1; 32], 42)?;
    e.commit(&mut log)?;
    let (stale, _) = e.prepare_upload(ALICE, 3)?;
    let host = private_host(&mut cfg);
    host.keep_local_copy.value = BoolSettingValue::Bool(true);
    host.backup = SelfHostedBackup::BackupOff(BackupOff {});
    cfg.redacted.settings.assets = ClusterSettingsAssets::S3Target(S3Target {
        bucket: setting("new"),
        ..original
    });
    cfg.redacted.settings.archive = ClusterSettingsArchive::ArchiveOff(ArchiveOff {});
    e.write(3, |w| fixture(w, vec![w.put(cfg)?]))?;
    assert!(
        e.register_asset_content(ALICE, 3, stale, "b".repeat(64), [1; 32], 42)
            .is_err()
    );
    e.submit(3, ALICE, op(attach("file", stored.content_id)))?;
    e.commit(&mut log)?;
    assert!(e.archive_bucket()?.is_none());
    let (new, bucket) = e.prepare_upload(ALICE, 4)?;
    assert!(new.keep_local());
    assert_eq!(bucket.unwrap().name, "new");
    let (content, bucket) = e.asset_content(e.latest::<Asset>(1)?.unwrap().value.unwrap())?;
    assert_eq!(bucket.unwrap().name, "original");
    assert_eq!(
        content.redacted.archive.unwrap().settings_version,
        PositiveU32(1)
    );
    Ok(())
}

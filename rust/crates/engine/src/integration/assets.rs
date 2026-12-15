use super::permissions::bootstrap;
use super::*;

const ALICE: Caller = Caller::UserSession(7);

fn asset(id: u64, name: &str, content_id: u64) -> Asset {
    Asset {
        id,
        fs: AssetFs {
            key: FileName(name.into()),
            directory_id: None,
        },
        space_id: SpaceNumber(1),
        content_id,
    }
}

fn attach(name: &str, content_id: u64) -> Mutation {
    Mutation::Create(asset(0, name, content_id).into())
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
    another.id = 9;
    another.session_id = NonEmptyString("second".into());
    another.token_hash = Some(NonEmptyBytes(vec![123]));
    e.write(1, |w| fixture(w, vec![Mutation::Create(another.into())]))?;
    e.commit(&mut log)?;
    assert!(e.prepare_upload(Caller::UserSession(8), 2).is_err());
    let first = register(&mut e, "a")?;
    assert!(register(&mut e, "a").is_err());
    let other = register(&mut e, "b")?;
    assert_ne!(first, other);
    e.commit(&mut log)?;
    e.sync()?;
    let mut forged = e.latest::<AssetContent>(first)?.unwrap().value.unwrap();
    forged.id = 0;
    forged.storage_key = NonEmptyString("c".repeat(64));
    assert!(
        e.submit(3, ALICE, op(vec![Mutation::Create(forged.into())]))
            .is_err()
    );
    let mut wrong = op(vec![attach("x", first)]);
    wrong.header.session = Some(EventHeaderSession::UserSessionId(9));
    assert!(matches!(
        e.submit(3, Caller::UserSession(9), wrong),
        Err(Error::Denied)
    ));
    assert!(e.submit(3, ALICE, op(vec![attach("x", 999)])).is_err());
    assert!(
        e.submit(3, ALICE, op(vec![attach("x", first), attach("y", first)]))
            .is_err()
    );
    assert!(
        e.submit(3, ALICE, op(vec![attach("x", first), attach("x", other)]))
            .is_err()
    );
    let receipts = e.submit(3, ALICE, op(vec![attach("x", first)]))?;
    assert_eq!(receipts.len(), 1);
    assert!(e.submit(3, ALICE, op(vec![attach("y", first)])).is_err());
    let block = e.commit(&mut log)?.unwrap();
    let events = &block.core.as_ref().unwrap().events;
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[1].header.operation_id,
        operations::system::ATTACH_ASSET_CONTENT
    );
    drop(e);
    let mut e = file.reopen();
    e.replay(&block)?;
    e.start_primary(1, 1, 4)?;
    let replace = |name, id, version| {
        op(vec![Mutation::Update {
            entity: asset(1, name, id).into(),
            version,
        }])
    };
    e.submit(4, ALICE, replace("rename", first, 2))?;
    e.submit(4, ALICE, replace("rename", other, 3))?;
    assert!(e.submit(4, ALICE, replace("rename", first, 4)).is_err());
    e.commit(&mut log)?;
    for (version, expected) in [(1, first), (2, first), (3, other)] {
        let pinned = e.download_asset(
            ALICE,
            5,
            AssetRef {
                asset_id: 1,
                version: PositiveU32(version),
            },
        )?;
        let (content, bucket) = e.asset_content(pinned)?;
        assert_eq!(content.id, expected);
        assert!(bucket.is_none());
        assert!(matches!(content.state, AssetContentState::Attached(_)));
    }
    e.submit(
        6,
        ALICE,
        op(vec![Mutation::Delete {
            entity_type: EntityType::Asset,
            id: 1,
            version: 4,
        }]),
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
    session.expires_at = i64::MAX;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "one").into()),
                w.put(session.clone())?,
            ],
        )
    })?;
    e.commit(&mut Log::default())?;
    let (upload, _) = e.prepare_upload(ALICE, 2)?;
    let stored = e.register_asset_content(ALICE, 2, upload, "a".repeat(64), [0; 32], 0)?;
    e.commit(&mut Log::default())?;
    assert_eq!(stored.expires_at, 2 + 86_400_000);
    assert!(
        e.submit(
            stored.expires_at,
            ALICE,
            op(vec![attach("late", stored.content_id)])
        )
        .is_err()
    );
    assert_eq!(e.live(ASSET_CONTENT).count(), 1);
    let (upload, _) = e.prepare_upload(ALICE, stored.expires_at)?;
    session.revoked_at = Some(stored.expires_at);
    e.write(stored.expires_at, |w| fixture(w, vec![w.put(session)?]))?;
    assert!(matches!(
        e.register_asset_content(ALICE, stored.expires_at, upload, "b".repeat(64), [0; 32], 0),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn bucket_uses_pinned_settings_and_secrets() -> Result<()> {
    let (_file, mut e) = File::create("asset-settings");
    bootstrap(&mut e)?;
    let mut cfg = config();
    let backup = &mut cfg.settings.backup;
    backup.enabled.value = BoolSettingValue::Bool(true);
    backup.s3_bucket.value = StringSettingValue::PlainValueRef(PlainValueRef {
        plain_value_id: 1,
        version: PositiveU32(1),
    });
    backup.s3_secret_access_key = Some(SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    });
    backup.s3_path.value = StringSettingValue::String("recovery".into());
    cfg.settings.large_assets.s3_path.value = StringSettingValue::String("assets".into());
    cfg.settings.archive.enabled.value = BoolSettingValue::Bool(true);
    cfg.settings.archive.s3_path.value = StringSettingValue::String("observations".into());
    let secret = Secret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        fs: SecretFs {
            key: FileName("key".into()),
            directory_id: None,
        },
        value: None,
        sealed: Some(SealedSecret {
            smk_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![5]),
            nonce: NonEmptyBytes(vec![6]),
        }),
    };
    let plain = PlainValue {
        id: 1,
        space_id: SpaceNumber(1),
        fs: PlainValueFs {
            key: FileName("bucket".into()),
            directory_id: None,
        },
        value: "original".into(),
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "one").into()),
                Mutation::Create(secret.into()),
                Mutation::Create(plain.into()),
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
    let assets = &mut cfg.settings.large_assets;
    assets.use_separate_s3.value = BoolSettingValue::Bool(true);
    assets.keep_local_copy.value = BoolSettingValue::Bool(true);
    assets.s3_secret_access_key = cfg.settings.backup.s3_secret_access_key.clone();
    assets.s3_bucket.value = StringSettingValue::String("new".into());
    cfg.settings.archive.enabled.value = BoolSettingValue::Bool(false);
    e.write(3, |w| fixture(w, vec![w.put(cfg)?]))?;
    assert!(
        e.register_asset_content(ALICE, 3, stale, "b".repeat(64), [1; 32], 42)
            .is_err()
    );
    e.submit(3, ALICE, op(vec![attach("file", stored.content_id)]))?;
    e.commit(&mut log)?;
    assert!(e.archive_bucket()?.is_none());
    let (new, bucket) = e.prepare_upload(ALICE, 4)?;
    assert!(new.keep_local());
    assert_eq!(bucket.unwrap().name, "new");
    let (content, bucket) = e.asset_content(e.latest::<Asset>(1)?.unwrap().value.unwrap())?;
    assert_eq!(bucket.unwrap().name, "original");
    assert_eq!(content.archive.unwrap().settings_version, PositiveU32(1));
    Ok(())
}

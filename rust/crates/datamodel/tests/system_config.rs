//! SystemConfig is a singleton and keeps `id` as an ordinary field, so its
//! stored bytes are those of the declaration with `id` as its key.
use datamodel::{
    Record,
    codec::Malformed,
    entities::core::*,
    operations::{Entity, EntityType},
};

fn config() -> SystemConfig {
    SystemConfig::from(LogicalSystemConfig {
        id: SingletonId(1),
        settings: ClusterSettings {
            retention: RetentionPolicy::forever(),
            repo: RepoSettings {
                github_token: Some(SecretRef {
                    secret_id: 7,
                    version: PositiveU32(3),
                }),
            },
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                public_origin: None,
            },
            host: ClusterSettingsHost::SelfHosted(SelfHosted {
                keep_local_copy: BoolSetting {
                    value: BoolSettingValue::Bool(true),
                },
                public: PublicListener {
                    hostnames: StringSetting {
                        value: StringSettingValue::String("deploy.example.org".into()),
                    },
                    listen: ":8080".parse().unwrap(),
                    tls: PublicListenerTls::PlainHttp(PlainHttp {}),
                },
                cluster: ClusterListener {
                    listen: ":9443".parse().unwrap(),
                },
                backup: SelfHostedBackup::BackupOff(BackupOff {}),
            }),
        },
        network_ula_prefix: [253, 1, 2, 3, 4, 5],
        custody_suite: CustodySuite::Tdh2a,
    })
}

/// The encoding of `config()` by the code generated from the declaration
/// with `id` as the key.
const KEY_FORM: [u8; 142] = [
    0x12, 0x1e, 0x12, 0x1c, 0x12, 0x02, 0x0a, 0x00, 0x22, 0x02, 0x0a, 0x00, 0x2a, 0x12, 0x12, 0x10,
    0x0a, 0x04, 0x1a, 0x02, 0x0a, 0x00, 0x1a, 0x02, 0x0a, 0x00, 0x22, 0x04, 0x0a, 0x02, 0x08, 0x01,
    0x1a, 0x6c, 0x08, 0x01, 0x12, 0x5e, 0x0a, 0x06, 0x0a, 0x04, 0x08, 0x07, 0x10, 0x03, 0x2a, 0x34,
    0x12, 0x32, 0x0a, 0x25, 0x0a, 0x07, 0x0a, 0x02, 0x0a, 0x00, 0x10, 0x90, 0x3f, 0x12, 0x16, 0x0a,
    0x14, 0x0a, 0x12, 0x64, 0x65, 0x70, 0x6c, 0x6f, 0x79, 0x2e, 0x65, 0x78, 0x61, 0x6d, 0x70, 0x6c,
    0x65, 0x2e, 0x6f, 0x72, 0x67, 0x1a, 0x02, 0x0a, 0x00, 0x12, 0x09, 0x0a, 0x07, 0x0a, 0x02, 0x0a,
    0x00, 0x10, 0xe3, 0x49, 0x32, 0x1e, 0x0a, 0x04, 0x0a, 0x02, 0x0a, 0x00, 0x12, 0x04, 0x0a, 0x02,
    0x0a, 0x00, 0x1a, 0x04, 0x0a, 0x02, 0x0a, 0x00, 0x22, 0x04, 0x0a, 0x02, 0x0a, 0x00, 0x2a, 0x04,
    0x0a, 0x02, 0x0a, 0x00, 0x1a, 0x06, 0xfd, 0x01, 0x02, 0x03, 0x04, 0x05, 0x20, 0x02,
];

#[test]
fn a_singleton_system_config_keeps_the_bytes_of_its_key_form() {
    let config = config();
    assert_eq!(config.encoded(), KEY_FORM);
    assert_eq!(SystemConfig::decode(&KEY_FORM).unwrap(), config);
    assert_eq!(config.unredacted.encoded()[..2], [0x08, 1]);
    assert!(EntityType::is_singleton(EntityType::SystemConfig as u32));
    assert_eq!(Entity::from(config).id(), 1);
}

#[test]
fn a_singleton_is_named_by_the_id_1_alone() {
    let mut entity = Entity::from(config());
    assert_eq!(entity.assign(1), Ok(()));
    assert_eq!(entity.assign(2), Err(Malformed));
    assert_eq!(entity, Entity::from(config()));
    assert!(EntityType::is_singleton(EntityType::ControlWrite as u32));
    assert!(!EntityType::is_singleton(EntityType::Space as u32));
}

type SystemConfig@R15 {
    reserve @3
    id@1: SingletonId [key]
    settings@2: type ClusterSettings {
        http_web@1: type HttpWebSettings {
            enabled@1: BoolSetting
            listen@2: StringSetting
        }
        https_web@2: type HttpsWebSettings {
            enabled@1: BoolSetting
            listen@2: StringSetting
            tls_self_managed@3: BoolSetting
            tls_cert_pem@4: ?SecretRef
            acme_hosts@5: StringSetting
            acme_email@6: StringSetting
        }
        cluster@3: type ClusterListenSettings {
            listen@1: StringSetting
            enrollment_listen@2: StringSetting
        }
        repo@4: type RepoSettings {
            github_token@1: ?SecretRef
        }
        backup@5: type BackupSettings {
            enabled@1: BoolSetting
            s3_access_key_id@2: StringSetting
            s3_secret_access_key@3: ?SecretRef
            s3_bucket@4: StringSetting
            s3_path@5: StringSetting
            s3_region@6: StringSetting
            s3_endpoint@7: StringSetting
        }
        large_assets@6: type LargeAssetsSettings {
            use_separate_s3@1: BoolSetting
            s3_access_key_id@2: StringSetting
            s3_secret_access_key@3: ?SecretRef
            s3_bucket@4: StringSetting
            s3_path@5: StringSetting
            s3_region@6: StringSetting
            s3_endpoint@7: StringSetting
            keep_local_copy@8: BoolSetting
        }
        auth@7: type AuthSettings {
            password_login_enabled@1: BoolSetting
            require_passkey@2: BoolSetting
        }
        archive@8: type ArchiveSettings {
            enabled@1: BoolSetting
            s3_path@2: StringSetting
        }
    }
    network_ula_prefix@4: [6]u8
    laws value {
        locally_assigned_ula@1 {
            assert network_ula_prefix[0] == 253
        }
    }
    laws instance {
        never_deleted@2 on delete {
            forbid true
        }
        fixed_after_creation@3 on update {
            immutable (network_ula_prefix)
        }
    }
}

type StringSetting {
    value@1: string@1 | PlainValueRef@2
}

type BoolSetting {
    value@1: bool@1 | PlainValueRef@2
}

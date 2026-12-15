type SystemConfig@R15 {
    reserve @3
    id@1: SingletonId [key]
    settings@2: type ClusterSettings@C54 {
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
            reserve @2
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
            reserve @1
            // on: a user signs in with a passkey alone, and an invite or a
            // recovery sets one
            require_passkey@2: BoolSetting
        }
        archive@8: type ArchiveSettings {
            enabled@1: BoolSetting
            s3_path@2: StringSetting
        }
        laws global {
            a_web_listener_enabled@1 {
                prose "At least one of http_web and https_web is enabled, with a setting that names a plain value read as the value it names."
            }
            listen_addresses_valid@2 {
                prose "The listen address of each enabled web listener and of the cluster listener is set and is a host and a port, with an IPv4 host in the plain form."
            }
            web_listeners_differ@3 {
                prose "Two enabled web listeners have different listen addresses."
            }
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
    laws access {
        permissions@1 {
            prose "Viewing the SystemConfig requires cluster.view. Updating it requires cluster.view and cluster.configure."
        }
    }
}

type StringSetting {
    value@1: string@1 | PlainValueRef@2
}

type BoolSetting@C55 {
    value@1: bool@1 | PlainValueRef@2
    laws global {
        referenced_value_is_bool@1 {
            prose "A plain value that the setting names holds true or false."
        }
    }
}

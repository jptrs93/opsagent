type SystemConfig@R15 {
    reserve @3
    id@1: SingletonId [key]
    settings@2: type ClusterSettings {
        reserve @1, @2, @3, @5
        repo@4: type RepoSettings {
            github_token@1: ?SecretRef
        }
        /// Where asset content is stored. An AssetContent states the version
        /// of the settings that locates its copy.
        assets@6: oneof { HostStore@1 | S3Target@2 }
        auth@7: type AuthSettings {
            reserve @1
            /// on: a user signs in with a passkey alone, and an invite or a
            /// recovery sets one
            require_passkey@2: BoolSetting
        }
        /// ArchiveOn: each node sends its sealed log and metrics files to
        /// the store.
        archive@8: oneof {
            type ArchiveOff {
            }@1
            type ArchiveOn {
                /// A chunk states the version of the settings that locates
                /// its copy.
                store@1: oneof { HostStore@1 | S3Target@2 }
            }@2
        }
        /// Who runs the listeners, the Web UI certificate and the backup of
        /// the cluster. ManagedHost: a service that hosts the cluster beside
        /// others, from a configuration of its own that the cluster does not
        /// hold. SelfHosted: the primary of the cluster, from the settings
        /// stated here. Genesis states the alternative.
        host@9: oneof {
            type ManagedHost {
            }@1
            type SelfHosted@C76 {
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
                    reserve @2
                    listen@1: StringSetting
                }
                /// BackupOn: the primary sends the blocks of the write log
                /// to a bucket, which is then the store of the host.
                backup@4: oneof {
                    type BackupOff {
                    }@1
                    type BackupOn {
                        /// The bucket of the write log. Its path is the
                        /// prefix of the block files.
                        target@1: S3Target
                        /// prefix of the asset content that the host store
                        /// holds
                        assets_path@2: StringSetting
                        /// prefix of the chunks that the host store holds
                        archive_path@3: StringSetting
                    }@2
                }
                /// on: asset content that a bucket holds is kept on the disk
                /// of the primary too
                keep_local_copy@5: BoolSetting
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
            }@2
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
        host_kind_fixed@4 on update {
            prose "An update cannot change settings.host from one alternative to the other."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing the SystemConfig requires cluster.view. Updating it requires cluster.view and cluster.configure."
        }
    }
}

/// The store of the host of the cluster. Under a managed host it is the
/// storage of the service. Under a self-hosted cluster it is the backup bucket
/// while the backup is on, and the disk of the primary otherwise.
type HostStore {
}

/// A bucket that the cluster names itself.
type S3Target {
    access_key_id@1: StringSetting
    secret_access_key@2: ?SecretRef
    bucket@3: StringSetting
    /// prefix of the objects in the bucket
    path@4: StringSetting
    region@5: StringSetting
    endpoint@6: StringSetting
}

type StringSetting {
    value@1: oneof { string@1 | PlainValueRef@2 }
}

type BoolSetting@C55 {
    value@1: oneof { bool@1 | PlainValueRef@2 }
    laws global {
        referenced_value_is_bool@1 {
            prose "A plain value that the setting names holds true or false."
        }
    }
}

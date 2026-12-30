type SystemConfig@R14 [singleton] {
    /// Always 1. The singleton needs no key. The field stays so that the
    /// stored bytes of a SystemConfig do not change.
    id@1: SingletonId
    settings@2: type ClusterSettings {
        /// Where asset content is stored. An AssetContent states the version
        /// of the settings that locates its copy.
        assets@2: oneof { HostStore@1 | S3Target@2 } [redact]
        auth@3: type AuthSettings {
            /// Canonical browser origin, independent of proxy and listener
            /// addresses. Its DNS hostname is the passkey relying party ID.
            /// A change requires a permanent signing key in both modes
            /// and revokes every live passkey. Absent disables passkeys.
            public_origin@2: ?string
        }
        /// Logs and metrics stay on the producing node. With ArchiveOn a
        /// node also sends sealed chunks to the selected store when it
        /// provides an archive destination.
        archive@4: oneof {
            type ArchiveOff {
            }@1
            type ArchiveOn {
                /// A chunk states the version of the settings that locates
                /// its copy.
                store@1: oneof { HostStore@1 | S3Target@2 }
            }@2
        } [redact]
        /// Who runs the listeners, the Web UI certificate and the backup of
        /// the cluster. ManagedHost: a service that hosts the cluster beside
        /// others, from a configuration of its own that the cluster does not
        /// hold. SelfHosted: the primary of the cluster, from the settings
        /// stated here. Genesis states the alternative.
        host@5: oneof {
            type ManagedHost {
            }@1
            type SelfHosted@C55 {
                /// The listener that everything outside the cluster
                /// connects to: the browser and other clients, agents,
                /// instance sessions, node enrolment and file transfers.
                public@1: type PublicListener {
                    listen@1: ListenAddress
                    /// Names on the LocalCa or Acme certificate.
                    hostnames@2: StringSetting
                    /// PlainHttp: no TLS, for a local or an evaluation install;
                    /// passkeys use localhost. LocalCa: a certificate issued
                    /// by a CA that the primary makes and serves for
                    /// download.
                    tls@3: oneof {
                        type PlainHttp {
                        }@1
                        type LocalCa {
                        }@2
                        type CertificateSecret {
                            /// a PEM bundle of the certificate and its key
                            bundle@1: SecretRef
                        }@3
                        type Acme {
                            email@1: StringSetting [redact]
                        }@4
                    }
                }
                /// The listener of the members of the cluster, with mutual
                /// TLS.
                cluster@2: type ClusterListener {
                    listen@1: ListenAddress
                }
                /// BackupOn: the primary sends the blocks of the write log
                /// to a bucket, which is then the store of the host.
                backup@3: oneof {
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
                } [redact]
                /// on: asset content that a bucket holds is kept on the disk
                /// of the primary too
                keep_local_copy@4: BoolSetting [redact]
            }@2
        }
        /// The effective policy for both hosting modes. Changing it affects
        /// eligibility at the next System.Prune. See materialised/retention.dm.
        retention@6: RetentionPolicy
        discovery@7: ?Discovery
    }
    network_ula_prefix@3: [6]u8
    /// Selected at genesis for every scope.
    custody_suite@4: CustodySuite
    laws value {
        listeners_disjoint@1 where settings.host is SelfHosted h {
            prose "The public and cluster listeners may use the same port only if their address sets are disjoint. AnyAddress overlaps both families. A wildcard of one family overlaps every address of that family. Two specific addresses overlap exactly when equal."
        }
        locally_assigned_ula@2 {
            assert network_ula_prefix[0] == 253
        }
    }
    laws instance {
        never_deleted@3 on delete {
            forbid true
        }
        fixed_after_creation@4 on update {
            immutable (network_ula_prefix, custody_suite)
        }
        host_kind_fixed@5 on update {
            prose "An update cannot change settings.host from one alternative to the other."
        }
    }
    laws global {
        system_credentials@6 {
            prose "SystemConfig may pin only system secrets with purpose Administrator. They are sealed to the leader scope, which the leader opens itself."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing SystemConfig requires cluster.view. A client update requires cluster.view and cluster.configure. This includes changing retention on a SelfHosted cluster."
        }
        managed_retention@2 {
            prose "On ManagedHost the provider supplies retention at provisioning. Client writes must preserve it. Only the primary acting for the provider may change it, by a logged System.SetManagedRetention update that changes only settings.retention. Plans and service limits stay outside the cluster."
        }
    }
}

/// Provisioning defaults each class to Forever. For a settings version
/// written before this field existed, read all five as Forever.
type RetentionPolicy {
    configuration@1: Retention
    instances@2: Retention
    statuses@3: Retention
    logs@4: Retention
    metrics@5: Retention
}

/// A minimum age for pruning. Protocol dependencies can keep a record longer.
type Retention {
    keep@1: oneof {
        type Forever {
        }@1
        type Days {
            days@1: PositiveU32
        }@2
    }
}

/// Standard uses one private key. TDH2a uses independent
/// two-party shares.
enum CustodySuite { Standard@1 | Tdh2a@2 }

/// The address and port a listener binds on the machine of the primary.
/// AnyAddress: every address of either family that the machine has. An
/// IPv4Address of 0.0.0.0 is every IPv4 address, and an IPv6Address of :: is
/// every IPv6 address. Any other address is that address alone. A write that
/// states an address the machine cannot bind is refused (SettingsListeners).
type ListenAddress@C56 {
    address@1: oneof {
        type AnyAddress {
        }@1
        IPv4Address@2
        IPv6Address@3
    }
    port@2: Port
    laws value {
        not_ipv4_mapped@1 {
            prose "An IPv6Address is not an IPv4-mapped address (::ffff:0:0/96)."
        }
        not_link_local@2 {
            prose "An IPv6Address is not a link-local address (fe80::/10)."
        }
    }
}

/// A managed host provides its own storage. A self-hosted cluster uses
/// the backup bucket while backup is on. With backup off, HostStore keeps
/// assets on the primary and logs and metrics on their producing nodes.
/// No chunks are transferred to the primary for storage. An explicit S3Target
/// for assets or an enabled archive works independently of backup.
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

type BoolSetting@C36 {
    value@1: oneof { bool@1 | PlainValueRef@2 }
    laws global {
        referenced_value_is_bool@1 {
            prose "A plain value that the setting names holds true or false."
        }
    }
}

/// An external route takes precedence over direct addresses on that listener.
type Discovery {
    routing@1: Routing
}

type PublicEndpoint {
    address@1: string
}

type Routing {
    public@1: ?type ExternalPublic {
        endpoints@1: []PublicEndpoint
    }
    member@2: ?type ExternalMember {
        endpoints@1: []string
    }
}

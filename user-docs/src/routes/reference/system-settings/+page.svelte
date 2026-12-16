<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type SystemConfig root {
    id: SingletonId
    settings: type ClusterSettings {
        repo: type RepoSettings {
            github_token: ?SecretRef
        }
        assets: oneof { HostStore | S3Target }
        auth: type AuthSettings {
            require_passkey: BoolSetting
        }
        archive: oneof {
            type ArchiveOff {
            }
            type ArchiveOn {
                store: oneof { HostStore | S3Target }
            }
        }
        host: oneof {
            type ManagedHost {
            }
            type SelfHosted {
                public: type PublicListener {
                    listen: ListenAddress
                    hostnames: StringSetting
                    tls: oneof {
                        type PlainHttp {
                        }
                        type LocalCa {
                        }
                        type CertificateSecret {
                            bundle: SecretRef
                        }
                        type Acme {
                            email: StringSetting
                        }
                    }
                }
                cluster: type ClusterListener {
                    listen: ListenAddress
                }
                backup: oneof {
                    type BackupOff {
                    }
                    type BackupOn {
                        target: S3Target
                        assets_path: StringSetting
                        archive_path: StringSetting
                    }
                }
                keep_local_copy: BoolSetting
            }
        }
    }
    network_ula_prefix: [6]u8
    custody_suite: CustodySuite
}

enum CustodySuite { Standard | Tdh2a }

type ListenAddress {
    address: oneof {
        type AnyAddress {
        }
        IPv4Address
        IPv6Address
    }
    port: Port
}

type HostStore {
}

type S3Target {
    access_key_id: StringSetting
    secret_access_key: ?SecretRef
    bucket: StringSetting
    path: StringSetting
    region: StringSetting
    endpoint: StringSetting
}

type StringSetting {
    value: oneof { string | PlainValueRef }
}

type BoolSetting {
    value: oneof { bool | PlainValueRef }
}
`;
</script>

<svelte:head>
  <title>System settings — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">System settings</h1>

<section id="content" class="page">
<p>Cluster configuration lives in one versioned record. Some options depend on the host.</p>

<p>Choose <a href="{base}/design/values-and-assets/#custody">secret custody</a> when you create the cluster. Both <code>install primary</code> and <code>init</code> accept <code>--custody standard</code> (the default) or <code>--custody tdh2a</code>. The choice applies to every space and the system ingress key. It stays fixed across restarts and restores.</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · SystemConfig" />

<p>Genesis fixes the host kind and the network prefix. A managed service supplies its own listeners and storage. A self-hosted primary has one public listener and one cluster listener for mutual TLS. They can share a port only on disjoint addresses. Public hostnames also determine passkey origins. For HTTPS the Rust primary can load a pinned certificate secret. The local CA and ACME modes still need a certificate and key supplied at startup.</p>

<p>String and boolean settings can refer to a <a href="{base}/reference/config-value/">plain value</a>. For a GitHub token, certificate bundle or bucket key, use an administrator-managed <a href="{base}/reference/secret/#system-space">system secret</a>. The primary can open these credentials directly. Settings cannot reference a space secret or an internal platform key.</p>

<p>With self-hosted backup enabled, the host store uses the backup bucket with distinct prefixes for assets and archived chunks. Otherwise assets stay on the primary and logs and metrics stay on the nodes that produced them. Assets and an enabled archive can each use a separate bucket independently of backup. Existing copies retain the settings version that locates them.</p>

<p>See the <a href="{base}/guides/back-up-and-restore/">backup guide</a> for the recovery procedure.</p>
</section>

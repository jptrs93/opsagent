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
            public_origin: ?string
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

<p>Choose <a href="{base}/design/values-and-assets/#custody">secret custody</a> when you create the cluster. Both <code>install primary</code> and <code>init</code> accept <code>--custody standard</code> (the default) or <code>--custody tdh2a</code>. The choice applies to the key of every scope: each space, ingress and the leader scope. It stays fixed for the life of the cluster.</p>

<p>The same two commands take what the founding <a href="{base}/design/cluster-state/#root">control decision</a> states. These values live in the control state, outside this record, and only a later decision of the root changes them.</p>
<ul>
  <li><code>--root-bundle</code> takes the root bundle that <code>root create</code> wrote and every signer signed. It supplies the root signers, the threshold and the two recovery recipients. Without it the commands generate the <a href="{base}/guides/getting-started/#root">root phrase</a> and show it once.</li>
  <li><code>--write-trust</code> takes <code>verified-writes</code> (the default) or <code>trusted-leader</code>. <code>root propose trust --write-trust</code> changes it. A change to <code>verified-writes</code> revokes every temporary signing key and ends every instance session.</li>
</ul>
<p>A new cluster requires verification level <code>projection</code> of a worker and <code>redacted</code> of a custodian. <code>root propose trust</code> sets other minimums with <code>--worker-minimum</code> and <code>--custodian-minimum</code>, each <code>projection</code>, <code>redacted</code>, <code>entities</code> or <code>authenticated-replay</code>. A worker that connects below the minimum of its role refuses to run.</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · SystemConfig" />

<p>Genesis fixes the host kind and the network prefix. A managed service supplies its own listeners and storage. A self-hosted primary has one public listener and one cluster listener for mutual TLS. They can share a port only on disjoint addresses. For HTTPS the Rust primary can load a pinned certificate secret. The local CA and ACME modes still need a certificate and key supplied at startup.</p>

<h3 id="public-origin">Public origin</h3>
<p>Under <strong>Settings</strong>, open <strong>Authentication</strong> and set <strong>Public origin</strong> to the browser-facing origin, for example <code>https://deploy.example.org:8443</code>. Behind a reverse proxy, use its external address. OpenDeploy takes the passkey relying party ID from the hostname, here <code>deploy.example.org</code>.</p>
<p>Use HTTPS with a lower-case DNS hostname. Include a port only if it differs from the default. Omit the trailing slash, path and query. Local development also accepts <code>http://localhost:8080</code>. IP addresses are unsupported. Leaving the field empty disables passkeys. Signing phrases work without a public origin.</p>
<div class="callout">
  <div class="k">Changing or clearing the origin permanently revokes every passkey</div>
  <p>This includes port changes. Restoring the previous origin does not restore any passkeys. Arrange another way to sign in first, such as a signing phrase for each affected user. Keep the root phrases that reach the threshold available for <a href="{base}/reference/user-and-access-rule/#recovery">administrator recovery</a>. Sign the change with a permanent key. After the server restarts, users can register new passkeys at the new origin.</p>
</div>

<h3 id="storage">Values and storage</h3>

<p>String and boolean settings can refer to a <a href="{base}/reference/config-value/">plain value</a>. For a GitHub token, certificate bundle or bucket key, use an administrator-managed <a href="{base}/reference/secret/#system-space">system secret</a>. Your client seals each one to the leader scope, and the write needs your signature. The leader opens these credentials itself. Settings cannot reference a space secret or an internal platform key.</p>

<p>With self-hosted backup enabled, the host store uses the backup bucket with distinct prefixes for assets and archived chunks. Otherwise assets stay on the primary and logs and metrics stay on the nodes that produced them. Assets and an enabled archive can each use a separate bucket independently of backup. Existing copies retain the settings version that locates them.</p>

<p>See the <a href="{base}/guides/back-up-and-restore/">backup guide</a> for the recovery procedure.</p>
</section>

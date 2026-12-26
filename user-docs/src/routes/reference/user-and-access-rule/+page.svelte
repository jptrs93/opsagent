<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const userDefinition = `type User root {
    id: u64
    name: ?NonEmptyString
    web_authn_id: bytes
    email: ?NonEmptyString
    status: enum UserStatus {
        Active
        UnapprovedLocked
        RecoveringLocked
        Rejected
    }
    invite: ?UserInvite.id
}
`;

  const accessDefinition = `type AuthzGrant root {
    id: u64
    name: ?Identifier
    disabled: bool
    builtin: enum AuthzGrantBuiltin { None | UserVisibility }
    users: oneof {
        type AuthzExactUsers {
            users: []User.id
        }
        type AuthzAllUsers {
            excluding: []User.id
        }
        type AuthzExactServiceAccounts {
            service_accounts: []ServiceAccount.id
        }
    }
    grant: oneof {
        AuthzRules
        type AuthzTemplateGrant {
            template_id: AuthzGrantTemplate.id
            args: []type AuthzArgumentBinding {
                argument_id: PositiveU32
                values: oneof {
                    AuthzSpaceValues
                    AuthzDeploymentValues
                    AuthzServiceAccountValues
                }
            }
        }
    }
}

type AuthzGrantTemplate root {
    id: u64
    name: Identifier
    builtin: bool
    spec: type AuthzGrantTemplateSpec {
        arguments: []type AuthzTemplateArgument {
            id: PositiveU32
            name: Identifier
            kind: enum AuthzArgumentKind { Space | Deployment | ServiceAccount }
        }
        rules: []AuthzTemplateRule
    }
}

type AuthzRule {
    effect: oneof { AuthzAllow | AuthzDeny }
    kind: oneof {
        AuthzDeploymentRule
        AuthzSecretRule
        AuthzPlainValueRule
        AuthzAssetRule
        AuthzNetworkPolicyRule
        AuthzServiceAccountRule
        AuthzNodeRule
        AuthzSpaceRule
        AuthzNodeAccessPolicyRule
        AuthzSpaceDomainPolicyRule
        AuthzClusterRule
        AuthzUserRule
        AuthzAccessRule
    }
}

type AuthzTemplateRule {
    effect: oneof { AuthzAllow | AuthzDeny }
    kind: oneof {
        AuthzDeploymentTemplateRule
        AuthzSecretTemplateRule
        AuthzPlainValueTemplateRule
        AuthzAssetTemplateRule
        AuthzNetworkPolicyRule
        AuthzServiceAccountTemplateRule
        AuthzNodeRule
        AuthzSpaceRule
        AuthzNodeAccessPolicyRule
        AuthzSpaceDomainPolicyRule
        AuthzClusterRule
        AuthzUserRule
        AuthzAccessRule
    }
}

type AuthzAllow {
    delegation_allowed: bool
}

type AuthzDeny {
    delegated_only: bool
}

type AuthzRules {
    rules: []AuthzRule
}

type AuthzDeploymentRule {
    permissions: []AuthzDeploymentPermission
    scope: oneof { AuthzSpaceValues | AuthzAllSpaces | AuthzDeploymentValues }
}
`;
</script>

<svelte:head>
  <title>User and access rule — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">User and access rule</h1>

<section id="content" class="page">
<p>A <code>User</code> identifies a person. Each permanent signing key belongs to that user through a separate <code>UserKey</code> record. Adding or replacing a key preserves the user’s identity and grants.</p>

<CodeBlock code={userDefinition} language="typedef" title="User" />

<p>The <code>web_authn_id</code> is the stable user handle shared by the account’s passkeys. The web UI also supports signing phrases. The browser derives an Ed25519 key from the phrase for this cluster and registers only its public key. Native clients can also register Ed25519 and P-256 keys.</p>

<h3 id="invites">Invites</h3>
<p>When you follow an invite, choose a unique username, select a passkey or signing phrase and click <strong>Create account</strong>. The <code>invite</code> field records the invite you followed. Your account stays <code>UnapprovedLocked</code> until an administrator approves it. Rejection releases the name.</p>
<p>Each new invite or recovery link has its own key. Links remain usable when you sign out or your temporary signing key expires. All copies share the same expiry and use limit. Revoking the invite or recovery disables every copy. A copy also stops working if the administrator who made it loses access or revokes the permanent signing credential used to authorise it.</p>

<h3 id="recovery">Recovery</h3>
<p>If you lose access to all your keys, ask a cluster administrator to choose <strong>Invite or recover user</strong>, then <strong>Recover a user</strong>. Follow the one-use link and click <strong>Set replacement key</strong> to register a new passkey or signing phrase. This replaces your old credentials and ends existing sessions. The account stays <code>RecoveringLocked</code> until an administrator approves the recovery. You cannot sign in or manage a locked account.</p>
<p>If no administrator can sign in, choose <strong>Use the root phrase</strong> on the sign-in page. Enter the 24 words of the <a href="{base}/guides/getting-started/#root">root phrase</a>, click <strong>Continue</strong> and choose <strong>Recover a cluster admin</strong>. Select the account and key type, then click <strong>Recover administrator</strong>. Register the replacement key and sign in separately. The browser signs the recovery with the phrase, and the phrase stays in the tab. A signer of the <a href="{base}/design/cluster-state/#root">root</a> authorises the recovery directly.</p>
<p>Under a root of several signers the page ends with the write, signed by your phrase. Download <code>root-write.txt</code> for the other signers. Each opens it under <strong>Sign a decision or a write</strong> and clicks <strong>Sign</strong>, and the signer who completes the threshold clicks <strong>Submit</strong>. The leader accepts the write for seven days after it was made.</p>

<h3 id="rules">Access rules</h3>

<p>The target model uses resource-specific rules. This excerpt shows the grant and template shapes and how deployment permissions are scoped.</p>

<CodeBlock code={accessDefinition} language="typedef" title="Access rules" />

<p>Enabled grants select approved users, all approved users with optional exclusions, or specific service accounts. A grant supplies rules directly or binds the arguments of a template. The built-in templates are <code>cluster_admin</code> and <code>space_admin</code>. Only genesis marks grants, templates or node access policies as built in.</p>

<p>Each rule names permissions for one resource. Deployment rules cover all spaces, named spaces or exact deployments. Only a space scope can authorize creation. An allow must include delegation to apply to an agent. A deny may apply only to agents. A matching deny wins. Access-management permissions cannot be denied.</p>

<p>In the Rust core, publishing a hostname requires <code>deployment.view</code> and <code>deployment.manage_ingress</code> on the target. A retarget checks both deployments. A deployment write grant alone cannot publish. The built-in cluster and space administrator templates include ingress management for users. Their agent rules omit it.</p>

<p><code>custody.rotate</code> allows <a href="{base}/guides/manage-secrets-and-config/#rotate-keys">custodial key rotation</a> for named spaces, all spaces or the entire cluster. Only the last option includes the ingress scope, the leader scope and the guard key. The built-in <code>cluster_admin</code> template grants this permission without agent delegation. A separate grant can allow an agent or a service account to rotate keys. Rotation grants no access to secret values.</p>

<p>Every user can see the grants that select them. The built-in user visibility grant lets users and their agents see the roster. Viewing the secrets status and the control state requires <code>cluster.view</code>.</p>

<p>A space appears if you hold <code>space.manage</code> or any effective permission there. To see a node and its reports, you need <code>node.view</code> or <code>deployment.view</code> in a space the node may run. Access to logs alone does not grant that visibility.</p>

<h3 id="control">Control grants</h3>
<p>No access rule covers the cluster’s own authority. The <a href="{base}/design/cluster-state/#root">root</a> decides who leads, who stands by, who may hold keys and which CA the cluster uses. Rotating the cluster CA in Settings therefore requires the signatures of the root. An administrator session alone is insufficient.</p>
<p>A control grant lets one principal make some of these decisions alone. <code>root propose grant --permission</code> takes the four permissions.</p>
<ul>
  <li><code>promote</code> exchanges the leader with a standby.</li>
  <li><code>manage-standbys</code> appoints and removes standbys.</li>
  <li><code>manage-distributors</code> appoints and removes distributors.</li>
  <li><code>manage-custody-entitlements</code> creates, changes and removes custody entitlements.</li>
</ul>
<p>A control grant belongs to a principal, which control names by its signing key, and to no user. Its holder cannot pass it on or combine it with the grant of another principal. Only the root gives, changes and revokes a control grant. <strong>Planned.</strong> A command or page that promotes a standby, and serving through a distributor.</p>
</section>

<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const userDefinition = `type User root {
    id: u64
    name: ?NonEmptyString
    authentication: type UserAuthentication {
        web_authn_id: bytes
        credentials: []type WebAuthnCredential {
            id: NonEmptyBytes
            data: NonEmptyBytes
            label: string
            created_at: i64
            last_used_at: ?i64
        }
    }
    email: ?NonEmptyString
    password_hash: ?NonEmptyString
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
<p>Users are the people who sign in to the cluster, and have the following type definition:</p>

<CodeBlock code={userDefinition} language="typedef" title="User" />

<p>When you follow an invite, choose a unique name and set your credentials. You can register a passkey at this step. If the cluster requires passkeys, password sign-in is disabled. Your account stays <code class="inl">UnapprovedLocked</code> until a cluster administrator approves it and assigns any grants. You can then sign in. Rejection releases the name. The <code class="inl">invite</code> field records which invite you followed.</p>

<p>Following a recovery link replaces your credentials and ends existing sessions. Your account stays <code class="inl">RecoveringLocked</code> until an administrator approves the recovery. You retain your grants. While either lock applies you cannot sign in or manage your account. A cluster administrator who cannot get help from another administrator can use the root key on the sign-in page. See <a href="{base}/design/access-control/">access control</a>.</p>

<p>The target model uses resource-specific rules. This excerpt shows the grant and template shapes and how deployment permissions are scoped.</p>

<CodeBlock code={accessDefinition} language="typedef" title="Access rules" />

<p>Enabled grants select approved users, all approved users with optional exclusions, or specific service accounts. A grant supplies rules directly or binds the arguments of a template. The built-in templates are <code>cluster_admin</code> and <code>space_admin</code>. Only genesis marks grants, templates or node access policies as built in.</p>

<p>Each rule names permissions for one resource. Deployment rules cover all spaces, named spaces or exact deployments. Only a space scope can authorize creation. An allow must include delegation to apply to an agent. A deny may apply only to agents. A matching deny wins. Access-management permissions cannot be denied.</p>

<p>In the Rust core, publishing a hostname requires <code>deployment.view</code> and <code>deployment.manage_ingress</code> on the target. A retarget checks both deployments. A deployment write grant alone cannot publish. The built-in cluster and space administrator templates include ingress management for users. Their agent rules omit it.</p>

<p>Every user can see the grants that select them. The built-in user visibility grant lets users and their agents see the roster. Only a cluster administrator acting in person can rotate the root key. Viewing the secrets status requires <code>cluster.view</code>.</p>

<p>A space appears if you hold <code>space.manage</code> or any effective permission there. To see a node and its reports, you need <code>node.view</code> or <code>deployment.view</code> in a space the node may run. Access to logs alone does not grant that visibility.</p>
</section>

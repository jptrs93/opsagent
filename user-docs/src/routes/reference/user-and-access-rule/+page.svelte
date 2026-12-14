<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const userDefinition = `type User root {
    id: u64
    name: ?string
    email: ?string
    password_hash: ?string
    authentication: type UserAuthentication {
        web_authn_id: bytes
        credentials: []type WebAuthnCredential {
            id: bytes
            data: bytes
        }
    }
    status: UserStatus
    invite: ?u64
}

enum UserStatus {
    Active
    UnapprovedLocked
    RecoveringLocked
}
`;

  const accessDefinition = `type AuthzGrant root {
    id: u64
    name: ?string
    disabled: bool
    builtin: enum AuthzGrantBuiltin {
        None
        UserVisibility
    }
    users: type AuthzUserSelector {
        exact_users: ?[]User.id
        all_users_excluding: ?[]User.id
    }
    grant: AuthzRule | type AuthzTemplateGrant {
        template_id: AuthzGrantTemplate.id
        args: []type AuthzArgumentBinding {
            argument_id: u32
            values: AuthzPermissionValues | AuthzSpaceValues | AuthzEntityValues | AuthzReferenceValues
        }
    }
}

type AuthzGrantTemplate root {
    id: u64
    name: string
    builtin: bool
    spec: type AuthzGrantTemplateSpec {
        arguments: []type AuthzTemplateArgument {
            id: u32
            name: string
            kind: enum AuthzArgumentKind {
                Permission
                Space
                EntityType
                EntityRef
            }
        }
        rules: []type AuthzTemplateRule {
            effect: AuthzAllow | AuthzDeny
            selector: type AuthzTemplateSelector {
                permissions: AuthzArgument | AuthzPermissionSelector
                spaces: AuthzArgument | AuthzSpaceSelector
                entity_types: AuthzArgument | AuthzEntityTypeSelector
                entity_refs: AuthzArgument | AuthzEntityRefSelector
            }
        }
    }
}

type AuthzRule {
    effect: AuthzAllow | AuthzDeny
    selector: type AuthzSelector {
        permissions: AuthzPermissionSelector
        spaces: AuthzSpaceSelector
        entity_types: AuthzEntityTypeSelector
        entity_refs: AuthzEntityRefSelector
    }
}

type AuthzAllow {
    delegation_allowed: bool
}

type AuthzDeny {
    delegated_only: bool
}

type AuthzArgument {
    argument_id: u32
}

type AuthzPermissionSelector {
    exact_verbs: ?[]AuthzVerb
    all_verbs_excluding: ?[]AuthzVerb
}

type AuthzSpaceSelector {
    exact_spaces: ?[]Space.id
    all_spaces_excluding: ?[]Space.id
}

type AuthzEntityTypeSelector {
    exact_entity_types: ?[]AuthzEntityKind
    all_entity_types_excluding: ?[]AuthzEntityKind
}

type AuthzEntityRefSelector {
    exact_entity_refs: ?[]AuthzEntityRef
    all_entity_refs_excluding: ?[]AuthzEntityRef
}

type AuthzPermissionValues {
    values: []AuthzVerb
}

type AuthzSpaceValues {
    values: []Space.id
}

type AuthzEntityValues {
    values: []AuthzEntityKind
}

type AuthzReferenceValues {
    values: []AuthzEntityRef
}

type AuthzEntityRef {
    target: Space.id | Deployment.id | Secret.id | PlainValue.id | Asset.id | Node.id | SystemConfig.id | User.id | AuthzGrantTemplate.id | AuthzGrant.id | SpaceDomainPolicy.id | NodeAccessPolicy.id
}

enum AuthzVerb {
    Create
    Update
    Delete
    View
    ViewLogs
    Reveal
    UseHostMounts
    UseHostNetwork
    UsePrivilegedPorts
}

enum AuthzEntityKind {
    Space
    Deployment
    Secret
    PlainValue
    Asset
    Node
    Cluster
    User
    Access
    DomainPolicy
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

<p>What a user may do is decided by access rules, which have the following type definitions:</p>

<CodeBlock code={accessDefinition} language="typedef" title="Access rules" />

<p>A request is allowed only when some rule allows it and no rule denies it. Everything else is denied. A rule pairs an effect with a selector of four positions, permissions, spaces, entity types, and entity references, each of which lists either exactly the values it covers or everything except the listed values, an empty exclusion being the plain wildcard.</p>

<p>A grant applies a rule to the users it selects. The rule is written out directly, or the grant names a template and binds its arguments; the built-in templates are cluster admin, with no arguments, and space admin, which takes the spaces it covers. The user selector has the same two forms as a rule position: <code>exact_users</code> lists the users the grant applies to, and <code>all_users_excluding</code> applies it to every user but the listed ones, including users created later. A grant for everyone is <code>all_users_excluding</code> with an empty list. A grant may have a name, which is unique among grants. A disabled grant is kept and has no effect. A user can see every grant that selects them.</p>

<p>One grant is built in: <code>default_user_visibility</code> lets every user see the list of users, so that the author of a change can be shown by name. It is always enabled and cannot be edited, disabled or deleted. To hide the list of users from some users, add a grant that selects them with a rule that denies <code>view</code> on users. A deny takes precedence over every allow.</p>

<p>When a request is checked, only the enabled grants that select the user count. Their deny rules are considered first, then their allow rules, so a deny beats every allow. The allow and deny effects carry one flag each for delegated sessions, the tokens agents use on a user's behalf: an allow applies to them only when delegation is allowed, and a deny can be limited to them. No rule may deny the access entity type, so an administrator can always repair the rules. Two verbs guard host resources: creating or updating a deployment with host mounts or host networking needs the matching permission in the deployment's space.</p>
</section>

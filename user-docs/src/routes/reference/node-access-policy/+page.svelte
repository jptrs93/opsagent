<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type NodeAccessPolicy root {
    id: u64
    name: Name
    disabled: bool
    builtin: enum NodeAccessBuiltin {
        Default
        None
    }
    nodes: oneof {
        type ExactNodes {
            nodes: []Node.id
        }
        type AllNodes {
            excluding: []Node.id
        }
    }
    rule: type NodeAccessRule {
        effect: enum NodeAccessEffect { Allow | Deny }
        selector: type NodeAccessSelector {
            permissions: oneof {
                type ExactNodePermissions {
                    permissions: []enum NodePermission {
                        RunDeployments
                    }
                }
                type AllNodePermissions {
                    excluding: []ExactNodePermissions.NodePermission
                }
            }
            spaces: oneof { AuthzSpaceValues | AuthzAllSpaces }
        }
    }
}
`;

</script>

<svelte:head>
  <title>Node access policy — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Node access policy</h1>

<section id="content" class="page">
<p>Node access policies decide which node may run which space's deployments, and have the following type definition:</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · NodeAccessPolicy" />

<p>Each policy selects nodes, spaces and a permission. The supported permission is running deployments. A worker can run a space when at least one enabled policy allows it and no enabled policy denies it. Disabling the default policy lets you grant placement explicitly. Only genesis assigns the built-in marker.</p>

<p>A placement change or policy edit must leave every deployment on an eligible node. An exact space selector keeps each named space from being deleted.</p>

<p>Viewing policies requires <code>node_access_policy.view</code>. Creating one requires <code>node_access_policy.manage</code>. Editing or deleting one requires both. Under the target <a href="{base}/reference/user-and-access-rule/">access rules</a>, you see a node and its reports with <code>node.view</code> or effective <code>deployment.view</code> in a space allowed on that worker.</p>
</section>

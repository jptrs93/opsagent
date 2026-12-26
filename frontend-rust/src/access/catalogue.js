// Every permission a rule can state, in the order of the data model, with
// the words a search matches.
import {permissionName, resources} from "./model.js";
import {permissionId} from "./columns.js";

const help = {
    deployment: {
        View: "Versions, instances, statuses and history", ViewLogs: "Logs, metrics, run reports and build output",
        Write: "Create, update, start, stop and restart", Delete: "Remove a deployment",
        UseHostMounts: "Mount paths of the host", UseHostNetwork: "Share the host network",
        UsePrivilegedPorts: "Bind privileged host ports",
        ManageIngress: "Create, update or withdraw published hostnames",
    },
    secret: {
        View: "See paths and versions, pin into a deployment", Reveal: "Read the value",
        Write: "Add a secret or a new value, rename", Delete: "Remove a secret",
    },
    plainValue: {View: "Read plain values", Write: "Create, update and rename", Delete: "Remove a plain value"},
    asset: {View: "The asset and its content", Write: "Upload content, create and update", Delete: "Remove an asset"},
    networkPolicy: {View: "See the network policies", Manage: "Open a space to traffic from another"},
    serviceAccount: {View: "See the accounts", Manage: "Create, update and delete accounts", RunAs: "Run a deployment as the account"},
    node: {
        View: "See nodes and their status", ViewLogs: "Component logs and metrics",
        Enrol: "Node invites, accept or reject a request", Update: "Rename and drain",
        Evict: "Remove a node from the cluster", Upgrade: "Change the release of a node",
    },
    space: {Manage: "Create, rename and delete spaces"},
    nodeAccessPolicy: {View: "See the node access policies", Manage: "Create, update and delete the policies"},
    spaceDomainPolicy: {View: "See the space domain policies", Manage: "Create, update and delete the policies"},
    cluster: {View: "Settings, node profiles, the control state, state counts and archive status", Configure: "Change settings and node profiles, reset a Nix store"},
    user: {View: "See the users of the cluster"},
    custody: {Rotate: "Request new custodial keys for future secret versions"},
    access: {View: "See all grants", Write: "Grants, templates and user approvals"},
};

// The picker uses short hints. A full explanation names the action and its scope.
const actions = {
    deployment: {
        View: "see deployments, their versions, instances, status, history and certificate attempts",
        ViewLogs: "read deployment logs, metrics, run reports and build output, including for deleted deployments",
        Write: "create, update, start, stop and restart deployments",
        Delete: "delete deployments",
        UseHostMounts: "mount paths from the host filesystem into a deployment",
        UseHostNetwork: "run a deployment on the host network",
        ManageIngress: "manage ingress for a deployment",
        UsePrivilegedPorts: "publish a deployment on privileged host ports below 1024",
    },
    secret: {
        View: "see secret names, paths and versions and pin secrets to deployments",
        Reveal: "read secret values and check certificates stored in secrets",
        Write: "add secrets and new versions, rename secrets and create or update vault directories",
        Delete: "delete secrets and vault directories",
    },
    plainValue: {
        View: "read plain values and pin them to deployments",
        Write: "create, rename and update plain values and vault directories",
        Delete: "delete plain values and vault directories",
    },
    asset: {
        View: "see assets, read their contents and pin them to deployments",
        Write: "upload content and create or update assets and asset directories",
        Delete: "delete assets and asset directories",
    },
    networkPolicy: {
        View: "see which network traffic the cluster policies allow",
        Manage: "create, change and delete policies that allow traffic between spaces",
    },
    serviceAccount: {
        View: "see service accounts",
        Manage: "create, update and delete service accounts",
        RunAs: "choose a service account whose permissions a deployment will use",
    },
    node: {
        View: "see all nodes and their status",
        ViewLogs: "read component logs and metrics for member nodes",
        Enrol: "create and revoke node invites, accept or reject enrolment requests",
        Update: "rename nodes and change their drain status",
        Evict: "remove nodes from the cluster",
        Upgrade: "change the release and the proxy release of a node",
    },
    space: {Manage: "see, create, rename and delete spaces"},
    nodeAccessPolicy: {
        View: "see the policies that govern where deployments can run",
        Manage: "create, update and delete policies that determine which nodes can run deployments from a space",
    },
    spaceDomainPolicy: {
        View: "see which domains a space can publish",
        Manage: "create, update and delete policies that determine which domains a space can publish",
    },
    cluster: {
        View: "see cluster settings, node profiles, the control state, Nix store resets, system secret metadata, state counts, backup and archive status",
        Configure: "change cluster settings, manage node profiles and system secrets and reset Nix stores",
    },
    user: {View: "see the cluster’s user roster"},
    custody: {Rotate: "rotate custodial keys for new secrets and new versions of existing secrets"},
    access: {
        View: "see all grants, including those assigned to other users and service accounts",
        Write: "create, change and revoke grants and grant templates",
    },
};

// Only compare permissions that are required on the same target. Other
// conditions depend on the operation or the contents of the record.
const prerequisites = {
    "deployment.manage_ingress": ["deployment.view", "Editing ingress", "on each old and new target"],
    "deployment.delete": ["deployment.view", "Deleting a deployment", "on that deployment"],
    "deployment.write": ["deployment.view", "Updating, starting, stopping or restarting a deployment", "on that deployment"],
    "deployment.use_host_mounts": ["deployment.write", "Using a host mount", "for the deployment"],
    "deployment.use_host_network": ["deployment.write", "Using host networking", "for the deployment"],
    "deployment.use_privileged_ports": ["deployment.write", "Publishing a privileged port", "for the deployment"],
    "secret.write": ["secret.view", "Updating an existing secret", "in the same space"],
    "secret.delete": ["secret.view", "Deleting a secret", "in the same space"],
    "plain_value.write": ["plain_value.view", "Updating a plain value", "in the same space"],
    "plain_value.delete": ["plain_value.view", "Deleting a plain value", "in the same space"],
    "asset.write": ["asset.view", "Updating an asset", "in the same space"],
    "asset.delete": ["asset.view", "Deleting an asset", "in the same space"],
    "service_account.manage": ["service_account.view", "Updating or deleting an account", "on that account"],
    "network_policy.manage": ["network_policy.view", "Updating or deleting a network policy"],
    "node_access_policy.manage": ["node_access_policy.view", "Updating or deleting a node access policy"],
    "space_domain_policy.manage": ["space_domain_policy.view", "Updating or deleting a space domain policy"],
    "access.write": ["access.view", "Updating or revoking an existing grant"],
    "cluster.configure": ["cluster.view", "Changing settings or updating or deleting a node profile or system secret"],
    "node.enrol": ["node.view", "Viewing or revoking a node invite"],
};

const visible = "The node must be visible through node.view or a placement policy that allows a space you can see.";
const host = "On update, the host permissions for the saved and proposed configurations both apply, even when removing a feature.";
const conditions = {
    "deployment.view": "Logs, metrics, run reports and build output require deployment.view_logs.",
    "deployment.manage_ingress": "A custom certificate also requires secret.view. Domain policies must allow the hostname.",
    "deployment.write": "Host features can also require deployment.use_host_mounts, deployment.use_host_network or deployment.use_privileged_ports. The saved and proposed configurations both count. A service account requires service_account.run_as. New pins require secret.view, plain_value.view or asset.view for the file being pinned.",
    "deployment.use_host_mounts": host,
    "deployment.use_host_network": host,
    "deployment.use_privileged_ports": "This applies to port forwarding and TLS passthrough outside host networking. TLS passthrough on port 443 is exempt. " + host,
    "secret.view": "Pinning gives the workload the value. Reading the value yourself requires secret.reveal.",
    "custody.rotate": "New values for the selected scope wait until the custodians establish the new key. Rotation gives no access to secret values or key material.",
    "secret.reveal": "Pinning a secret to a deployment uses secret.view.",
    "service_account.run_as": "Writing the deployment also requires deployment.write. On update, this permission is checked for both the previous and proposed accounts.",
    "node.enrol": "Accepting or rejecting an enrolment request requires a visible node.",
    "node.update": visible + " Changing the release or the proxy release also requires node.upgrade. Changing the profile also requires cluster.configure.",
    "node.evict": visible,
    "node.upgrade": visible + " This is an additional permission. An ordinary node update also requires node.update.",
    "cluster.configure": "Assigning a profile to a node also requires permission to update that node. Internal secrets remain protected.",
    "user.view": "Seeing another user who is not active also requires cluster administrator access.",
    "access.view": "Everyone can see grant templates and the grants that select them.",
    "access.write": "This makes a user a cluster administrator. Admins can move resources between spaces and invite, approve, reject and recover users. Delegating this permission also makes their agents administrators. It gives no authority over the root, which only its signers hold.",
};

const reach = {
    custody: "Selected spaces, all spaces, or the entire cluster including system ingress. All spaces excludes system ingress.",
    deployment: "All deployments in all spaces, all deployments in selected spaces, or specific deployments.",
    serviceAccount: "All service accounts or specific accounts. Only a rule for all accounts covers creating an account.",
};

export const catalogue = Object.entries(resources).flatMap(([kind, resource]) =>
    resource.permissions.map(permission => {
        const id = permissionId(kind, permission);
        return {
            kind, permission, id, name: permissionName(permission), hint: help[kind][permission], resource: resource.name,
            action: actions[kind][permission], prerequisite: prerequisites[id], conditions: conditions[id],
            reach: reach[kind] ?? (resource.scopes.length ? "All spaces or selected spaces." : "Cluster-wide."),
        };
    }));

export const permission = id => catalogue.find(entry => entry.id === id);

// Every word of the query occurs in the id, the name, the resource or the
// hint. A dot separates words, so `deployment.view` finds both views.
export function search(query) {
    const words = query.toLowerCase().split(/[\s.]+/).filter(Boolean);
    return catalogue.filter(entry => {
        const text = [entry.id, entry.name, entry.resource, entry.hint].join(" ").toLowerCase();
        return words.every(word => text.includes(word));
    });
}

import {exact, all, clusterScope, inputRef, rule, subjects} from "../model.js";

const spaces = ["production", "staging", "development", "analytics"].map((name, i) => ({name, id: i + 1}));
const spaceInput = {id: 1, name: "spaces", field: "spaces"};
const team = inputRef(1);


function workload(scope, cluster, agent) {
    const common = {spaces: scope, delegated: agent};
    const deployment = ["View", "Write", "Delete"];
    if (!agent) deployment.push("ViewLogs", "ManageIngress");
    if (cluster && !agent) deployment.push("UseHostMounts", "UseHostNetwork", "UsePrivilegedPorts");
    return [
        rule("deployment", deployment, common),
        rule("secret", agent ? ["View", "Write"] : ["View", "Reveal", "Write", "Delete"], common),
        rule("plainValue", ["View", "Write", "Delete"], common),
        rule("asset", ["View", "Write", "Delete"], common),
    ];
}

const templates = [
    {id: 1, name: "cluster_admin", builtin: true, inputs: [], rules: [
        ...workload(all(), true, false),
        rule("custody", ["Rotate"], {spaces: clusterScope()}),
        rule("serviceAccount", ["View", "Manage", "RunAs"]),
        rule("networkPolicy", ["View", "Manage"]),
        rule("node", ["View", "ViewLogs", "Enrol", "Update", "Evict", "Upgrade"]),
        rule("space", ["Manage"]), rule("nodeAccessPolicy", ["View", "Manage"]),
        rule("spaceDomainPolicy", ["View", "Manage"]), rule("cluster", ["View", "Configure"]),
        rule("user", ["View"]), rule("access", ["View", "Write"]),
        ...workload(all(), true, true),
    ]},
    {id: 2, name: "space_admin", builtin: true, inputs: [spaceInput],
        rules: [...workload(team, false, false), ...workload(team, false, true)]},
    {id: 3, name: "release_manager", inputs: [spaceInput], rules: [
        rule("deployment", ["View", "Write", "ViewLogs"], {spaces: team}),
        rule("secret", ["View"], {spaces: team}),
        rule("asset", ["View"], {spaces: team}),
    ]},
    {id: 4, name: "on_call", inputs: [{id: 2, name: "services", field: "deployments"}],
        rules: [rule("deployment", ["View", "ViewLogs"], {deployments: inputRef(2)})]},
    {id: 5, name: "node_operator", inputs: [], rules: [rule("node", ["View", "ViewLogs", "Update", "Enrol"])]},
];
const users = (...ids) => subjects("users", ...ids);
const grants = [
    {id: 7, name: "web_releases", subject: users(2, 3), template: 3, bindings: {1: [1, 2]}},
    {id: 6, name: "payments_support", subject: users(4), template: 4, bindings: {2: [1, 2]}},
    {id: 4, name: "dev_admins", subject: users(2, 5), template: 2, bindings: {1: [3]}},
    {id: 5, name: "deploy_pipeline", subject: subjects("accounts", 1), rules: [
        rule("deployment", ["View", "Write"], {spaces: exact(2)}), rule("asset", ["View"], {spaces: exact(2)})]},
    {id: 8, name: "restrict_prod_logs", subject: subjects("everyone", 1), rules: [
        rule("deployment", ["ViewLogs"], {spaces: exact(1), effect: "deny"})]},
    {id: 2, name: "platform_admins", subject: users(1, 6), template: 1, bindings: {}},
    {id: 3, name: "infra_team", subject: users(6), template: 5, bindings: {}, disabled: true},
    {id: 1, name: "default_user_visibility", builtin: true, subject: subjects("everyone"),
        rules: [rule("user", ["View"], {delegated: true})]},
];

export const initial = {
    viewer: 1, spaces, templates, grants,
    users: ["Avery Chen", "Lena Park", "Marcus Reed", "Sam Patel", "Nora Ellis", "Diego Silva"]
        .map((name, i) => ({id: i + 1, name})),
    accounts: [{id: 1, name: "release-bot"}, {id: 2, name: "report-worker"}],
    deployments: [
        {id: 1, name: "payments-api", space: 1}, {id: 2, name: "checkout", space: 1},
        {id: 3, name: "web", space: 1}, {id: 4, name: "web", space: 2},
        {id: 5, name: "sandbox", space: 3}, {id: 6, name: "dashboard", space: 4},
    ],
    invites: [{id: 1, name: "New engineers", uses: 2, limit: 5}, {id: 2, name: "Contractor", uses: 0, limit: 1, revoked: true}],
};

const SYSTEM_SPACE_ID = 0;

export const RUN_DEPLOYMENTS = 1;

export const BUILTIN_DEFAULT = 2;

const ALLOW = 1;
const DENY = 2;

export const allowEffect = () => ALLOW;
export const denyEffect = () => DENY;
export const isDeny = (rule) => rule?.effect === DENY;

export const exactNodes = (values) => ({value: {exactNodes: {nodes: [...values]}}});
export const allNodesExcluding = (values = []) => ({value: {allNodes: {excluding: [...values]}}});
export const runPermission = () => ({value: {exactPermissions: {permissions: [RUN_DEPLOYMENTS]}}});

const readPosition = (exact, excluding) => {
    if (excluding) return {mode: excluding.length ? "allExcept" : "all", values: [...excluding]};
    const values = exact || [];
    return {mode: values.length ? "list" : "none", values: [...values]};
};

export const readNodes = (sel) => readPosition(sel?.value?.exactNodes?.nodes, sel?.value?.allNodes?.excluding);
export const readPermissions = (sel) => readPosition(sel?.value?.exactPermissions?.permissions, sel?.value?.allPermissions?.excluding);
const exactSpaces = (values) => ({value: {spaces: {values: [...values]}}});
const allSpaces = () => ({value: {allSpaces: {}}});
export function readSpaces(sel) {
    if (sel?.value?.allSpaces) return {mode: "all", values: []};
    const values = sel?.value?.spaces?.values || [];
    return {mode: values.length ? "list" : "none", values};
}

export const userSpaces = (spaces) => (spaces || []).filter((s) => Number(s.id) !== SYSTEM_SPACE_ID);

export const isBuiltin = (policy) => Number(policy?.builtin || 0) !== 0;

const describe = (view, noun, name) => {
    const names = view.values.map(name).join(", ");
    if (view.mode === "all") return `all ${noun}`;
    if (view.mode === "allExcept") return `all ${noun} except ${names}`;
    return view.mode === "list" ? names : `no ${noun}`;
};

export const describeNodes = (sel, nodeNames) =>
    describe(readNodes(sel), "nodes", (id) => nodeNames?.get?.(Number(id)) ?? `node #${id}`);

export const describeSpaces = (sel, spaceNames) =>
    describe(readSpaces(sel), "spaces", (id) => spaceNames?.get?.(Number(id)) ?? `space #${id}`);

export const policySentence = (policy, nodeNames, spaceNames) =>
    `${describeNodes(policy?.nodes, nodeNames)} ${isDeny(policy?.rule) ? "may not run" : "may run"} deployments of ${describeSpaces(policy?.rule?.selector?.spaces, spaceNames)}`;

const selects = (view, listed) => view.mode === "list" ? listed : view.mode !== "none" && !listed;
const selectsID = (view, id) => selects(view, view.values.map(Number).includes(Number(id)));

export const policyCovers = (policy, nodeId, spaceId) =>
    selectsID(readNodes(policy?.nodes), nodeId)
    && selectsID(readPermissions(policy?.rule?.selector?.permissions), RUN_DEPLOYMENTS)
    && selectsID(readSpaces(policy?.rule?.selector?.spaces), spaceId);

export function decide(policies, nodeId, spaceId) {
    let allowed = false;
    for (const policy of policies || []) {
        if (policy.disabled || !policyCovers(policy, nodeId, spaceId)) continue;
        if (isDeny(policy.rule)) return {allowed: false, policy: policy.name};
        allowed = true;
    }
    return {allowed, policy: ""};
}

export const MODE_ALL = "all";
export const MODE_EXACT = "exact";
export const MODE_EXCEPT = "except";

export const newDraft = () => ({
    name: "", deny: true, enabled: true,
    nodesMode: MODE_EXACT, nodeIds: [],
    spacesMode: MODE_ALL, spaceIds: [],
    permissions: runPermission(),
});

const draftMode = (view) => view.mode === "all" || view.mode === "allExcept" ? MODE_EXCEPT : MODE_EXACT;

export function draftFromPolicy(policy) {
    const nodes = readNodes(policy.nodes);
    const spaces = readSpaces(policy.rule?.selector?.spaces);
    return {
        name: policy.name, deny: isDeny(policy.rule), enabled: !policy.disabled,
        nodesMode: draftMode(nodes), nodeIds: nodes.values.map(Number),
        spacesMode: spaces.mode === "all" ? MODE_ALL : MODE_EXACT,
        spaceIds: spaces.values.map(Number),
        permissions: policy.rule?.selector?.permissions || runPermission(),
    };
}

export function draftProblems(draft) {
    const problems = [];
    if (!draft.name.trim()) problems.push("Name the policy.");
    if (draft.nodesMode === MODE_EXACT && !draft.nodeIds.length) problems.push("Pick at least one node.");
    if (draft.spacesMode === MODE_EXACT && !draft.spaceIds.length) problems.push("Pick at least one space.");
    return problems;
}

// A write states a list in canonical form: sorted, without duplicates.
const canonicalIds = (ids) => [...new Set(ids.map(Number))].sort((a, b) => a - b);

export const draftNodes = (draft) =>
    draft.nodesMode === MODE_EXACT ? exactNodes(canonicalIds(draft.nodeIds)) : allNodesExcluding(canonicalIds(draft.nodeIds));

export const draftRule = (draft) => ({
    effect: draft.deny ? denyEffect() : allowEffect(),
    selector: {
        permissions: draft.permissions,
        spaces: draft.spacesMode === MODE_EXACT ? exactSpaces(canonicalIds(draft.spaceIds)) : allSpaces(),
    },
});

// draftPolicy is the fields of a policy a draft states, in the form a write
// states them.
export const draftPolicy = (draft) =>
    ({name: draft.name.trim(), disabled: !draft.enabled, nodes: draftNodes(draft), rule: draftRule(draft)});

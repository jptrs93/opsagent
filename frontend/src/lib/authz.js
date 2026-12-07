// Pure helpers for rendering authz grant templates and grants.
// Kept free of van and capi imports so they can be unit tested outside a
// browser. Verb, entity kind, and argument kind ids mirror the AuthzVerb /
// AuthzEntityKind / AuthzArgumentKind enums in api-contract/model/authz.proto;
// duplicated rather than imported because the generated capi module reaches
// for `window`.

export const VERBS = [
    {id: 1, name: "create"},
    {id: 2, name: "update"},
    {id: 3, name: "delete"},
    {id: 4, name: "view"},
    {id: 5, name: "view_logs"},
    {id: 6, name: "reveal"},
    {id: 7, name: "use_host_mounts"},
    {id: 8, name: "use_host_network"},
    {id: 9, name: "use_privileged_ports"},
    {id: 10, name: "run_as"},
];

export const ENTITY_TYPES = [
    {id: 1, name: "space"},
    {id: 2, name: "deployment"},
    {id: 3, name: "secret"},
    {id: 4, name: "plain_value"},
    {id: 5, name: "asset"},
    {id: 6, name: "node"},
    {id: 7, name: "cluster"},
    {id: 8, name: "user"},
    {id: 9, name: "access"},
    {id: 10, name: "domain_policy"},
    {id: 11, name: "service_account"},
];

const verbNames = new Map(VERBS.map((v) => [v.id, v.name]));
const entityNames = new Map(ENTITY_TYPES.map((e) => [e.id, e.name]));

// The plural a rule reads with: "secrets", "domain_policies". Access has none.
export const entityTypePlural = (name) =>
    name === "access" ? name : name.endsWith("y") ? `${name.slice(0, -1)}ies` : `${name}s`;

// The four selector positions of a rule, in grammar order
// (spaces : entity types : entity refs : permissions).
export const POSITIONS = [
    {key: "spaces", label: "Spaces"},
    {key: "entityTypes", label: "Entity types"},
    {key: "entityRefs", label: "Entity refs"},
    {key: "permissions", label: "Permissions"},
];

// AuthzArgumentKind by position key, and back.
export const ARGUMENT_KINDS = {permissions: 1, spaces: 2, entityTypes: 3, entityRefs: 4};
const positionOfArgumentKind = new Map(Object.entries(ARGUMENT_KINDS).map(([key, kind]) => [kind, key]));

// The two list fields of each selector position: the exact list, then the
// all-but list.
const SELECTOR_FIELDS = {
    permissions: ["exactVerbs", "allVerbsExcluding"],
    spaces: ["exactSpaces", "allSpacesExcluding"],
    entityTypes: ["exactEntityTypes", "allEntityTypesExcluding"],
    entityRefs: ["exactEntityRefs", "allEntityRefsExcluding"],
};

// --- entity refs ------------------------------------------------------------------

// The targets an AuthzEntityRef can name (the AuthzEntityRefTarget oneof),
// with the entity type each one belongs to and the short name the UI shows
// and accepts in typed input (`deployment#12`, `service_account#3`). A rule
// names one entity only when that entity is a deployment or a service
// account.
export const REF_TARGETS = [
    {key: "deployment", name: "deployment", entityType: 2},
    {key: "serviceAccount", name: "service_account", entityType: 11},
];

export const entityRef = (targetKey, id) => ({target: {value: {[targetKey]: Number(id)}}});

export function refParts(ref) {
    const value = ref?.target?.value || {};
    for (const target of REF_TARGETS) {
        if (value[target.key] != null) return {key: target.key, name: target.name, id: Number(value[target.key])};
    }
    return null;
}

export function formatRef(ref) {
    const parts = refParts(ref);
    return parts ? `${parts.name}#${parts.id}` : "?";
}

// refTargetForEntityType gives the target an entity type's instances are
// named by, or null when a rule cannot name one entity of the type.
export function refTargetForEntityType(entityTypeId) {
    const targets = REF_TARGETS.filter((t) => t.entityType === Number(entityTypeId));
    return targets.length === 1 ? targets[0] : null;
}

// parseEntityRefs reads typed refs (`deployment#12`, `deployment:7`); a bare id
// names an instance of `defaultTarget` when one is given and is dropped
// otherwise, as is anything else unreadable.
export function parseEntityRefs(text, defaultTarget = null) {
    const refs = [];
    for (const token of (text || "").split(/[\s,]+/).filter(Boolean)) {
        const match = /^(?:([a-z_]+)[#:])?(\d+)$/i.exec(token);
        if (!match) continue;
        const typed = match[1]?.toLowerCase();
        const target = typed
            ? REF_TARGETS.find((t) => t.name === typed || t.key.toLowerCase() === typed)
            : defaultTarget;
        const id = Number(match[2]);
        if (!target || !Number.isSafeInteger(id)) continue;
        refs.push(entityRef(target.key, id));
    }
    return refs;
}

// --- selectors ------------------------------------------------------------------------

export const exactSelector = (kind, values) => ({[SELECTOR_FIELDS[kind][0]]: {values: [...values]}});
export const allExcludingSelector = (kind, values = []) => ({[SELECTOR_FIELDS[kind][1]]: {values: [...values]}});
export const argumentSelector = (argumentId) => ({value: {argument: {argumentId: Number(argumentId)}}});
export const templateSelector = (selector) => ({value: {selector}});

// readSelector reads one selector position, plain (AuthzSelector) or template
// (AuthzTemplateSelector, an argument or a wrapped record), into
// {mode, values, argumentId}: mode is "all" (every value), "allExcept"
// (values are the exclusions), "list" (values are the members), "arg"
// (argumentId names the template argument) or "none" (nothing matches).
export function readSelector(sel, kind) {
    if (!sel) return {mode: "none", values: [], argumentId: 0};
    if (sel.value) {
        if (sel.value.argument) return {mode: "arg", values: [], argumentId: Number(sel.value.argument.argumentId || 0)};
        return readSelector(sel.value.selector, kind);
    }
    const [exactField, allField] = SELECTOR_FIELDS[kind];
    const all = sel[allField];
    if (all) return {mode: all.values?.length ? "allExcept" : "all", values: [...(all.values || [])], argumentId: 0};
    const exact = sel[exactField];
    if (exact) return {mode: exact.values?.length ? "list" : "none", values: [...(exact.values || [])], argumentId: 0};
    return {mode: "none", values: [], argumentId: 0};
}

// --- effects ------------------------------------------------------------------------------

export const allowEffect = (delegationAllowed) => ({value: {allow: {delegationAllowed: !!delegationAllowed}}});
export const denyEffect = (delegatedOnly) => ({value: {deny: {delegatedOnly: !!delegatedOnly}}});

// ruleEffect reads a rule's effect: an allow carries whether delegated (agent)
// sessions also receive it, a deny whether it fires for them only.
export function ruleEffect(rule) {
    const value = rule?.effect?.value || {};
    if (value.deny) return {deny: true, delegatedOnly: !!value.deny.delegatedOnly, delegationAllowed: false};
    return {deny: false, delegatedOnly: false, delegationAllowed: !!value.allow?.delegationAllowed};
}

// --- grants -------------------------------------------------------------------------------

export const grantTemplateId = (record) => Number(record?.grant?.value?.template?.templateId || 0);
export const grantRule = (record) => record?.grant?.value?.rule || null;

export const argumentBinding = (argumentId, kind, values) =>
    ({argumentId: Number(argumentId), values: {value: {[kind]: {values: [...values]}}}});

export function bindingValues(binding) {
    const value = binding?.values?.value || {};
    for (const key of Object.keys(ARGUMENT_KINDS)) {
        if (value[key]) return [...(value[key].values || [])];
    }
    return [];
}

export const templateGrantSource = (templateId, args) => ({value: {template: {templateId: Number(templateId), args}}});
export const ruleGrantSource = (rule) => ({value: {rule}});

// --- names ------------------------------------------------------------------------------------

export function positionValueName(kind, value, spaceNames) {
    if (kind === "entityRefs") return typeof value === "object" && value !== null ? formatRef(value) : String(value);
    const id = Number(value);
    if (kind === "permissions") return verbNames.get(id) || String(value);
    if (kind === "entityTypes") return entityNames.get(id) || String(value);
    if (kind === "spaces") {
        const named = spaceNames instanceof Map ? spaceNames.get(id) : undefined;
        return named !== undefined ? named : String(value);
    }
    return String(value);
}

// templateArguments lists a template's declared arguments with their position
// kind: the declared kind, or, for a record without one, the kind of the
// first selector that references it. Arguments with no kind either way are
// left out since nothing can be bound to them.
export function templateArguments(template) {
    const referenced = new Map();
    for (const rule of template?.rules || []) {
        for (const {key} of POSITIONS) {
            const view = readSelector(rule?.selector?.[key], key);
            if (view.mode === "arg" && !referenced.has(view.argumentId)) referenced.set(view.argumentId, key);
        }
    }
    return (template?.arguments || [])
        .map((a) => a && ({
            id: Number(a.id),
            name: a.name || `arg_${a.id}`,
            kind: positionOfArgumentKind.get(Number(a.kind)) || referenced.get(Number(a.id)),
        }))
        .filter((a) => a && a.kind);
}

// formatSelector renders one selector in the compact rule grammar: `*` for
// everything, `${name}` for an argument, comma-joined names for a list, with
// exclusions appended as `-name`. A selector that matches nothing renders ∅.
export function formatSelector(sel, kind, {spaceNames, argNames} = {}) {
    const view = readSelector(sel, kind);
    const name = (v) => positionValueName(kind, v, spaceNames);
    if (view.mode === "arg") {
        const argName = argNames instanceof Map ? argNames.get(view.argumentId) : undefined;
        return "${" + (argName || `arg_${view.argumentId}`) + "}";
    }
    if (view.mode === "all" || view.mode === "allExcept") return "*" + view.values.map((v) => `-${name(v)}`).join("");
    if (view.mode === "list") return view.values.map(name).join(",");
    return "∅";
}

// formatRule renders the grammar: the four positions and, on an allow rule,
// the delegation position. A deny has none: delegatedOnly narrows when the
// rule fires rather than what it matches, so callers render it separately.
export function formatRule(rule, opts = {}) {
    if (!rule) return "";
    const parts = POSITIONS.map(({key}) => formatSelector(rule.selector?.[key], key, opts));
    const effect = ruleEffect(rule);
    if (!effect.deny) parts.push(effect.delegationAllowed ? "true" : "false");
    return parts.join(":");
}

export function describeSelector(sel, kind, spaceNames) {
    const view = readSelector(sel, kind);
    const name = (v) => positionValueName(kind, v, spaceNames);
    if (view.mode === "all" || view.mode === "allExcept") {
        const except = view.values.length ? ` except ${view.values.map(name).join(", ")}` : "";
        return (kind === "spaces" ? "everywhere" : "everything") + except;
    }
    if (view.mode === "list") return view.values.map(name).join(", ");
    return "nothing";
}

// describeGrant produces the chip content for one grant record: template
// grants carry the template name with bound argument values filled in, direct
// grants a short natural reading of their single rule. `title` is always the
// raw rule grammar for hover.
export function describeGrant(record, templatesById, spaceNames) {
    const templateId = grantTemplateId(record);
    const template = templateId ? templatesById?.get?.(templateId) : null;
    if (templateId) {
        if (!template) {
            return {template: true, label: `grant template ${templateId}`, detail: "", title: "", delegable: false};
        }
        const args = templateArguments(template.spec);
        const bindings = new Map((record?.grant?.value?.template?.args || []).map((b) => [Number(b.argumentId), bindingValues(b)]));
        const detail = args
            .map((a) => (bindings.get(a.id) || []).map((v) => positionValueName(a.kind, v, spaceNames)).join(", "))
            .join("; ");
        const argNames = new Map(args.map((a) => [a.id, a.name]));
        const rules = template.spec?.rules || [];
        return {
            template: true,
            label: template.name,
            detail,
            title: rules.map((r) => formatRule(r, {spaceNames, argNames})).join(" · "),
            delegable: rules.some((r) => ruleEffect(r).delegationAllowed),
        };
    }
    const rule = grantRule(record);
    const selector = rule?.selector;
    const deny = ruleEffect(rule).deny;
    return {
        template: false,
        deny,
        label: `${deny ? "deny " : ""}${describeSelector(selector?.permissions, "permissions", spaceNames)}`,
        detail: `${describeSelector(selector?.entityTypes, "entityTypes", spaceNames)} · ${describeSelector(selector?.spaces, "spaces", spaceNames)}`,
        title: formatRule(rule, {spaceNames}),
        delegable: ruleEffect(rule).delegationAllowed,
    };
}

// The builtin grant template every user starts with. Its id is fixed by the backend
// (authz.ClusterAdminTemplateID); the name is the identity the UI trusts, with
// the id only as a fallback when the template record itself is not to hand.
export const CLUSTER_ADMIN_TEMPLATE_ID = 1;
const CLUSTER_ADMIN_NAME = "cluster_admin";

export function isClusterAdminGrant(grant, templatesById) {
    const templateId = grantTemplateId(grant);
    if (!templateId) return false;
    const template = templatesById?.get?.(templateId);
    if (!template) return templateId === CLUSTER_ADMIN_TEMPLATE_ID;
    return Boolean(template.builtin) && template.name === CLUSTER_ADMIN_NAME;
}

// --- the users of a grant ---------------------------------------------------------

// A grant selects either the users it lists, or every user but the ones it
// lists, or the service accounts it lists. A grant for every user selects no
// service account.
export const exactUsersSelector = (ids) => ({exactUsers: {values: [...ids].map(Number)}});
export const allUsersExcludingSelector = (ids = []) => ({allUsersExcluding: {values: [...ids].map(Number)}});
export const exactServiceAccountsSelector = (ids) => ({exactServiceAccounts: {values: [...ids].map(Number)}});

export const grantForAllUsers = (grant) => Boolean(grant?.users?.allUsersExcluding);
export const grantForServiceAccounts = (grant) => Boolean(grant?.users?.exactServiceAccounts);
export const grantUserIds = (grant) => (grant?.users?.exactUsers?.values || []).map(Number);
export const grantExcludedUserIds = (grant) => (grant?.users?.allUsersExcluding?.values || []).map(Number);
export const grantServiceAccountIds = (grant) => (grant?.users?.exactServiceAccounts?.values || []).map(Number);

export function grantSelectsUser(grant, userId) {
    const id = Number(userId || 0);
    if (!id) return false;
    return grantForAllUsers(grant) ? !grantExcludedUserIds(grant).includes(id) : grantUserIds(grant).includes(id);
}

// The grants a user holds: enabled ones that select it. A disabled grant
// gives nothing.
export const grantsHeldBy = (grants, userId) =>
    (grants || []).filter((g) => !g?.disabled && grantSelectsUser(g, userId));

// describeGrantUsers reads a grant's selector as a short phrase.
export function describeGrantUsers(grant, userName = (id) => `user ${id}`, accountName = (id) => `service account ${id}`) {
    if (grantForServiceAccounts(grant)) {
        const accounts = grantServiceAccountIds(grant);
        return accounts.length ? accounts.map(accountName).join(", ") : "nobody";
    }
    if (grantForAllUsers(grant)) {
        const excluded = grantExcludedUserIds(grant);
        return excluded.length ? `all users except ${excluded.map(userName).join(", ")}` : "all users";
    }
    const ids = grantUserIds(grant);
    return ids.length ? ids.map(userName).join(", ") : "nobody";
}

// grantRevokeBlock returns why a grant may not be taken away, or null when it
// may. `userId` names the one user it is taken from; without it the whole
// grant is deleted or disabled. Only cluster_admin is protected, in the two
// cases that lock somebody out: taking it off yourself, and taking the last
// one off the cluster. The backend guard behind this is broader: it refuses to
// remove the last enabled grant that can manage access, whatever grant
// template it came from, so a custom access-managing template does not unlock
// the last cluster_admin here. A grant of service accounts makes no cluster
// admin, so it is never protected and never counts as another one.
export function grantRevokeBlock(grant, {grants, templatesById, selfUserId, userId} = {}) {
    if (!isClusterAdminGrant(grant, templatesById) || grant?.disabled || grantForServiceAccounts(grant)) return null;
    const self = Number(selfUserId || 0);
    const losesSelf = userId ? Number(userId) === self : grantSelectsUser(grant, self);
    if (self && losesSelf) return "You cannot remove your own cluster_admin grant.";
    const whole = !userId || (!grantForAllUsers(grant) && grantUserIds(grant).length <= 1);
    if (!whole) return null;
    const others = (grants || []).filter((g) =>
        Number(g?.id || 0) !== Number(grant?.id || 0) && !g?.disabled && !grantForServiceAccounts(g) && isClusterAdminGrant(g, templatesById));
    if (!others.length) return "This is the last cluster_admin grant and cannot be removed.";
    return null;
}

// groupGrantsByUser indexes the grants that list users by each user they
// list. A grant for all users is on no row: it is everyone's.
export function groupGrantsByUser(grants) {
    const byUser = new Map();
    for (const grant of grants || []) {
        for (const userId of grantUserIds(grant)) {
            if (!byUser.has(userId)) byUser.set(userId, []);
            byUser.get(userId).push(grant);
        }
    }
    return byUser;
}

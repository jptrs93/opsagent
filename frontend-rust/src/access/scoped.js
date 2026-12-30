import {grantSelectsUser, grantTemplateKey, templateKey} from '../lib/authz.js';

// Permission numbers are one-based within each family.
export const families = {
    deployment: [
        'View',
        'ViewLogs',
        'Write',
        'Delete',
        'UseHostMounts',
        'UseHostNetwork',
        'UsePrivilegedPorts',
        'ManageIngress',
    ],
    secret: ['View', 'Reveal', 'Write', 'Delete'],
    custody: ['Rotate'],
    plainValue: ['View', 'Write', 'Delete'],
    asset: ['View', 'Write', 'Delete'],
    networkPolicy: ['View', 'Manage'],
    serviceAccount: ['View', 'Manage', 'RunAs'],
    clusterServiceAccount: ['View', 'Manage', 'RunAs'],
    node: ['View', 'ViewLogs', 'Enrol', 'Update', 'Evict', 'Upgrade'],
    space: ['Manage'],
    nodeAccessPolicy: ['View', 'Manage'],
    domainAllocation: ['View', 'Manage'],
    cluster: ['View', 'Configure'],
    user: ['View'],
    clusterAccess: ['View', 'Manage'],
    spaceAccess: ['View', 'Manage'],
    clusterCustody: ['Rotate'],
    clusterSource: ['View', 'Manage'],
    spaceSource: ['View', 'Manage'],
    source: ['Use'],
    spaceAdministration: ['Recover'],
};
export const local = new Set([
    'deployment',
    'secret',
    'plainValue',
    'asset',
    'networkPolicy',
    'serviceAccount',
    'custody',
    'spaceAccess',
    'spaceSource',
    'source',
]);

export const unbox = (union) => Object.entries(union.value)[0];

export function templateFor(grant, templates) {
    const key = grantTemplateKey(grant);
    if (!key) return;
    return templates.find((t) => templateKey(t) === key && (!t.spaceId || t.spaceId === grant.spaceId));
}

export function permittedRules(grant, templates) {
    const terms = grant.terms.grant.value;
    const direct = terms.clusterRules || terms.spaceRules;
    if (direct) return direct.rules;
    const binding = terms.spaceTemplateBinding;
    const template = templateFor(grant, templates);
    if (!template) return [];
    const targets = {
        deployment: binding?.deployments,
        serviceAccount: binding?.serviceAccounts,
        source: binding?.sources,
    };
    return template.spec.rules.map((rule) => {
        const [key, body] = unbox(rule.kind);
        const bound = targets[key];
        if (!bound) return rule;
        const values = bound.values.filter((id) => !body.targets || body.targets.values.includes(id));
        return {...rule, kind: {value: {[key]: {...body, targets: {values}}}}};
    });
}

export function checkAccountGrant(grant, templates) {
    const {exactServiceAccounts, exactClusterServiceAccounts} = grant.subjects.value;
    if (!exactServiceAccounts && !exactClusterServiceAccounts) return;
    if (exactServiceAccounts && !grant.spaceId) throw new Error('A space account requires a space grant.');
    for (const rule of permittedRules(grant, templates)) {
        if (!rule.effect.value.allow) continue;
        const {clusterAccess, spaceAccess, spaceAdministration} = rule.kind.value;
        if (
            clusterAccess?.permissions.includes(2) ||
            spaceAccess?.permissions.includes(2) ||
            spaceAdministration?.permissions.includes(1)
        ) {
            throw new Error('Only users can manage access or recover a space.');
        }
    }
}

export function mayRotate(grants, templates, user, spaceId) {
    const family = spaceId ? 'custody' : 'clusterCustody';
    let allowed = false;
    for (const grant of grants) {
        if (grant.disabled || (grant.spaceId ?? 0) !== (spaceId ?? 0)) continue;
        if (!grantSelectsUser(grant, user)) continue;
        for (const rule of permittedRules(grant, templates)) {
            if (!rule.kind.value[family]?.permissions.includes(1)) continue;
            if (rule.effect.value.deny && !rule.effect.value.deny.delegatedOnly) return false;
            if (rule.effect.value.allow) allowed = true;
        }
    }
    return allowed;
}

export function termsFor(scope, template, rules, bindings = {}) {
    if (scope && template) return {grant: {value: {spaceTemplateBinding: {templateId: template, ...bindings}}}};
    if (template) return {grant: {value: {clusterGrantTemplateId: template}}};
    if (!rules.length) throw new Error('Choose a template or add at least one rule.');
    for (const rule of rules) {
        const [name, body] = unbox(rule.kind);
        if (local.has(name) !== !!scope || !families[name])
            throw new Error('The rule belongs to a different scope.');
        if (rule.effect.value.deny && (name === 'spaceAccess' || name === 'clusterAccess'))
            throw new Error('Access management rules can only allow permissions.');
        if (!body.permissions.length) throw new Error('Select at least one permission in each rule.');
    }
    return {grant: {value: {[scope ? 'spaceRules' : 'clusterRules']: {rules}}}};
}

export function suggestion(spaceId, terms) {
    return {suggestion: {value: spaceId ? {suggestedSpaceGrant: {spaceId, terms}} : {clusterGrantTerms: terms}}};
}

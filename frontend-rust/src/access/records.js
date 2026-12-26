// The editor uses names. Only this boundary uses the numeric permission
// and argument tags of the Rust data model.
import {all, clusterScope, byId, exact, inputRef, resources, rule, subjects} from "./model.js";

const fields = [null, "spaces", "deployments", "accounts"];
const wireKey = field => field === "accounts" ? "serviceAccounts" : field;
const permissions = Object.fromEntries(Object.entries(resources).map(([kind, resource]) =>
    [kind, [null, ...resource.permissions]]));

function readRule(record, inputs) {
    const [[kind, body]] = Object.entries(record.kind.value);
    const {allow, deny} = record.effect.value;
    const fields = {effect: deny ? "deny" : "allow", delegated: !!(deny ? deny.delegatedOnly : allow.delegationAllowed)};
    const scope = (body.scope ?? body.spaces ?? body.serviceAccounts)?.value ?? {};
    if (scope.argument) {
        const input = byId(inputs, scope.argument.argumentId);
        fields[input.field] = inputRef(input.id);
    } else if (scope.spaces) {
        fields.spaces = exact(...scope.spaces.values);
    } else if (scope.clusterScope) {
        fields.spaces = clusterScope();
    } else if (scope.allSpaces) {
        fields.spaces = all();
    } else if (scope.deployments) {
        fields.deployments = exact(...scope.deployments.values);
    } else if (scope.serviceAccounts) {
        fields.accounts = exact(...scope.serviceAccounts.values);
    } else if (scope.allServiceAccounts) {
        fields.accounts = all();
    }
    return rule(kind, body.permissions.map(id => permissions[kind][id]), fields);
}

function writeRule(r) {
    const effect = r.effect === "deny" ? {deny: {delegatedOnly: r.delegated}} : {allow: {delegationAllowed: r.delegated}};
    const body = {permissions: r.permissions.map(name => permissions[r.kind].indexOf(name))};
    const scope = r.spaces ?? r.deployments ?? r.accounts;
    if (scope) {
        const key = r.spaces ? "spaces" : r.deployments ? "deployments" : "serviceAccounts";
        const value = scope.mode === "input" ? {argument: {argumentId: scope.id}}
            : scope.mode === "cluster" ? {clusterScope: {}}
            : scope.mode === "all" ? {[r.accounts ? "allServiceAccounts" : "allSpaces"]: {}}
            : {[key]: {values: scope.ids}};
        body[r.kind === "deployment" ? "scope" : key] = {value};
    }
    return {effect: {value: effect}, kind: {value: {[r.kind]: body}}};
}

export function readTemplate({id, name, builtin, spec, blockSeq}) {
    const inputs = spec.arguments.map(a => ({id: a.id, name: a.name, field: fields[a.kind]}));
    return {id, name, builtin, blockSeq, inputs, rules: spec.rules.map(r => readRule(r, inputs))};
}

export function writeTemplate(t) {
    return {id: t.id ?? 0, name: t.name, builtin: !!t.builtin, spec: {
        arguments: t.inputs.map(a => ({id: a.id, name: a.name, kind: fields.indexOf(a.field)})),
        rules: t.rules.map(writeRule),
    }};
}

export function readSource({value}) {
    if (value.rules) return {rules: value.rules.rules.map(r => readRule(r))};
    const bindings = Object.fromEntries(value.template.args.map(a => [a.argumentId, Object.values(a.values.value)[0].values]));
    return {template: value.template.templateId, bindings};
}

export function writeSource(g, templates) {
    if (!g.template) return {value: {rules: {rules: g.rules.map(writeRule)}}};
    const args = byId(templates, g.template).inputs.map(a => ({
        argumentId: a.id, values: {value: {[wireKey(a.field)]: {values: g.bindings[a.id]}}},
    }));
    return {value: {template: {templateId: g.template, args}}};
}

const selectors = {users: ["exactUsers", "users"], everyone: ["allUsers", "excluding"], accounts: ["exactServiceAccounts", "serviceAccounts"]};

export function readGrant({id, name, disabled, builtin, users, grant, blockSeq}) {
    const type = Object.keys(selectors).find(key => users.value[selectors[key][0]]);
    const [selector, list] = selectors[type];
    return {id, name: name ?? "", disabled, builtin, blockSeq, subject: subjects(type, ...users.value[selector][list]), ...readSource(grant)};
}

export function writeGrant(g, templates) {
    const [selector, list] = selectors[g.subject.type];
    return {id: g.id ?? 0, name: g.name || undefined, disabled: !!g.disabled, builtin: Number(g.builtin || 0),
        users: {value: {[selector]: {[list]: g.subject.ids}}}, grant: writeSource(g, templates)};
}

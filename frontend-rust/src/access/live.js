import van from 'vanjs-core';
import {authzGrantsS, authzTemplatesS, serviceAccountsS, spacesS, usersMapS} from '../state/deployments.js';
import {CLUSTER_GRANT, CLUSTER_GRANT_TEMPLATE, SPACE_GRANT, SPACE_GRANT_TEMPLATE} from '../state/tree.js';
import {create, held, remove, update, write} from '../state/write.js';
import {loginS} from '../state/login.js';
import {grantTemplateKey, grantSelectsUser} from '../lib/authz.js';
import {grantsOfAccount} from '../lib/serviceAccounts.js';
import {checkAccountGrant, families, local, mayRotate, permittedRules, suggestion, templateFor, termsFor, unbox} from './scoped.js';

const {button, div, input, label, optgroup, option, select, span, h2, p} = van.tags;
const SHARED_TEMPLATE = -1;
const choice = (id, name, selected) => option({value: String(id), selected: id === selected}, name);
const readable = (name) => name.replace(/([A-Z])/g, ' $1').toLowerCase();
const templates = () => authzTemplatesS.val;
const grants = () => authzGrantsS.val;
const owner = (row) =>
    row.spaceId
        ? spacesS.val.find((s) => s.id === row.spaceId)?.name || 'Space ' + row.spaceId
        : row.scope === 'space'
          ? 'Shared space template'
          : 'Cluster';
const kindOf = (type, row) =>
    type === 'templates'
        ? row.scope === 'space'
            ? SPACE_GRANT_TEMPLATE
            : CLUSTER_GRANT_TEMPLATE
        : row.spaceId
          ? SPACE_GRANT
          : CLUSTER_GRANT;
const bound = (row) => templateFor(row, templates());
const rules = (row) => row.spec?.rules ?? permittedRules(row, templates());
const ids = (text) => {
    if (!text.trim()) return [];
    const values = text
        .trim()
        .split(/[,\s]+/)
        .map(Number);
    if (values.some((n) => !Number.isSafeInteger(n) || n <= 0) || new Set(values).size !== values.length)
        throw new Error('Enter distinct positive IDs separated by commas.');
    return values;
};
const field = (name, control) => label({class: 'grid gap-1 text-xs text-gray-300'}, name, control);
const box = 'rounded border border-gray-600 bg-gray-900 px-2 py-1 text-sm text-gray-100';
const action = (name, onclick) =>
    button({class: box + ' cursor-pointer hover:border-cyan-300', type: 'button', onclick}, name);
const targets = (title, existing) =>
    field(title, input({class: box, placeholder: 'All targets', value: existing?.values.join(', ') ?? ''}));
function selectedTargets(field) {
    const values = ids(field.querySelector('input').value);
    return values.length ? {values} : undefined;
}

function ruleEditor(ownerId, initial) {
    const space = ownerId !== 0;
    const [start, body] = initial ? unbox(initial.kind) : [space ? 'deployment' : 'node', {}];
    const family = select(
        {class: box},
        ...Object.keys(families)
            .filter((k) => local.has(k) === space)
            .map((k) => choice(k, readable(k), start)),
    );
    const deny = initial?.effect.value.deny;
    const effect = select({class: box}, choice(0, 'Allow', deny ? 1 : 0), choice(1, 'Deny', deny ? 1 : 0));
    const delegation = input({
        type: 'checkbox',
        checked: !!(deny?.delegatedOnly || initial?.effect.value.allow?.delegationAllowed),
    });
    const permissions = div({class: 'flex flex-wrap gap-3'});
    const filter = targets('Target IDs', body.targets);
    const refresh = () => {
        const key = family.value;
        filter.hidden = ownerId === SHARED_TEMPLATE || !['deployment', 'serviceAccount', 'clusterServiceAccount', 'source'].includes(key);
        filter.style.display = filter.hidden ? 'none' : 'grid';
        permissions.replaceChildren(
            ...families[key].map((name, index) =>
                label(
                    {class: 'flex items-center gap-1 text-xs'},
                    input({
                        type: 'checkbox',
                        value: String(index + 1),
                        checked: key === start && !!body.permissions?.includes(index + 1),
                    }),
                    readable(name),
                ),
            ),
        );
    };
    family.onchange = () => {
        filter.querySelector('input').value = '';
        refresh();
    };
    refresh();
    const panel = div(
        {'data-testid': 'grant-rule', class: 'grid gap-3 rounded border border-gray-700 p-3'},
        div(
            {class: 'flex gap-2'},
            family,
            effect,
            action('Remove', () => panel.remove()),
        ),
        permissions,
        filter,
        label(
            {class: 'flex items-center gap-2 text-xs'},
            delegation,
            'Allow delegation or apply denial only to delegated access',
        ),
    );
    panel.readRule = () => ({
        effect: {
            value:
                effect.value === '1'
                    ? {deny: {delegatedOnly: delegation.checked}}
                    : {allow: {delegationAllowed: delegation.checked}},
        },
        kind: {
            value: {
                [family.value]: {
                    permissions: [...permissions.querySelectorAll('input:checked')].map((c) => Number(c.value)),
                    targets: filter.hidden ? undefined : selectedTargets(filter),
                },
            },
        },
    });
    return panel;
}

function openDialog(title, ...content) {
    const dialog = van.tags.dialog(
        {
            'aria-label': title,
            class: 'rounded-xl border border-gray-600 bg-gray-950 text-gray-100 p-0 m-auto w-[36rem] max-w-[96vw] max-h-[88vh] overflow-auto backdrop:bg-black/60',
        },
        div(
            {class: 'grid gap-4 p-5'},
            div(
                {class: 'flex items-center justify-between'},
                h2({class: 'text-lg font-medium'}, title),
                action('Close', () => dialog.close()),
            ),
            ...content,
        ),
    );
    dialog.onclose = () => dialog.remove();
    document.body.append(dialog);
    dialog.showModal();
    return dialog;
}

function inspect(rows) {
    openDialog(
        'Access details',
        ...rows.map((row) =>
            div(
                {class: 'grid gap-1'},
                span(
                    {class: 'font-medium'},
                    [owner(row), row.name, row.terms && bound(row)?.name, row.disabled && 'Disabled']
                        .filter(Boolean)
                        .join(' · '),
                ),
                ...rules(row).map((rule) => {
                    const [family, body] = unbox(rule.kind);
                    const {deny, allow} = rule.effect.value;
                    const prefix = deny
                        ? deny.delegatedOnly
                            ? 'Deny delegated'
                            : 'Deny'
                        : allow.delegationAllowed
                          ? 'Allow with delegation'
                          : 'Allow';
                    const targets = body.targets ? ' · IDs ' + body.targets.values.join(', ') : '';
                    return p(
                        {class: 'text-sm text-gray-300'},
                        prefix +
                            ' · ' +
                            readable(family) +
                            ' · ' +
                            body.permissions.map((id) => readable(families[family][id - 1])).join(', ') +
                            targets,
                    );
                }),
            ),
        ),
        rows.length ? '' : p('No visible grants.'),
    );
}

function edit({record, user, serviceAccount, template = false, offer}) {
    const ownerId = record?.spaceId || serviceAccount?.spaceId || (record?.scope === 'space' ? SHARED_TEMPLATE : 0);
    const scope = select(
        {class: box, disabled: !!(record || serviceAccount?.spaceId)},
        choice(0, 'Cluster', ownerId),
        ...(template ? [choice(SHARED_TEMPLATE, 'Shared space template', ownerId)] : []),
        ...spacesS.val.filter((s) => s.id && !s.deleted).map((s) => choice(s.id, s.name, ownerId)),
    );
    const name = input({
        class: box,
        value: record?.name ?? '',
        placeholder: template ? 'Template name' : 'Optional name',
    });
    const accountGroup = serviceAccount?.spaceId ? 'exactServiceAccounts' : 'exactClusterServiceAccounts';
    const [who, selection] = record?.subjects
        ? unbox(record.subjects)
        : [serviceAccount ? accountGroup : 'exactUsers', {}];
    const subjects = select(
        {class: box, 'aria-label': 'Subject type'},
        choice('exactUsers', 'Users', who),
        choice('allUsers', 'Everyone except', who),
        choice('exactServiceAccounts', 'Space service accounts', who),
        choice('exactClusterServiceAccounts', 'Cluster service accounts', who),
    );
    const people = select({multiple: true, 'aria-label': 'Subjects', class: box + ' min-h-24'});
    const selected = selection.users ||
        selection.excluding ||
        selection.serviceAccounts || [user?.id || serviceAccount?.id];
    const listSubjects = () => {
        const options =
            subjects.value === 'exactServiceAccounts'
                ? serviceAccountsS.val.filter((a) => a.spaceId === Number(scope.value))
                : subjects.value === 'exactClusterServiceAccounts'
                  ? serviceAccountsS.val.filter((a) => !a.spaceId)
                  : [...usersMapS.val].map(([id, u]) => ({...u, id}));
        if (subjects.value === who)
            for (const id of selected)
                if (id && !options.some((o) => o.id === id)) options.push({id, name: 'ID ' + id});
        people.replaceChildren(
            ...options.map((o) =>
                choice(
                    o.id,
                    o.name || 'ID ' + o.id,
                    subjects.value === who && selected.includes(o.id) ? o.id : undefined,
                ),
            ),
        );
    };
    subjects.onchange = listSubjects;
    const source = select({class: box});
    const rows = div({class: 'grid gap-2'});
    const add = action('Add rule', () => rows.append(ruleEditor(Number(scope.value))));
    const direct = div({class: 'grid gap-2'}, rows, add);
    const original = record?.terms?.grant.value;
    const limits = div({class: 'grid gap-2'});
    let narrow;
    source.onchange = () => {
        const binding = source.value !== '0' && scope.value !== '0';
        direct.style.display = source.value === '0' ? 'grid' : 'none';
        limits.style.display = binding ? 'grid' : 'none';
        // A target ID belongs to a family in one template and one space.
        // Changing any of these must discard the previous selection.
        narrow = {};
        if (binding) {
            const saved = original?.spaceTemplateBinding;
            const current = saved?.templateId === Number(source.value) ? saved : undefined;
            for (const key of ['deployments', 'serviceAccounts', 'sources'])
                narrow[key] = targets(readable(key) + ' IDs', current?.[key]);
        }
        limits.replaceChildren(...Object.values(narrow));
    };
    scope.onchange = () => {
        const space = scope.value !== '0';
        subjects.options[2].disabled = !space;
        if (!space && subjects.value === 'exactServiceAccounts') subjects.value = 'exactUsers';
        listSubjects();
        const visible = templates().filter(
            (t) => t.scope === (space ? 'space' : 'cluster') && (!t.spaceId || t.spaceId === Number(scope.value)),
        );
        const current = original?.spaceTemplateBinding?.templateId || original?.clusterGrantTemplateId || 0;
        source.replaceChildren(choice(0, 'Direct rules', current));
        const choices = (items) => items.map((t) => choice(t.id, t.name, current));
        if (space) {
            // A local and a shared template may have the same name.
            const shared = visible.filter((t) => !t.spaceId);
            const local = visible.filter((t) => t.spaceId);
            if (shared.length) source.append(optgroup({label: 'Shared'}, ...choices(shared)));
            if (local.length) source.append(optgroup({label: 'Local'}, ...choices(local)));
        } else {
            source.append(...choices(visible));
        }
        const existing = record?.spec?.rules || original?.spaceRules?.rules || original?.clusterRules?.rules || [];
        rows.replaceChildren(...existing.map((r) => ruleEditor(Number(scope.value), r)));
        source.onchange();
    };
    scope.onchange();
    const error = p({role: 'alert', class: 'text-sm text-red-300'});
    const type = template ? 'templates' : 'grants';
    const base = record && held(kindOf(type, record), record.id);
    const save = action(
        offer ? 'Add privilege' : record ? 'Save' : template ? 'Create template' : 'Create grant',
        async () => {
            save.disabled = true;
            try {
                const owner = Number(scope.value);
                const spaceId = owner > 0 ? owner : undefined;
                const bindingId = Number(source.value);
                const binding = Object.fromEntries(
                    Object.entries(narrow).map(([key, f]) => [key, selectedTargets(f)]),
                );
                const selectedRules = bindingId ? [] : [...rows.children].map((el) => el.readRule());
                const terms = termsFor(owner, bindingId, selectedRules, binding);
                if (offer) {
                    offer(suggestion(spaceId, terms));
                    dialog.close();
                    return;
                }
                const entity = {id: record?.id ?? 0, name: name.value.trim() || undefined, spaceId};
                if (template) {
                    if (!entity.name) throw new Error('Choose a name.');
                    entity.builtin = 1;
                    entity.spec = {rules: selectedRules};
                } else {
                    const group = subjects.value;
                    const selected = [...people.selectedOptions].map((o) => Number(o.value));
                    if (!selected.length && group !== 'allUsers') throw new Error('Select a subject.');
                    entity.disabled = !!record?.disabled;
                    if (!owner) entity.builtin = 1;
                    entity.subjects = {
                        value: {
                            [group]: {
                                [group === 'allUsers'
                                    ? 'excluding'
                                    : group === 'exactUsers'
                                      ? 'users'
                                      : 'serviceAccounts']: selected,
                            },
                        },
                    };
                    entity.terms = terms;
                    checkAccountGrant(entity, templates());
                }
                const kind = kindOf(type, {scope: owner ? 'space' : 'cluster', spaceId});
                await write(record ? update(kind, record.id, () => entity, base) : create(kind, entity));
                dialog.close();
            } catch (e) {
                error.textContent = e.message;
            } finally {
                save.disabled = false;
            }
        },
    );
    const dialog = openDialog(
        template
            ? record
                ? 'Edit grant template'
                : 'New grant template'
            : offer
              ? 'Add privilege'
              : record
                ? 'Edit grant'
                : 'New grant',
        field('Scope', scope),
        ...(offer ? [] : [field('Name', name)]),
        ...(offer || template ? [] : [subjects, people]),
        ...(template ? [] : [field('Permissions', source)]),
        direct,
        limits,
        error,
        save,
    );
}

export const canRotateCustody = (spaceId) => mayRotate(grants(), templates(), loginS.val?.userId, spaceId);

export function liveAccess() {
    const summary = (row) => {
        const template = !!grantTemplateKey(row);
        const label = template ? bound(row)?.name || 'Unavailable template' : 'Direct grant';
        return {template, label: [label, owner(row)].join(' · ')};
    };
    const explain = (element, row) => {
        element.addEventListener('click', () => inspect([row]));
        return element;
    };
    const trigger = (name, rows) => ({
        'aria-label': 'Explain access for ' + name,
        role: 'button',
        tabindex: 0,
        onclick: () => inspect(rows()),
        onkeydown: (e) => {
            if (e.key === 'Enter') inspect(rows());
        },
    });
    const count = (row) => rules(row).length + ' rules';
    return {
        editGrant: edit,
        editTemplate: (record) => edit({template: true, record}),
        offer: (add) => edit({offer: add}),
        describeOffer({suggestion: {value}}) {
            const row = value.suggestedSpaceGrant || {terms: value.clusterGrantTerms};
            return {...summary(row), detail: count(row)};
        },
        describe: summary,
        counts: count,
        summary: (row) =>
            action((row.terms ? summary(row).label : owner(row)) + ' · ' + count(row), () => inspect([row])),
        userTrigger: (user) => trigger(user.name, () => grants().filter((g) => grantSelectsUser(g, user.id))),
        accountTrigger: (a) => trigger(a.name, () => grantsOfAccount(grants(), a)),
        grant: explain,
        template: explain,
        remove: (type, row) => write(remove(kindOf(type, row), row.id, row)),
        removeUser: (row, remaining) =>
            write(
                remaining.length
                    ? update(
                          kindOf('grants', row),
                          row.id,
                          (g) => {
                              g.subjects = {value: {exactUsers: {users: remaining}}};
                          },
                          row,
                      )
                    : remove(kindOf('grants', row), row.id, row),
            ),
        setDisabled: (row, disabled) =>
            write(
                update(
                    kindOf('grants', row),
                    row.id,
                    (g) => {
                        g.disabled = disabled;
                    },
                    row,
                ),
            ),
    };
}

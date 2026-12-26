// The dialog that adds or edits the rules of a grant or a grant template.
// It starts from the permissions: search and pick them, then answer where
// they apply, one question per step. Permissions of several resources
// become one rule per resource with the same effect and scope.
import van from "vanjs-core";
import {permissionId} from "./columns.js";
import {catalogue, search} from "./catalogue.js";
import {permissionDialog} from "./explanationPanel.js";
import {checkIcon, infoIcon, closeIcon, cogIcon, columnsIcon, fileIcon, folderIcon, keyRoundIcon, linkIcon, lockIcon,
    plainValueSlidersIcon, robotIcon, searchIcon, secretKeyIcon, shieldCheckIcon, userPlusIcon} from "../lib/icons.js";
import {byId, target, checkRule, all, clusterScope, exact, scopeFields, inputProblem, inputRef, inputsFor, resources, rule,
    scopeNames} from "./model.js";
import {pickItems} from "./picker.js";
import {action, block, button, choice, field, foot, h3, input, label, permissionBadge, segments, small, span,
    stepper, titleBar} from "./views.js";

const icons = {
    deployment: columnsIcon, secret: secretKeyIcon, plainValue: plainValueSlidersIcon, asset: fileIcon,
    networkPolicy: linkIcon, serviceAccount: robotIcon, node: columnsIcon, space: folderIcon,
    nodeAccessPolicy: shieldCheckIcon, spaceDomainPolicy: lockIcon, cluster: cogIcon,
    user: userPlusIcon, access: keyRoundIcon, custody: shieldCheckIcon,
};
export const resourceIcon = kind => span({class: "resource-icon"}, icons[kind]());

// The scope of a rule as chips of a badge: [text, kind].
export function scopeChips(db, r, inputs) {
    const chips = [];
    for (const key of scopeFields(r)) {
        const s = r[key];
        if (s.mode === "input") chips.push(["$" + byId(inputs, s.id).name, "input"]);
        else if (s.mode === "cluster") chips.push(["all spaces + system", "all"]);
        else if (key === "spaces" && s.mode === "all") chips.push(["all spaces", "all"]);
        else if (s.mode === "exact") {
            chips.push(...s.ids.map(id => [target(db, key, id).name, key === "spaces" ? "" : "target"]));
        }
    }
    return chips;
}

const stageNames = {target: "Scope", permissions: "Permissions", ...scopeNames};
export const question = key => "Which " + scopeNames[key].toLowerCase() + "?";

export function ruleEditor(ctx, {original, otherRules, template, service, inputs, nextInput, apply, onClose}) {
    // The dialog owns its draft until it is applied. This includes edits to
    // the names of inputs that other rules share.
    const db = ctx.db;
    const args = structuredClone(inputs);
    const draft = structuredClone({
        effect: original?.effect ?? "allow", delegated: original?.delegated ?? false,
        system: original?.spaces?.mode === "cluster",
        spaces: original?.spaces?.mode === "cluster" ? all() : original?.spaces ?? exact(),
        deployments: original?.deployments ?? exact(),
        accounts: original?.accounts ?? {mode: "all"},
    });
    const picked = new Set(original?.permissions.map(p => permissionId(original.kind, p)));
    let step = 0;
    let active = 0;
    const memos = {};

    const dialog = van.tags.dialog({class: "access-ui", "data-layout": "rule",
        "aria-labelledby": "rule-title", onclose() { dialog.remove(); onClose(); }});
    const close = () => dialog.close();
    const body = block("builder-body app-scroll");
    const error = block("error");
    error.setAttribute("role", "alert");
    const title = titleBar(original ? "Edit rule" : "Add rule", "", close);
    title.querySelector("h2").id = "rule-title";
    const controls = foot();
    dialog.append(title, body, controls);
    document.body.append(dialog);

    const kinds = () => Object.keys(resources).filter(kind =>
        resources[kind].permissions.some(p => picked.has(permissionId(kind, p))));
    let specific = !!original?.deployments;
    const fieldsFor = kind => kind === "deployment" ? [specific ? "deployments" : "spaces"] : resources[kind].scopes;
    const scoped = key => kinds().filter(kind => fieldsFor(kind).includes(key));
    const stages = () => ["permissions", ...(kinds().includes("deployment") ? ["target"] : []), ...["spaces", "deployments", "accounts"].filter(key => scoped(key).length)];

    function rules() {
        return kinds().map(kind => {
            const fields = {effect: draft.effect, delegated: !service && draft.delegated};
            for (const key of fieldsFor(kind)) fields[key] = structuredClone(draft[key]);
            if (kind === "custody" && fields.spaces.mode === "all" && draft.system) fields.spaces = clusterScope();
            return rule(kind, resources[kind].permissions.filter(p => picked.has(permissionId(kind, p))), fields);
        });
    }

    // --- step 1: the permissions ------------------------------------------------

    const query = input({type: "search", class: "perm-query", placeholder: "Search permissions, e.g. logs or secret.reveal",
        "aria-label": "Search permissions", autocomplete: "off", spellcheck: false});
    const chosen = block("perm-chosen");
    const results = block("perm-results app-scroll");
    const blocked = entry => draft.effect === "deny" && entry.kind === "access";

    function toggle(id, on = !picked.has(id)) {
        if (on) picked.add(id);
        else picked.delete(id);
        error.textContent = "";
        list();
        footer();
    }

    function list() {
        const found = search(query.value).filter(entry => !blocked(entry));
        active = Math.min(active, Math.max(found.length - 1, 0));
        chosen.replaceChildren(...catalogue.filter(entry => picked.has(entry.id)).map(entry =>
            span({class: "perm-pick " + draft.effect}, van.tags.code(entry.id), button({type: "button",
                "aria-label": "Remove " + entry.id, onclick: () => { toggle(entry.id, false); query.focus(); }}, closeIcon()))));
        const byKind = Object.groupBy(found, entry => entry.kind);
        results.replaceChildren(...Object.entries(byKind).map(([kind, entries]) => {
            const all = entries.every(entry => picked.has(entry.id));
            return block("perm-group",
                block("line", h3(resourceIcon(kind), resources[kind].name,
                    small(kind === "custody" ? "in spaces or cluster-wide" : resources[kind].scopes.includes("spaces") ? "in spaces" : "cluster-wide")),
                    button({type: "button", class: "link", onclick() {
                        for (const entry of entries) all ? picked.delete(entry.id) : picked.add(entry.id);
                        list();
                        footer();
                    }}, all ? "Clear" : "Select all")),
                block("verb-list", entries.map(entry => {
                    const [resource, verb] = entry.id.split(".");
                    return block("permission-option", label({class: "verb" + (found[active] === entry && query.value ? " active" : "")},
                        input({type: "checkbox", checked: picked.has(entry.id),
                            onchange: e => toggle(entry.id, e.target.checked)}),
                        span(van.tags.code(span({class: "perm-resource"}, resource + "."), verb), small(entry.hint))),
                        button({type: "button", class: "icon explain-option", title: "Explain " + entry.id,
                            "aria-label": "Explain " + entry.id, onclick: () => permissionDialog(entry.id)}, infoIcon()));
                })));
        }));
        if (!found.length) results.append(block("perm-empty", "No permission matches “" + query.value + "”."));
        results.querySelector(".active")?.scrollIntoView({block: "nearest"});
    }

    query.oninput = () => { active = 0; list(); };
    query.onkeydown = e => {
        const found = search(query.value).filter(entry => !blocked(entry));
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            active = (active + (e.key === "ArrowDown" ? 1 : found.length - 1)) % Math.max(found.length, 1);
            list();
        } else if (e.key === "Enter" && query.value && found[active]) {
            e.preventDefault();
            toggle(found[active].id);
            query.value = "";
            active = 0;
            list();
        } else if (e.key === "Backspace" && !query.value && picked.size) {
            toggle(catalogue.findLast(entry => picked.has(entry.id)).id, false);
        }
    };

    function permissionStep() {
        const deny = draft.effect === "deny";
        list();
        return [
            block("line", h3({class: "question"}, "What should this rule " + draft.effect + "?"),
                segments([["allow", "Allow"], ["deny", "Deny"]], draft.effect, value => {
                    if (draft.effect === value) return;
                    draft.effect = value;
                    draft.delegated = false;
                    for (const entry of catalogue) if (blocked(entry)) picked.delete(entry.id);
                    render();
                    query.focus();
                })),
            label({class: "perm-search"}, searchIcon(), chosen, query),
            results,
            deny ? small("Access control cannot be denied.") : "",
            service ? "" : label({class: "delegate"}, input({type: "checkbox", checked: draft.delegated,
                onchange: e => { draft.delegated = e.target.checked; }}), robotIcon(),
                deny ? "Only deny agent sessions" : "Also allow agent sessions"),
        ];
    }

    // --- the scope steps ----------------------------------------------------------

    function recap() {
        return block("perm-flow", rules().flatMap(r => r.permissions.map(p => permissionBadge({
            name: permissionId(r.kind, p), denied: r.effect === "deny", agent: !service && (r.delegated || r.effect === "deny"),
            agentOnly: r.effect === "deny" && r.delegated, chips: scopeChips(db, r, args),
        }))));
    }

    function ask(key) {
        const mine = args.filter(a => a.field === key);
        if (mine.length) return draft[key] = inputRef(mine[0].id);
        const base = key === "accounts" ? "service_accounts" : key;
        const id = nextInput++;
        args.push({id, name: args.some(a => a.name === base) ? base + "_" + id : base, field: key});
        draft[key] = inputRef(id);
    }

    function inputFields(key) {
        const scope = draft[key];
        const arg = byId(args, scope.id);
        const mine = args.filter(a => a.field === key);
        const options = [...mine.map(a => [String(a.id), "$" + a.name]), ["new", "New input"]];
        const shared = otherRules.some(r => r[key]?.id === arg.id);
        return block("scope-field",
            field("Input", choice("Input", String(arg.id), options, value => {
                if (value === "new") {
                    const id = nextInput++;
                    args.push({id, name: key + "_" + id, field: key});
                    draft[key] = inputRef(id);
                } else draft[key] = inputRef(Number(value));
                render();
            })),
            field(shared ? "Shared input name" : "Input name", input({value: arg.name, placeholder: "e.g. release_spaces",
                oninput: e => { arg.name = e.target.value; error.textContent = ""; }})),
            small("Whoever makes a grant from this template chooses the " + scopeNames[key].toLowerCase() + "."));
    }

    function scopeStep(key) {
        if (key === "target") return [
            recap(), h3({class: "question"}, "Where should deployment permissions apply?"),
            segments([["spaces", "By space"], ["deployments", "Specific deployments"]],
                specific ? "deployments" : "spaces", value => { specific = value === "deployments"; render(); }),
            small(specific ? "Applies only to the deployments you choose. It cannot authorize creation."
                : "Covers current and future deployments in the spaces you choose."),
        ];
        const scope = draft[key];
        const noun = scopeNames[key].toLowerCase();
        const spaces = key === "spaces";
        const modes = spaces ? [["exact", "Selected spaces"], ["all", "All spaces"]]
            : key === "deployments" ? [["exact", "Specific deployments"]]
            : [["all", "Every service account"], ["exact", "Specific service accounts"]];
        if (template) modes.push(["input", "Ask at grant time"]);
        const rows = db[key];
        const pick = () => pickItems({db, key, selected: scope.ids, update: ids => { scope.ids = ids; render(); },
            rows, memo: memos[key + scope.mode] ??= {}});
        const wide = kinds().filter(kind => !resources[kind].scopes.length);
        const applies = scoped(key).map(kind => resources[kind].name.toLowerCase()).join(", ");
        return [
            recap(),
            block("line", h3({class: "question"}, question(key)),
                segments(modes, scope.mode, value => {
                    if (scope.mode === value) return;
                    if (value === "input") ask(key);
                    else draft[key] = value === "exact" ? exact() : all();
                    render();
                })),
            kinds().length > scoped(key).length ? small("For the permissions on " + applies + "."
                + (spaces && wide.length ? " The others hold across the cluster." : "")) : "",
            scope.mode === "input" ? inputFields(key) : "",
            scope.mode === "exact" ? rows.length ? pick() : small("No " + noun + " available.") : "",
            scope.mode === "exact" && !spaces ? small("A rule on specific " + noun + " cannot create one.") : "",
            scope.mode === "all" ? small("Includes " + noun + " created later.") : "",
            spaces && scope.mode === "all" && kinds().includes("custody")
                ? label({class: "delegate"}, input({type: "checkbox", checked: draft.system,
                    onchange: e => { draft.system = e.target.checked; render(); }}), "Include system ingress for custody.rotate") : "",
        ];
    }

    function leave(key) {
        if (key === "permissions") return picked.size ? "" : "Select at least one permission.";
        if (key === "target") return "";
        return draft[key].mode === "exact" && !draft[key].ids.length ? "Select at least one " + scopeNames[key].toLowerCase().replace(/s$/, "") + "." : "";
    }

    function finish() {
        const out = rules();
        const relevant = inputsFor({inputs: args, rules: [...otherRules, ...out]});
        const issue = out.map(r => checkRule(db, r, relevant)).find(Boolean) || inputProblem(relevant);
        if (issue) return error.textContent = issue;
        apply(out, relevant, nextInput);
        close();
    }

    function footer() {
        const list = stages();
        const last = step >= list.length - 1;
        const advance = () => {
            error.textContent = leave(list[step]);
            if (error.textContent) return;
            if (last) return finish();
            step++;
            render(true);
        };
        controls.replaceChildren(error, block("wrap", action("Cancel", close),
            step ? action("Back", () => { step--; render(true); }) : "",
            last && picked.size ? action(original ? "Save rule" : "Add rule", advance, "primary", checkIcon)
                : action("Continue", advance, "primary")));
        const names = picked.size ? list.map(key => stageNames[key]) : ["Permissions", "Scope"];
        progress.replaceChildren(...stepper(names, step, i => { step = i; render(true); }));
        progress.hidden = names.length < 2;
    }

    const progress = block("steps");

    function render(reset = false) {
        const prev = body.scrollTop;
        const focus = [...body.querySelectorAll("input,select,button")].indexOf(document.activeElement);
        error.textContent = "";
        const key = stages()[step];
        body.replaceChildren(progress, ...(step ? scopeStep(key) : permissionStep()).flat());
        footer();
        if (reset) (step ? body.querySelector(".segments button[aria-pressed=true]") : query).focus({preventScroll: true});
        else if (focus >= 0) body.querySelectorAll("input,select,button")[focus]?.focus({preventScroll: true});
        body.scrollTop = reset ? 0 : prev;
    }

    render();
    dialog.showModal();
    query.focus();
}

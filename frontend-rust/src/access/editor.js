import van from "vanjs-core";
import {checkIcon, editIcon, plusIcon, trashIcon} from "../lib/icons.js";
import {byId, target, countLabel, inputsFor, references, rulesOf, subjects, templateGrant} from "./model.js";
import {permissionId, viewerColumns} from "./columns.js";
import {permissionDialog, prerequisiteWarnings} from "./explanationPanel.js";
import {pickRecipients} from "./picker.js";
import {ruleEditor, scopeChips} from "./ruleEditor.js";
import {templateDialog} from "./templateDialog.js";
import {accessBoard, action, block, boardView, button, field, foot, h3, iconButton, input,
    permissionBadge, permissionCounts, segments, small, span, titleBar} from "./views.js";

export function editor(ctx, type, record, preset = {}) {
    const {db, close, show, change} = ctx;
    const template = type === "templates";
    const subject = preset.person ? subjects(preset.type, preset.person.id) : subjects("users");
    const draft = record ? structuredClone(record) : {name: "", ...(template ? {inputs: []} : {subject})};
    const rules = draft.rules ?? [];
    let inputs = draft.inputs ?? [];
    let nextInput = Math.max(0, ...inputs.map(a => a.id)) + 1;
    // A grant holds rules of its own or one grant template, never both.
    let source = preset.template ? templateGrant(preset.template, subject) : draft.template ? draft : null;
    const service = () => !template && draft.subject.type === "accounts";
    const linked = template && draft.id ? references(db, draft) : [];
    const title = titleBar(preset.offer ? "Add privilege" : (draft.id ? "Edit " : "New ") + (template ? "grant template" : "grant"), "", close);
    const body = block("builder-body app-scroll" + (preset.offer ? "" : " grant-fields"));
    const access = preset.offer ? body : block("grant-access app-scroll");
    const preview = block("rule-preview app-scroll");
    const error = block("error");
    error.setAttribute("role", "alert");
    const view = boardView();

    function directRules() {
        return service() ? rules.map(r => ({...r, delegated: false})) : rules;
    }

    function editRule(index) {
        ruleEditor(ctx, {
            original: rules[index], otherRules: rules.filter((_, i) => i !== index),
            template, service: service(), inputs, nextInput,
            apply(stated, args, next) {
                rules.splice(index, 1, ...stated);
                inputs = args;
                nextInput = next;
            },
            onClose() {
                render();
                const target = body.querySelectorAll(".rule-summary")[index] ?? body.querySelector(".add-rule");
                target.focus({preventScroll: true});
                target.scrollIntoView({block: "nearest"});
            },
        });
    }

    function useTemplate(start = 0) {
        templateDialog(ctx, {
            current: source, start,
            apply(next) { source = next; },
            onClose() {
                render();
                body.querySelector(".rule-summary, .add-rule").focus({preventScroll: true});
            },
        });
    }

    // The grant template of the grant, as one row with what each input is bound to.
    function templateRow() {
        const t = byId(db.templates, source.template);
        const chips = t.inputs.flatMap(a => source.bindings[a.id].length
            ? source.bindings[a.id].map(id => span({class: "perm-chip" + (a.field === "spaces" ? "" : " target")}, target(db, a.field, id).name))
            : span({class: "perm-chip except"}, "choose $" + a.name));
        return block("rule-list", block("line", h3("Grant template")),
            block("rule-row", button({type: "button", class: "rule-summary", onclick: () => useTemplate()},
                span({class: "perm-badge"}, van.tags.code(t.name), chips), small(permissionCounts(db, rulesOf(db, source)))),
                iconButton("Change the grant template", editIcon, () => useTemplate()),
                iconButton("Remove the grant template", trashIcon, () => { source = null; render(); })));
    }

    // A rule reads as the badges of its permissions. The row opens it.
    function ruleList(list) {
        const add = action("Add rule", () => editRule(rules.length), "add-rule", plusIcon);
        if (!list.length) return block("empty-rules", h3("What access should this " + (template ? "template" : "grant") + " give?"),
            small(template ? "Search for a permission, then choose where it applies."
                : "Add your own rules or use a grant template."),
            block("wrap", add, template ? "" : action("Use template", () => useTemplate(), "add-rule", plusIcon)));
        return block("rule-list", block("line", h3(countLabel(list.length, "rule")), add),
            list.map((r, i) => {
                const deny = r.effect === "deny";
                const chips = scopeChips(db, r, inputs);
                const edit = button({type: "button", class: "rule-summary", onclick: () => editRule(i)}, r.permissions.map(p => permissionBadge({
                    name: permissionId(r.kind, p), denied: deny, agent: deny ? !service() : r.delegated,
                    agentOnly: deny && r.delegated})),
                    small(chips.length ? chips.map(([text]) => text).join(", ") : "cluster-wide"));
                return block("rule-row", edit, iconButton("Edit rule " + (i + 1), editIcon, () => editRule(i)),
                    iconButton("Remove rule " + (i + 1), trashIcon, () => {
                        rules.splice(i, 1);
                        inputs = inputsFor({inputs, rules});
                        render();
                    }));
            }));
    }

    function recipients() {
        const types = [["users", "Users"], ["accounts", "Service accounts"]];
        // Only an existing all-user grant can edit its exclusions.
        if (record?.subject.type === "everyone") types.push(["everyone", "All users"]);
        const choices = new Map([[draft.subject.type, draft.subject]]);
        const root = block("recipients");
        function display() {
            const s = draft.subject;
            const picker = segments(types, s.type, value => {
                if (s.type === value) return;
                if (!choices.has(value)) choices.set(value, subjects(value));
                draft.subject = choices.get(value);
                display();
                render();
            });
            root.replaceChildren(block("line", h3("Who receives this grant?"), picker),
                pickRecipients(db, s));
        }
        display();
        return root;
    }

    const name = input({value: draft.name, placeholder: template ? "e.g. support_reader" : "e.g. payments_team",
        oninput: e => { draft.name = e.target.value; error.textContent = ""; }});
    if (template) body.append(access, block("quiet", field("Template name", name)));
    else if (!preset.offer) body.append(recipients(), access,
        block("quiet", field("Label", name, small("Optional. A name to find this grant by."))));

    function render() {
        const scroll = access.scrollTop;
        const controls = () => [...access.querySelectorAll("input,select,button")];
        const focus = controls().indexOf(document.activeElement);
        error.textContent = "";
        access.replaceChildren();
        const t = source && byId(db.templates, source.template);
        const list = source ? rulesOf(db, source) : directRules();
        access.append(source ? templateRow() : ruleList(list));
        const context = {db, rules: list, inputs: t ? t.inputs : inputs, template, service: service(), disabled: draft.disabled};
        const columns = viewerColumns(db, list, context.inputs, context.service);
        access.append(prerequisiteWarnings(context));
        preview.replaceChildren(accessBoard(ctx, columns, {service: service(), title: "Permission preview", view,
            explain: id => permissionDialog(id, context),
            counts: list.length ? permissionCounts(db, list) : ""}));
        if (!service() && list.some(r => r.kind === "access" && r.permissions.includes("Write"))) {
            access.append(block("notice", "Granting access.write makes a user a cluster administrator. Delegating it gives agents the same authority."));
        }
        if (linked.length) access.append(block("notice", "Changes apply to " + linked.map(g => g.name || "#" + g.id).join(", ") + "."));
        if (draft.disabled) access.append(block("notice", "Disabled grants do not give access."));
        if (focus >= 0) controls()[focus]?.focus({preventScroll: true});
        access.scrollTop = scroll;
    }

    function save() {
        if (template) return change(type, {...draft, rules, inputs}, false, error);
        const g = {id: draft.id, blockSeq: draft.blockSeq, name: draft.name, subject: draft.subject, disabled: draft.disabled};
        if (source) return change(type, {...g, template: source.template, bindings: source.bindings}, false, error);
        if (!rules.length) return error.textContent = "Add a rule or use a grant template.";
        change(type, {...g, rules: directRules()}, false, error);
    }

    render();
    const submit = preset.offer ? "Add privilege" : draft.id ? "Save changes" : template ? "Create template" : "Create grant";
    show("editor", title, block("editor-panes", body, preview),
        foot(error, block("wrap", action("Cancel", close), action(submit, save, "primary", checkIcon))));
    if (preset.addRule) editRule(rules.length);
    else if (preset.template?.inputs.length) useTemplate(1);
    else if (template) name.focus({preventScroll: true});
}

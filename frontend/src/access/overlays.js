import van from "vanjs-core";
import {readSource, writeSource} from "./records.js";
import {editor} from "./editor.js";
import {byId, grantName, rulesOf, subjects} from "./model.js";
import {effective, inspect, permissionCounts, span} from "./views.js";
import "./style.css";

function trigger(label, open) {
    return {
        role: "button", tabindex: 0, "aria-label": label, "aria-haspopup": "dialog",
        style: "cursor: pointer",
        onclick: open,
        onkeydown(event) {
            if (event.target !== event.currentTarget || !["Enter", " "].includes(event.key)) return;
            event.preventDefault();
            open();
        },
    };
}

// Keep the existing chip and its inline revoke control. Only its explanation
// changes. The name in each row opens the whole grant or template.
function explain(element, label, open) {
    const attrs = trigger(label, open);
    element.classList.add("explain-trigger");
    for (const [key, value] of Object.entries(attrs)) {
        if (key.startsWith("on")) element[key] = value;
        else element.setAttribute(key, value);
    }
    return element;
}

export function accessOverlays(read, publish) {
    const dialog = van.tags.dialog({class: "access-ui", "aria-labelledby": "access-title"});
    dialog.onclose = () => { if (!dialog.open) dialog.remove(); };
    const close = () => dialog.close();
    const show = (layout, ...nodes) => {
        if (!dialog.isConnected) document.body.append(dialog);
        dialog.dataset.layout = layout;
        dialog.replaceChildren(...nodes);
        dialog.querySelector("h2").id = "access-title";
        if (!dialog.open) dialog.showModal();
        dialog.querySelector(".titlebar > button").focus({preventScroll: true});
    };
    const ctx = {get db() { return read(); }, grouped: van.state(false), show, close, edit: (...args) => editor(ctx, ...args), change};

    async function change(type, row, remove = false, error) {
        const submit = error?.parentElement.querySelector(".primary");
        if (submit) submit.disabled = true;
        try {
            await publish(type, row, remove);
            close();
        } catch (e) {
            if (!error) throw e;
            error.textContent = e.message;
        } finally {
            if (submit) submit.disabled = false;
        }
    }

    const grant = row => byId(ctx.db.grants, row.id);
    const template = row => byId(ctx.db.templates, row.id);
    return {
        offer(add) {
            editor({...ctx, change(_, row) {
                add(writeSource(row, ctx.db.templates));
                close();
            }}, "grants", null, {offer: true});
        },
        describeOffer(source) {
            const g = readSource(source);
            return {template: !!g.template, label: g.template ? byId(ctx.db.templates, g.template).name : "Direct grant",
                detail: permissionCounts(ctx.db, rulesOf(ctx.db, g)).textContent};
        },
        inputs: row => template(row).inputs,
        describe(row) {
            const g = grant(row);
            return {template: !!g.template, label: g.template ? byId(ctx.db.templates, g.template).name : ""};
        },
        counts: row => permissionCounts(ctx.db, rulesOf(ctx.db, grant(row))),
        summary(type, record) {
            const isTemplate = type === "templates";
            const row = isTemplate ? template(record) : grant(record);
            const rules = isTemplate ? row.rules : rulesOf(ctx.db, row);
            const source = !isTemplate && row.template ? span({class: "access-chip-label"}, byId(ctx.db.templates, row.template).name) : "";
            const chip = span({class: "access-chip self-start " + (isTemplate || row.template ? "access-chip-role" : "access-chip-direct")}, source, permissionCounts(ctx.db, rules));
            return explain(chip, "Explain " + grantName(ctx.db, row) + " · " + chip.textContent, () => inspect(ctx, type, row));
        },
        userTrigger: user => trigger("Explain access for " + user.name, () => effective(ctx, "users", user)),
        accountTrigger: a => trigger("Explain access for " + a.name, () => effective(ctx, "accounts", a)),
        grant: (el, g) => explain(el, "Explain " + (g.name || "grant " + g.id), () => inspect(ctx, "grants", grant(g))),
        template: (el, t) => explain(el, "Explain grant template " + t.name, () => inspect(ctx, "templates", template(t))),
        editTemplate: (t, preset) => ctx.edit("templates", t && template(t), preset),
        editGrant({record, user, serviceAccount}) {
            ctx.edit("grants", record && grant(record), {person: user || serviceAccount, type: user ? "users" : "accounts"});
        },
        remove: (type, row) => change(type, row, true),
        removeUser: (row, remaining) => change("grants", {...grant(row), subject: subjects("users", ...remaining)}, !remaining.length),
        setDisabled: (row, disabled) => change("grants", {...grant(row), disabled}),
    };
}

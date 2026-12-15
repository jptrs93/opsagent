// The dialog that gives a grant its grant template. It follows the rule
// dialog: choose the template, then answer each input of the template, one
// question per step. A template with no input is one step.
import van from "vanjs-core";
import {checkIcon, searchIcon} from "../lib/icons.js";
import {byId, target, scopeNames} from "./model.js";
import {pickItems} from "./picker.js";
import {question} from "./ruleEditor.js";
import {action, badge, block, button, foot, h3, input, label, permissionCounts, small, span, stepper,
    titleBar} from "./views.js";

export function templateDialog(ctx, {current, start = 0, apply, onClose}) {
    const db = ctx.db;
    let chosen = current ? byId(db.templates, current.template) : null;
    let bindings = structuredClone(current?.bindings ?? {});
    let step = start;
    const memos = {};

    const dialog = van.tags.dialog({class: "access-ui", "data-layout": "rule",
        "aria-labelledby": "template-title", onclose() { dialog.remove(); onClose(); }});
    const close = () => dialog.close();
    const body = block("builder-body app-scroll");
    const error = block("error");
    error.setAttribute("role", "alert");
    const title = titleBar("Use a grant template", "", close);
    title.querySelector("h2").id = "template-title";
    const controls = foot();
    const progress = block("steps");
    const results = block("perm-results app-scroll");
    const query = input({type: "search", class: "perm-query", placeholder: "Search grant templates",
        "aria-label": "Search grant templates", autocomplete: "off", spellcheck: false});
    dialog.append(title, body, controls);
    document.body.append(dialog);

    const found = () => db.templates.filter(t => t.name.includes(query.value.trim().toLowerCase()));

    function choose(t) {
        if (chosen !== t) bindings = Object.fromEntries(t.inputs.map(a => [a.id, []]));
        chosen = t;
        render();
    }

    function list() {
        const templates = found();
        results.replaceChildren(templates.length ? block("verb-list", templates.map(t => button({type: "button",
            class: "verb template-choice", "aria-pressed": chosen === t, onclick: () => choose(t)},
            span(van.tags.code(t.name), t.builtin ? badge("built in", "access-badge access-badge-quiet") : ""),
            small(permissionCounts(db, t.rules)),
            t.inputs.length ? small("Asks for " + t.inputs.map(a => "$" + a.name).join(", ")) : small("Nothing to choose"))))
            : block("perm-empty", "No grant template matches “" + query.value + "”."));
    }

    query.oninput = list;
    query.onkeydown = e => {
        if (e.key !== "Enter" || !found().length) return;
        e.preventDefault();
        choose(found()[0]);
    };

    function bindStep(a) {
        const offered = db[a.field];
        return [
            block("perm-flow", span({class: "perm-badge"}, van.tags.code(chosen.name),
                chosen.inputs.slice(0, step - 1).flatMap(earlier => bindings[earlier.id].map(id =>
                    span({class: "perm-chip" + (earlier.field === "spaces" ? "" : " target")}, target(db, earlier.field, id).name))),
                small(permissionCounts(db, chosen.rules)))),
            block("line", h3({class: "question"}, question(a.field)), small("$" + a.name)),
            offered.length || bindings[a.id].length ? pickItems({db, key: a.field, selected: bindings[a.id], rows: offered,
                update: ids => { bindings[a.id] = ids; render(); }, memo: memos[chosen.id + "." + a.id] ??= {}})
                : small("No " + scopeNames[a.field].toLowerCase() + " available."),
        ];
    }

    function advance() {
        const a = step && chosen.inputs[step - 1];
        error.textContent = !chosen ? "Choose a grant template."
            : a && !bindings[a.id].length ? "Select at least one " + scopeNames[a.field].toLowerCase().replace(/s$/, "") + "." : "";
        if (error.textContent) return;
        if (step < chosen.inputs.length) {
            step++;
            return render(true);
        }
        apply({template: chosen.id, bindings});
        close();
    }

    function render(reset = false) {
        const prev = body.scrollTop;
        const controlsInStep = () => body.querySelectorAll("input,button:enabled");
        const focus = [...controlsInStep()].indexOf(document.activeElement);
        error.textContent = "";
        const names = ["Template", ...(chosen ? chosen.inputs.map(a => scopeNames[a.field]) : ["Scope"])];
        progress.replaceChildren(...stepper(names, step, i => { step = i; render(true); }));
        progress.hidden = names.length < 2;
        if (!step) list();
        body.replaceChildren(progress, ...(step ? bindStep(chosen.inputs[step - 1]) : [
            h3({class: "question"}, "Which grant template?"),
            label({class: "perm-search"}, searchIcon(), query),
            results,
        ]));
        const last = chosen && step >= chosen.inputs.length;
        controls.replaceChildren(error, block("wrap", action("Cancel", close),
            step ? action("Back", () => { step--; render(true); }) : "",
            last ? action("Use template", advance, "primary", checkIcon) : action("Continue", advance, "primary")));
        if (reset) (step ? body.querySelector(".pick input") : query)?.focus({preventScroll: true});
        else if (focus >= 0) controlsInStep()[focus]?.focus({preventScroll: true});
        body.scrollTop = reset ? 0 : prev;
    }

    render();
    dialog.showModal();
    if (!step) query.focus();
}

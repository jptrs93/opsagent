import {closeIcon, searchIcon} from "../lib/icons.js";
import {target} from "./model.js";
import {block, button, input, label, small, span} from "./views.js";

const FEW = 8;
const SHOWN = 30;
const CHIPS = 8;
const nouns = {users: "users", accounts: "service accounts", spaces: "spaces", deployments: "deployments"};

function includeSelected(db, key, rows, selected) {
    const hidden = selected.filter(id => !rows.some(item => item.id === id));
    return hidden.length ? [...rows, ...hidden.map(id => target(db, key, id))] : rows;
}

// Keep the search and the list mounted while selections change. The grant
// editor only needs to redraw its preview when the recipient type changes.
export function pickRecipients(db, subject) {
    const exclude = subject.type === "everyone";
    const key = exclude ? "users" : subject.type;
    const rows = includeSelected(db, key, db[key], subject.ids);
    const selected = new Set(subject.ids);
    const count = small({"aria-live": "polite"});
    const search = "Search " + nouns[key];
    const query = input({type: "search", class: "perm-query", placeholder: search, "aria-label": search,
        autocomplete: "off", spellcheck: false});
    const list = block("recipient-list app-scroll");

    function updateCount() {
        count.textContent = selected.size + (exclude ? " excluded" : " selected");
    }

    function toggle(id) {
        if (selected.has(id)) selected.delete(id);
        else selected.add(id);
        subject.ids = [...selected];
        updateCount();
    }

    function draw() {
        const words = query.value.toLowerCase().split(/\s+/).filter(Boolean);
        const matches = rows.filter(item => words.every(word => item.name.toLowerCase().includes(word)));
        list.replaceChildren(...matches.map(item => label({class: "recipient"},
            input({type: "checkbox", checked: selected.has(item.id), onchange: () => toggle(item.id)}),
            span(item.name))));
        if (!matches.length) list.append(small(rows.length ? "No matching " + nouns[key] + "." : "No " + nouns[key] + " available."));
        list.scrollTop = 0;
    }

    query.oninput = draw;
    query.onkeydown = e => {
        if (e.key === "Enter" && query.value) {
            e.preventDefault();
            list.querySelector("input")?.click();
        }
    };
    updateCount();
    draw();
    return block("recipient-picker" + (exclude ? " exclude" : ""),
        exclude ? small("Includes future users. Select anyone to exclude below.") : "",
        label({class: "perm-search"}, searchIcon(), query, count), list);
}

// Scope pickers redraw with their rule or template. The memo preserves
// search and focus when a selection changes.
export function pickItems({db, key, selected, update, rows = db[key], memo = {}}) {
    rows = includeSelected(db, key, rows, selected);
    const chosen = id => selected.includes(id);
    function toggle(id, focus) {
        memo.focus = focus;
        update(chosen(id) ? selected.filter(other => other !== id) : [...selected, id]);
    }
    const tile = item => label({class: "pick"},
        input({type: "checkbox", "data-pick": item.id, checked: chosen(item.id), onchange: () => toggle(item.id, item.id)}),
        span(item.name), key === "deployments" && !item.hidden ? small(target(db, "spaces", item.space).name) : "");
    // After the caller has redrawn and restored its own focus.
    const refocus = root => queueMicrotask(() => {
        const focus = memo.focus;
        memo.focus = null;
        if (focus === undefined || focus === null) return;
        const target = focus === "query" ? root.querySelector(".perm-query") : root.querySelector(`[data-pick="${focus}"]`);
        (target ?? root.querySelector(".perm-query"))?.focus({preventScroll: true});
    });
    if (rows.length <= FEW) {
        const root = block("pick-items", rows.map(tile));
        refocus(root);
        return root;
    }

    const list = block("pick-items");
    const query = input({type: "search", class: "perm-query", value: memo.query ?? "", autocomplete: "off",
        spellcheck: false, placeholder: "Search " + rows.length + " " + nouns[key], "aria-label": "Search " + nouns[key]});
    const text = item => (item.name + (key === "deployments" && !item.hidden ? " " + target(db, "spaces", item.space).name : "")).toLowerCase();
    function matches() {
        const words = query.value.toLowerCase().split(/\s+/).filter(Boolean);
        return rows.filter(item => words.every(word => text(item).includes(word)));
    }
    function draw() {
        const found = matches();
        list.replaceChildren(...found.slice(0, SHOWN).map(tile));
        if (found.length > SHOWN) list.append(small({class: "pick-more"}, (found.length - SHOWN) + " more. Type to narrow."));
        if (!found.length) list.append(small({class: "pick-more"}, "No match."));
    }
    query.oninput = () => { memo.query = query.value; draw(); };
    query.onkeydown = e => {
        const [first] = matches();
        if (e.key === "Enter" && query.value && first) {
            e.preventDefault();
            memo.query = "";
            toggle(first.id, "query");
        } else if (e.key === "Backspace" && !query.value && selected.length) {
            toggle(selected.at(-1), "query");
        }
    };
    const picked = selected.map(id => rows.find(item => item.id === id)).filter(Boolean);
    const root = block("pick-many",
        label({class: "perm-search"}, searchIcon(), picked.slice(0, CHIPS).map(item => span({class: "perm-pick"}, item.name,
            button({type: "button", "aria-label": "Remove " + item.name, onclick: () => toggle(item.id, "query")}, closeIcon()))),
            picked.length > CHIPS ? small("+" + (picked.length - CHIPS) + " more") : "", query),
        list);
    draw();
    refocus(root);
    return root;
}

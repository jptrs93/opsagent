import van from "vanjs-core";
import {valueOverlay} from "../components/valueOverlay.js";
import {SOURCE, SECRET, written} from "../state/tree.js";
import {create, createSecret, remove, update, write} from "../state/write.js";
import {SOURCE_CREDENTIAL} from "../lib/valueExplorer.js";
import {sourcesS, spacesS, secretRefsS, sourceCredentialRefsS} from "../state/deployments.js";
import {hex, readHex, sourceOrigin} from "../lib/sources.js";

const {button, div, form, h2, input, label, option, p, select, span, textarea} = van.tags;
const field = (title, control) => label({class: "grid gap-1 text-xs"}, title, control);
const spaces = () => spacesS.val.filter(space => !space.deleted && space.id);
const ownerName = id => id ? spaces().find(s => s.id === id)?.name || "Space " + id : "Cluster";

function editor(source, close) {
    const owner = van.state(Number(source?.spaceId || 0));
    const allowed = new Set(source?.availableTo || []);
    const name = input({"data-testid": "source-name", class: "editor-input", required: true, value: source?.name || ""});
    const repository = van.state(Boolean(source?.origin.value.sourceRepository));
    const origin = input({"data-testid": "source-origin", class: "editor-input", required: true, disabled: !!source, value: source ? sourceOrigin(source) : ""});
    const signingKeys = source?.verification.value.signedInput?.signingKeys;
    const signed = van.state(!!signingKeys);
    const keys = textarea({class: "editor-input font-mono", rows: 3, value: (signingKeys || []).map(hex).join("\n")});
    const credential = van.state(source?.credential);
    const busy = van.state(false);
    const error = van.state("");

    async function submit(event) {
        event.preventDefault();
        if (busy.val) return;
        busy.val = true;
        error.val = "";
        try {
            const signingKeys = signed.val ? keys.value.trim().split(/\s+/).map(key => readHex(key, 32)) : [];
            if (signingKeys.some(key => !key)) throw new Error("Enter each Ed25519 public key as 64 hexadecimal characters.");
            const next = {
                id: source?.id || 0,
                name: name.value.trim(),
                spaceId: owner.val || undefined,
                availableTo: owner.val ? [] : [...allowed],
                origin: {value: repository.val ? {sourceRepository: {repo: origin.value.trim()}} : {sourceImage: {image: origin.value.trim()}}},
                verification: {value: signed.val ? {signedInput: {signingKeys}} : {pinnedInput: {}}},
                credential: credential.val,
            };
            const mutation = source ? update(SOURCE, source.id, () => next, source) : create(SOURCE, next);
            if (mutation) await write(mutation);
            close();
        } catch (e) {
            error.val = e.message;
        } finally {
            busy.val = false;
        }
    }

    const credentials = () => {
        const choices = owner.val ? secretRefsS.val.filter(ref => ref.spaceId === owner.val) : sourceCredentialRefsS.val;
        const current = credential.val;
        const same = ref => current?.secretId === ref.stableId && current.version === ref.version;
        return select({class: "editor-input", onchange: event => {
            const ref = choices[Number(event.target.value)];
            credential.val = ref ? {secretId: ref.stableId, version: ref.version} : undefined;
        }}, option({value: -1}, "No credential"),
        current && !choices.some(same) ? option({selected: true, disabled: true}, "Secret " + current.secretId + " v" + current.version) : null,
        choices.map((ref, i) => option({value: i, selected: same(ref)}, ref.name + " v" + ref.version)));
    };

    const adding = van.state(false);
    const addCredential = () => adding.val ? valueOverlay({
        mode: "create",
        type: "secret",
        name: "source." + name.value.trim(),
        async onSave(value, key) {
            const saved = await createSecret({spaceId: owner.val, purpose: SOURCE_CREDENTIAL, key, value});
            const secret = written(saved, SECRET);
            credential.val = {secretId: secret.id, version: secret.meta.valueVersion};
        },
        onClose: () => { adding.val = false; },
    }) : "";

    const fields = form({"data-testid": "source-editor", class: "grid gap-3 max-w-xl p-4", onsubmit: submit},
        h2({class: "font-medium"}, source ? "Edit source" : "Add source"),
        field("Name", name),
        field("Owner", select({class: "editor-input", disabled: !!source, onchange: event => {
            owner.val = Number(event.target.value);
            credential.val = undefined;
        }}, option({value: 0}, "Cluster"), spaces().map(s => option({value: s.id, selected: owner.val === s.id}, s.name)))),
        () => owner.val ? "" : div({class: "grid gap-1 text-xs"}, "Available in",
            spaces().map(s => label({class: "flex gap-2 items-center"}, input({
                "data-testid": "source-available-to-" + s.id, type: "checkbox", checked: allowed.has(s.id),
                onchange: event => event.target.checked ? allowed.add(s.id) : allowed.delete(s.id),
            }), s.name))),
        field("Kind", select({"data-testid": "source-kind", class: "editor-input", disabled: !!source, onchange: event => {
            repository.val = event.target.value === "repository";
        }}, option({value: "image"}, "Container image"), option({value: "repository", selected: repository.val}, "GitHub repository"))),
        field(() => repository.val ? "Repository" : "Image without tag", origin),
        field("Verification", select({class: "editor-input", onchange: event => { signed.val = event.target.value === "signed"; }},
            option({value: "pinned"}, "Pinned input"), option({value: "signed", selected: signed.val}, "Signed input"))),
        () => signed.val ? field("Ed25519 public keys, one per line", keys) : "",
        field("Fetch credential", credentials),
        button({class: "toolbar-button", type: "button", onclick: () => { adding.val = true; }}, "Create secret"),
        p({class: "text-xs text-gray-500"}, "Deployments keep their pinned verification rules. Availability and credentials apply to every new fetch."),
        p({class: "text-xs text-red-500", role: "alert"}, error),
        div({class: "flex gap-2"},
            button({class: "toolbar-button", type: "submit", disabled: busy}, "Save source"),
            button({class: "toolbar-button", type: "button", disabled: busy, onclick: close}, "Cancel")));
    return div(fields, addCredential);
}

export function sourcesPage() {
    const selected = van.state(null);
    const error = van.state("");
    const close = () => { selected.val = null; };
    async function discard(source) {
        if (!confirm("Delete source " + source.name + "?")) return;
        error.val = "";
        try {
            await write(remove(SOURCE, source.id, source));
        } catch (e) {
            error.val = e.message;
        }
    }
    const row = source => div({"data-testid": "source-row-" + source.name, class: "flex items-center gap-3 py-2 text-xs"},
        div({class: "min-w-0 flex-1"}, div({class: "font-medium"}, source.name, " · #" + source.id + " · v" + source.version),
            div({class: "truncate text-gray-500"}, sourceOrigin(source))),
        span(ownerName(source.spaceId)), span(source.verification.value.signedInput ? "Signed" : "Pinned"),
        button({class: "toolbar-button", onclick: () => { selected.val = editor(source, close); }}, "Edit"),
        button({class: "toolbar-button", onclick: () => discard(source)}, "Delete"));

    return div({class: "app-scroll flex-1 min-h-0 overflow-auto"},
        () => selected.val || div(
            div({class: "page-toolbar cluster-toolbar gap-3"},
                p({class: "min-w-0 flex-1 text-xs text-gray-500"}, "Each source defines one repository or image and its input verification rules."),
                button({class: "toolbar-button", onclick: () => { selected.val = editor(null, close); }}, "Add source")),
            p({class: "text-xs text-red-500", role: "alert"}, error),
            div({class: "p-4"}, () => div(sourcesS.val.map(row)))));
}

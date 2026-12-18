// The Ingress tab of the Network page: the hostnames the cluster publishes,
// each an entity of its own that names the deployment it serves. The Network
// page opens the editor of an ingress as a tab of its own.
import van from "vanjs-core";
import {linter} from "@codemirror/lint";
import {assetCodeEditor} from "../components/assetCodeEditor.js";
import {denseTable, emptyRow, rowAction, rowActions, sectionButton, sectionHead, tdCell, thCell} from "../components/accessTable.js";
import {loadEditorMode, saveEditorMode} from "../components/deploymentEditorWidget.js";
import {itemPath} from "../components/deploymentHcl.js";
import {deploymentHclTheme} from "../components/deploymentHclTheme.js";
import {certificateStatus, routesText} from "../components/ingress.js";
import {spaceDot} from "../components/spacesFilter.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {checkIngress, evaluateIngress, ingressInstance, newIngressCode, newIngressInstance, printIngress} from "../dsl/ingress.js";
import {deploymentHcl} from "../hcl/index.js";
import {plusIcon} from "../lib/icons.js";
import {deploymentDeleted} from "../lib/deployment.js";
import {addressText, targetId} from "../lib/ingress.js";
import {formInstance, ingressForm} from "../lib/ingressForm.js";
import {deploymentsS, ingressesS, machinesS, secretRefsS, spacesS, vaultDirectoriesS} from "../state/deployments.js";
import {INGRESS} from "../state/tree.js";
import {create, remove, update, write} from "../state/write.js";

const {button, div, h2, input, label, option, p, select, span} = van.tags;

const withTestId = (el, testId) => { el.setAttribute("data-testid", testId); return el; };
const GLOBAL_SPACE = 1;

// What the code of an ingress names by name: the spaces, the nodes, the
// deployments and the versions of the secrets.
export function ingressCatalog() {
    const directories = {vaultDirectories: vaultDirectoriesS.val};
    return {
        spaces: spacesS.val,
        nodes: machinesS.val.filter(node => !node.evicted),
        deployments: deploymentsS.val.map(row => row.config).filter(config => !deploymentDeleted(config)).map(config => ({
            id: config.deployment.id,
            spaceId: config.deployment.spaceId,
            name: config.deployment.name,
            hostNetwork: config.deployment.spec.networking.mode !== 1,
        })),
        secrets: secretRefsS.val.map(ref => ({id: ref.stableId, spaceId: ref.spaceId, path: itemPath(directories, "secret", ref), version: ref.version})),
    };
}

const spaceName = id => spacesS.val.find(space => Number(space.id) === Number(id))?.name || `space ${id}`;
const deploymentOf = (catalog, id) => catalog.deployments.find(item => Number(item.id) === Number(id));

function listenText(ingress) {
    const names = [...new Set(ingress.listen.map(listen => listen.node?.value.specific?.nodeId).filter(Boolean))]
        .map(id => machinesS.val.find(node => Number(node.id) === Number(id))?.name || `node ${id}`);
    const addresses = addressText(ingress.listen) || "all addresses";
    return names.length ? `${names.join(", ")} · ${addresses}` : addresses;
}

const TONES = {ok: "text-green-400", attention: "text-amber-300", muted: "text-gray-400"};

export function ingressesPanel({onEdit, onDeleted}) {
    const deleteTarget = van.state(null);
    const deleteError = van.state(null);
    const deleteSaving = van.state(false);

    const row = (ingress, catalog) => {
        const deployment = deploymentOf(catalog, targetId(ingress));
        const certificate = certificateStatus(ingress);
        return van.tags.tr(
            {class: "access-tr", "data-testid": `ingress-row-${ingress.hostname}`},
            tdCell("whitespace-nowrap text-gray-200", ingress.hostname),
            tdCell("whitespace-nowrap text-gray-400", deployment
                ? span({class: "inline-flex items-center gap-1.5"}, spaceDot(deployment.spaceId), spaceName(deployment.spaceId))
                : "—"),
            tdCell("whitespace-nowrap text-gray-300", span({"data-testid": `ingress-deployment-${ingress.hostname}`}, deployment?.name || `deployment ${targetId(ingress)}`)),
            tdCell("text-gray-400", span({"data-testid": `ingress-routes-${ingress.hostname}`}, routesText(ingress))),
            tdCell("text-gray-400", listenText(ingress)),
            tdCell(TONES[certificate.tone] || TONES.muted, span({"data-testid": `ingress-certificate-${ingress.hostname}`}, certificate.text || "—")),
            tdCell("w-px", rowActions(
                rowAction({label: "Edit", name: `Edit the ingress ${ingress.hostname}`, testid: `ingress-edit-${ingress.hostname}`, onclick: () => onEdit(ingress)}),
                rowAction({
                    label: "Delete", name: `Delete the ingress ${ingress.hostname}`, tone: "access-action-danger", testid: `ingress-delete-${ingress.hostname}`,
                    onclick: () => { deleteError.val = null; deleteTarget.val = ingress; },
                }))),
        );
    };

    const confirmDelete = async () => {
        const target = deleteTarget.val;
        if (!target || deleteSaving.val) return;
        deleteSaving.val = true;
        deleteError.val = null;
        try {
            await write(remove(INGRESS, target.id, {blockSeq: target.blockSeq}));
            deleteTarget.val = null;
            onDeleted(target.id);
        } catch (e) {
            deleteError.val = e.message;
        } finally {
            deleteSaving.val = false;
        }
    };

    const deleteOverlay = () => {
        const target = deleteTarget.val;
        if (!target) return "";
        return div({class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div({class: "card w-full max-w-md flex flex-col gap-4 shadow-2xl", role: "dialog", "aria-label": "Delete ingress", "data-testid": "ingress-delete-dialog"},
                h2({class: "text-base font-semibold"}, "Confirm delete"),
                p({class: "text-sm text-gray-300"}, `Delete the ingress ${target.hostname}? The cluster stops publishing the hostname. The deployment is not changed.`),
                () => deleteError.val ? p({class: "break-words text-sm text-red-400"}, deleteError.val) : "",
                div({class: "flex justify-end gap-2"},
                    button({type: "button", class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 cursor-pointer",
                        onclick: () => { deleteTarget.val = null; }}, "Cancel"),
                    withTestId(spinnerButton("Delete", confirmDelete, "text-xs bg-red-600 text-white hover:bg-red-500", "button", () => deleteSaving.val,
                        {base: "rounded-md px-3 py-1 font-medium"}), "ingress-delete-confirm"))));
    };

    return div({class: "flex h-full min-h-0 flex-col", "data-testid": "ingress-panel"},
        sectionHead("Ingress",
            "Each ingress publishes one hostname and names the deployment that serves it, by HTTPS paths or as a TLS passthrough. An ingress is written on its own: a change makes no version of the deployment.",
            "",
            sectionButton("Publish hostname", () => onEdit(null), "ingress-add", plusIcon({class: "w-3.5 h-3.5"}))),
        () => {
            const catalog = ingressCatalog();
            const list = ingressesS.val;
            return div({class: "app-scroll flex-1 min-h-0 overflow-y-auto", "data-testid": "ingress-list"},
                denseTable(
                    [thCell("Hostname"), thCell("Space"), thCell("Deployment"), thCell("Routes"), thCell("Listens on"), thCell("Certificate"), thCell("", "w-px")],
                    list.length ? list.map(ingress => row(ingress, catalog)) : [emptyRow(7, "No hostname is published")]));
        },
        deleteOverlay);
}

const BACKENDS = [["Http1", "HTTP/1"], ["H2c", "h2c"]];

// The form of an ingress. read gives the fields as they stand, and onInput
// is called when a field changes.
function ingressFormPane({instance, previous, catalog, onInput}) {
    const form = ingressForm(instance);
    const control = "text-input w-full min-w-0";
    const field = (title, element, hint) => {
        element.setAttribute("aria-label", title);
        return label({class: "flex flex-col gap-1 text-xs text-gray-400"}, span(title), element, hint ? span({class: "text-[11px] text-gray-500"}, hint) : "");
    };
    const choices = (values, initial, onchange) => select({class: control, onchange: (event) => { onchange?.(event); onInput(); }},
        ...values.map(([value, text]) => option({value, selected: String(initial) === String(value)}, text)));
    const text = (value, placeholder = "", extra = {}) => input({class: control, value, placeholder, oninput: onInput, ...extra});
    const number = (value, placeholder = "") => text(value, placeholder, {type: "number", min: 1});

    const before = previous && deploymentOf(catalog, ingressForm(previous).deploymentId);
    const targets = catalog.deployments.filter(item => !item.hostNetwork && (!before || Number(item.spaceId) === Number(before.spaceId)));
    if (form.deploymentId && !targets.some(item => Number(item.id) === form.deploymentId)) {
        const held = deploymentOf(catalog, form.deploymentId);
        targets.push({id: form.deploymentId, spaceId: held?.spaceId, name: held?.name || `deployment ${form.deploymentId}`});
    }
    const deploymentId = van.state(form.deploymentId);
    const hostname = text(form.hostname, "api.example.org", {disabled: Boolean(previous)});
    const deployment = choices([
        ...(form.deploymentId ? [] : [["0", "Choose a deployment"]]),
        ...targets.map(item => [item.id, `${spaceName(item.spaceId)} / ${item.name}`]),
    ], form.deploymentId, (event) => { deploymentId.val = Number(event.target.value); });
    const addresses = text(form.addresses, "All addresses");
    const kind = van.state(form.kind);
    const protocol = choices([["https", "HTTPS"], ["tls", "TLS passthrough"]], form.kind, (event) => { kind.val = event.target.value; });

    // A certificate is a secret of the space of the deployment or of the
    // global space, so the choice follows the deployment.
    let certificateValue = form.certificate;
    const certificate = () => {
        const space = deploymentOf(catalog, deploymentId.val)?.spaceId;
        const sources = [["http", "Automatic · HTTP-01"], ["alpn", "Automatic · TLS-ALPN-01"]];
        for (const ref of secretRefsS.rawVal) {
            if (Number(ref.spaceId) === Number(space) || Number(ref.spaceId) === GLOBAL_SPACE) {
                sources.push([`${ref.stableId}/${ref.version}`, `${ref.name} (#${ref.stableId}) · v${ref.version}`]);
            }
        }
        if (!sources.some(([value]) => value === certificateValue)) {
            if (certificateValue === form.certificate) sources.push([certificateValue, `Current pin · ${certificateValue}`]);
            else certificateValue = "http";
        }
        return field("Certificate", choices(sources, certificateValue, (event) => { certificateValue = event.target.value; }));
    };

    const port = number(form.port);
    const hostPort = number(form.hostPort, "443");
    const path = (route) => ({
        pathPrefix: text(route.pathPrefix),
        port: number(route.port),
        stripPrefix: input({type: "checkbox", checked: route.stripPrefix, onchange: onInput}),
        backendProtocol: choices(BACKENDS, route.backendProtocol),
        maxRequestBodyBytes: number(route.maxRequestBodyBytes, "Unlimited"),
        flushIntervalMs: number(route.flushIntervalMs, "Default"),
    });
    const blank = {pathPrefix: "/", port: "", stripPrefix: false, backendProtocol: "Http1", maxRequestBodyBytes: "", flushIntervalMs: ""};
    const paths = van.state(form.routes.map(path));
    const small = (title, onclick) => button({type: "button", class: "dep-btn text-xs px-3 py-1", onclick: () => { onclick(); onInput(); }}, title);
    const routes = () => div({class: "flex flex-col gap-3"}, ...paths.val.map(route =>
        div({class: "grid grid-cols-2 gap-x-3 gap-y-2 border-t border-gray-700 pt-3", "data-testid": "ingress-route"},
            field("Path prefix", route.pathPrefix), field("Container port", route.port), field("Backend", route.backendProtocol),
            label({class: "flex items-center gap-2 self-end pb-1.5 text-xs text-gray-400"}, route.stripPrefix, "Strip prefix"),
            field("Maximum body (bytes)", route.maxRequestBodyBytes), field("Flush interval (ms)", route.flushIntervalMs),
            paths.val.length > 1 ? div(small("Remove path", () => { paths.val = paths.val.filter(item => item !== route); })) : "")));

    const element = div({class: "app-scroll h-full min-h-0 overflow-auto px-4 py-4"},
        div({class: "flex max-w-2xl flex-col gap-3"},
            field("Hostname", hostname, previous ? "The hostname of an ingress does not change." : ""),
            field("Target deployment", deployment, before ? `An ingress stays in its space, ${spaceName(before.spaceId)}.` : "A deployment with virtual networking."),
            field("Listen addresses or prefixes, separated by commas", addresses, "Of the node of the deployment. Left empty, the hostname is answered on every address."),
            field("Protocol", protocol),
            () => kind.val === "tls"
                ? div({class: "grid grid-cols-2 gap-3"}, field("Host port", hostPort), field("Container port", port))
                : div({class: "flex flex-col gap-3"}, certificate, routes,
                    div(small("Add path", () => { paths.val = [...paths.val, path(blank)]; })))));

    const read = () => ({
        hostname: hostname.value,
        deploymentId: deploymentId.rawVal,
        addresses: addresses.value,
        kind: kind.rawVal,
        certificate: certificateValue,
        port: port.value,
        hostPort: hostPort.value,
        routes: paths.rawVal.map(route => ({
            pathPrefix: route.pathPrefix.value,
            port: route.port.value,
            stripPrefix: route.stripPrefix.checked,
            backendProtocol: route.backendProtocol.value,
            maxRequestBodyBytes: route.maxRequestBodyBytes.value,
            flushIntervalMs: route.flushIntervalMs.value,
        })),
    });
    return {element, read};
}

// ingressEditor is the page of one ingress, as code or as a form: the
// ingress of an edit, or none for a new one. dirty states whether it was
// changed, and onClose is called by Cancel and after a write.
export function ingressEditor({ingress, dirty, onClose}) {
    const opened = ingressCatalog();
    const previous = ingress ? ingressInstance(ingress) : null;
    const initialText = previous ? printIngress(previous, opened) : newIngressCode(opened);
    const text = van.state(initialText);
    const mode = van.state(loadEditorMode());
    const error = van.state(null);
    const saving = van.state(false);
    const revision = van.state(0);
    const formHost = div({class: "h-full min-h-0"});

    // The form is filled from an instance, and the code is printed from the
    // form. Each is made again only when the other has changed since.
    let base = previous || newIngressInstance(opened);
    let pane = null;
    let formKey = "";
    let filledFrom = initialText;
    const fill = (instance) => {
        base = instance;
        pane = ingressFormPane({instance, previous, catalog: ingressCatalog(), onInput: () => { revision.val++; }});
        formHost.replaceChildren(pane.element);
        formKey = JSON.stringify(pane.read());
    };
    fill(base);
    const initialFormKey = formKey;

    const evaluated = van.derive(() => evaluateIngress(text.val, ingressCatalog(), previous));
    const stated = van.derive(() => {
        revision.val;
        try {
            const instance = formInstance(pane.read(), base);
            return {instance, ...checkIngress(instance, ingressCatalog(), previous)};
        } catch (e) {
            return {instance: null, ingress: null, diagnostics: [{message: e.message}]};
        }
    });
    const current = () => mode.val === "code" ? evaluated.val : stated.val;
    const problem = () => current().diagnostics[0]?.message || "";
    van.derive(() => {
        revision.val;
        dirty.val = text.val !== initialText || JSON.stringify(pane.read()) !== initialFormKey;
    });

    const uiBlocked = () => mode.val === "code" && text.val !== filledFrom && !evaluated.val.instance;
    const selectMode = (next) => {
        if (next === mode.val) return;
        if (next === "ui") {
            if (uiBlocked()) return;
            if (text.val !== filledFrom) {
                fill(evaluated.val.instance);
                filledFrom = text.val;
                revision.val++;
            }
        } else {
            const key = JSON.stringify(pane.read());
            if (key !== formKey) {
                const instance = stated.val.instance;
                if (!instance) {
                    error.val = problem();
                    return;
                }
                base = instance;
                formKey = key;
                text.val = filledFrom = printIngress(instance, ingressCatalog());
            }
        }
        error.val = null;
        mode.val = next;
        saveEditorMode(next);
    };

    const save = async () => {
        const next = current().ingress;
        if (saving.val || !next) return;
        saving.val = true;
        error.val = null;
        try {
            const mutation = ingress
                ? update(INGRESS, ingress.id, () => ({...next, id: ingress.id, hostname: ingress.hostname}), {blockSeq: ingress.blockSeq})
                : create(INGRESS, {id: 0, ...next});
            if (mutation) await write(mutation);
            onClose();
        } catch (e) {
            error.val = e.message;
        } finally {
            saving.val = false;
        }
    };

    const codeLinter = linter((view) => evaluateIngress(view.state.doc.toString(), ingressCatalog(), previous).diagnostics.map((d) => ({
        from: Math.min(d.from, view.state.doc.length), to: Math.min(Math.max(d.to, d.from), view.state.doc.length), severity: d.severity || "error", message: d.message,
    })), {delay: 200});
    const modeButton = (title, key) => button({
        type: "button",
        role: "tab",
        "data-testid": `ingress-editor-mode-${key}`,
        "aria-selected": () => String(mode.val === key),
        disabled: () => key === "ui" && uiBlocked(),
        title: () => key === "ui" && uiBlocked() ? "The form opens once the code states an ingress." : "",
        class: "editor-mode-btn",
        onclick: () => selectMode(key),
    }, title);
    const saveButton = withTestId(spinnerButton(ingress ? "Save ingress" : "Publish", save, "editor-submit h-[30px] border text-xs", "button",
        () => saving.val || !current().ingress, {base: "rounded-md px-3 font-medium", disabledClass: "opacity-45 cursor-not-allowed"}), "ingress-save");

    return div(
        {class: "editor-root flex h-full w-full flex-col overflow-hidden", "data-testid": "ingress-editor"},
        div({class: "min-h-0 min-w-0 flex-1"},
            div({class: () => mode.val === "ui" ? "h-full min-h-0" : "hidden", "data-testid": "ingress-form"}, formHost),
            div({class: () => mode.val === "code" ? "h-full min-h-0" : "hidden", "data-testid": "ingress-code"},
                assetCodeEditor({value: text, disabled: saving, ariaLabel: "The code of the ingress", bare: true, wrap: true, fontSize: "12px", lineHeight: "1.65",
                    extensions: [deploymentHcl(), deploymentHclTheme, codeLinter]}))),
        () => error.val ? div({class: "editor-error"}, p({class: "break-words text-xs text-red-400", "data-testid": "ingress-error"}, error.val)) : "",
        div({class: "editor-footer flex shrink-0 items-center justify-between gap-4"},
            div({class: "editor-mode flex shrink-0", role: "tablist", "aria-label": "Ingress editor mode"}, modeButton("UI", "ui"), modeButton("Code", "code")),
            div({class: "flex min-w-0 flex-1 items-center justify-end gap-3"},
                p({class: "editor-attention min-w-0 truncate text-xs", "data-testid": "ingress-problem", title: problem}, problem),
                button({type: "button", class: "editor-cancel flex-none cursor-pointer", "data-testid": "ingress-cancel", onclick: onClose}, "Cancel"),
                saveButton)));
}

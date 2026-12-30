import van from "vanjs-core";
import {autocompletion, closeBrackets, closeBracketsKeymap, completionKeymap} from "@codemirror/autocomplete";
import {defaultKeymap, history, historyKeymap, indentWithTab} from "@codemirror/commands";
import {
    bracketMatching,
    foldGutter,
    foldKeymap,
    indentOnInput,
    syntaxTree,
} from "@codemirror/language";
import {lintGutter, linter} from "@codemirror/lint";
import {EditorState, Transaction} from "@codemirror/state";
import {
    Decoration,
    drawSelection,
    EditorView,
    highlightActiveLine,
    highlightActiveLineGutter,
    keymap,
    lineNumbers,
    ViewPlugin,
} from "@codemirror/view";
import {deploymentHcl} from "../hcl/index.js";
import {deploymentDeleted, deploymentOf, placementNodeId} from "../lib/deployment.js";
import {
    deploymentDocumentToHcl,
    deploymentHclCompletionOptions,
    itemPath,
    parseDeploymentHcl,
} from "./deploymentHcl.js";
import {imageReference, imageRepositoryFromReference} from "./deploymentSource.js";
import {deploymentHclTheme} from "./deploymentHclTheme.js";

const {button, div, span} = van.tags;

const GLOBAL_SPACE_ID = 1;

const schemaProperties = [
    "name", "space", "service_account", "node", "image", "repo", "flake", "target", "user", "command",
    "working_dir", "mounts", "memory_bytes", "cpu_millis", "cpu_limit_millis", "nvidia_gpus",
    "dev_shm_size_kb", "file_descriptor_limit", "strategy",
    "readiness_timeout_seconds", "version", "mode", "scheduling", "desired_running",
    "read_only", "executable", "hostname", "container_port", "host_port", "protocol", "allow", "deny",
    "path_prefix", "strip_prefix", "backend", "max_request_body_bytes", "flush_interval_ms", "cert",
    "address",
].map(label => ({label, type: "property"}));

const completionOptions = [...deploymentHclCompletionOptions, ...schemaProperties];

// Geometry only: how the editor fills its host. Colours, font size, and
// weights live in deploymentHclTheme so a caller-supplied theme can swap
// them without re-stating the layout.
export const editorLayoutTheme = EditorView.theme({
    "&": {
        height: "100%",
        minHeight: "0",
        display: "flex",
        flexDirection: "column",
        overflow: "hidden",
    },
    ".cm-content": {
        fontFamily: 'ui-monospace, "SFMono-Regular", Menlo, Monaco, Consolas, "Liberation Mono", monospace',
        lineHeight: "1.65",
        padding: "12px 0 48px",
    },
    ".cm-line": {padding: "0 10px"},
    ".cm-scroller": {
        flex: "1 1 auto",
        minHeight: "0",
        overflowX: "auto",
        overflowY: "auto",
        scrollbarGutter: "stable",
        scrollbarWidth: "thin",
    },
    ".cm-scroller::-webkit-scrollbar": {width: "8px", height: "8px"},
});

function stateValue(value) {
    let current = value;
    const seen = new Set();
    while (current && typeof current === "object" && !Array.isArray(current)
        && "val" in current && !seen.has(current)) {
        seen.add(current);
        current = current.val;
    }
    return current;
}

function catalogArrays(catalogs) {
    const source = stateValue(catalogs) || {};
    const list = name => {
        const value = stateValue(source[name]);
        return Array.isArray(value) ? value.filter(Boolean) : [];
    };
    return {
        spaces: list("spaces"),
        nodes: list("nodes"),
        assets: list("assets"),
        secretRefs: list("secretRefs"),
        plainValueRefs: list("plainValueRefs"),
        deployments: list("deployments"),
        vaultDirectories: list("vaultDirectories"),
        assetDirectories: list("assetDirectories"),
        serviceAccounts: list("serviceAccounts"),
    };
}

// Deployment catalog entries are DeploymentRecords, bare or wrapped as the
// status rows' {config} items.
function recordOf(item) {
    return item?.config || item;
}

function catalogName(item, namespace) {
    if (namespace === "asset") return item?.key;
    if (namespace === "deployment") return deploymentOf(recordOf(item))?.name;
    return item?.name;
}

function catalogID(item, namespace) {
    return namespace === "deployment" ? deploymentOf(recordOf(item))?.id : item?.id;
}

function catalogSpaceID(item, namespace) {
    return namespace === "deployment"
        ? deploymentOf(recordOf(item))?.spaceId
        : item?.spaceId;
}

function selectedSpaceID(text, refs) {
    const match = /\bspace\(\s*("(?:\\.|[^"\\])*")\s*\)/.exec(text);
    if (!match) return null;
    let name;
    try {
        name = JSON.parse(match[1]);
    } catch {
        return null;
    }
    return refs.spaces.find(item => !item?.deleted && item?.name === name)?.id ?? null;
}

function selectedNodeID(text, refs) {
    const match = /\bnode\s*=\s*node\(\s*("(?:\\.|[^"\\])*")\s*\)/.exec(text);
    if (!match) return null;
    let name;
    try {
        name = JSON.parse(match[1]);
    } catch {
        return null;
    }
    return refs.nodes.find(item => !item?.deleted && item?.name === name)?.id ?? null;
}

function catalogCompletionOptions(namespace, catalogs, text, insideQuotes, selectedSpaceOverride) {
    const refs = catalogArrays(catalogs);
    const type = namespace === "address" ? "deployment" : namespace;
    const collection = type === "space" ? refs.spaces
        : type === "node" ? refs.nodes
            : type === "service_account" || type === "cluster_service_account" ? refs.serviceAccounts
            : type === "asset" ? refs.assets
                : type === "secret" ? refs.secretRefs
                    : type === "plainValue" ? refs.plainValueRefs
                        : refs.deployments;
    if (selectedSpaceOverride === null) return [];
    const spaceID = selectedSpaceOverride !== undefined ? selectedSpaceOverride : selectedSpaceID(text, refs);
    const nodeID = type === "deployment" ? selectedNodeID(text, refs) : null;
    const options = new Map();

    for (const item of collection) {
        if (item?.deleted || deploymentDeleted(recordOf(item))) continue;
        const itemSpaceID = catalogSpaceID(item, type);
        if (type === "service_account" && !itemSpaceID) continue;
        if (type === "cluster_service_account" && itemSpaceID) continue;
        if ((type === "deployment" || type === "service_account") && spaceID !== null
            && itemSpaceID !== undefined && itemSpaceID !== null
            && Number(itemSpaceID) !== Number(spaceID)) continue;
        // Reference locality: only own-space and global secrets, plain values, and
        // assets are valid refs.
        if ((type === "secret" || type === "plainValue" || type === "asset") && spaceID !== null
            && itemSpaceID !== undefined && itemSpaceID !== null
            && Number(itemSpaceID) !== Number(spaceID)
            && Number(itemSpaceID) !== GLOBAL_SPACE_ID) continue;
        if (type === "deployment" && nodeID !== null
            && placementNodeId(recordOf(item)) !== Number(nodeID)) continue;
        const name = catalogName(item, type);
        if (!name) continue;
        const quoted = JSON.stringify(String(name));
        options.set(String(name), {
            label: String(name),
            apply: insideQuotes ? quoted.slice(1, -1) : quoted,
            type: "variable",
            detail: `ID ${catalogID(item, type) ?? "unknown"}`,
        });
    }

    return [...options.values()].sort((left, right) => left.label.localeCompare(right.label));
}

// referenceSpaceOptions lists the spaces a secret, plain value, or asset
// reference may name: the deployment's own space and the global space.
function referenceSpaceOptions(catalogs, text, insideQuotes) {
    const refs = catalogArrays(catalogs);
    const spaceID = selectedSpaceID(text, refs);
    return refs.spaces
        .filter(item => !item?.deleted && item?.name
            && (spaceID === null || Number(item.id) === Number(spaceID) || Number(item.id) === GLOBAL_SPACE_ID))
        .map(item => ({
            label: String(item.name),
            apply: insideQuotes ? String(item.name) : JSON.stringify(String(item.name)),
            type: "variable",
            detail: `ID ${item.id ?? "unknown"}`,
        }))
        .sort((left, right) => left.label.localeCompare(right.label));
}

function referenceSpaceID(refs, spaceName) {
    return refs.spaces.find(item => !item?.deleted && item?.name === spaceName)?.id ?? null;
}

// referencePathOptions lists the folder paths of every item of one kind in
// the named space, the second argument of a versioned reference.
function referencePathOptions(namespace, catalogs, spaceName, insideQuotes) {
    const refs = catalogArrays(catalogs);
    const spaceID = referenceSpaceID(refs, spaceName);
    if (spaceID === null) return [];
    const collection = namespace === "asset" ? refs.assets
        : namespace === "secret" ? refs.secretRefs : refs.plainValueRefs;
    const options = new Map();
    for (const item of collection) {
        if (item?.deleted || Number(item?.spaceId) !== Number(spaceID)) continue;
        const path = itemPath(refs, namespace, item);
        if (!path || options.has(path)) continue;
        options.set(path, {
            label: path,
            apply: insideQuotes ? path : JSON.stringify(path),
            type: "variable",
            detail: `ID ${(namespace === "asset" ? item?.id : item?.stableId ?? item?.id) ?? "unknown"}`,
        });
    }
    return [...options.values()].sort((left, right) => left.label.localeCompare(right.label));
}

function catalogVersionCompletionOptions(namespace, catalogs, spaceName, path) {
    const refs = catalogArrays(catalogs);
    const spaceID = referenceSpaceID(refs, spaceName);
    if (spaceID === null) return [];
    const collection = namespace === "asset" ? refs.assets
        : namespace === "secret" ? refs.secretRefs : refs.plainValueRefs;
    const versions = new Map();
    const addVersion = (version, id) => {
        if (version > 0) versions.set(version, {
            label: String(version),
            type: "constant",
            detail: `ID ${id ?? "unknown"}`,
        });
    };
    for (const item of collection) {
        if (item?.deleted || Number(item?.spaceId) !== Number(spaceID) || itemPath(refs, namespace, item) !== path) continue;
        if (namespace === "asset") {
            // Asset catalogs are view models whose pinnable versions live in
            // contentVersions, not at the root.
            for (const ref of item?.contentVersions || []) addVersion(Number(ref?.version || 0), item?.id);
        } else {
            addVersion(Number(item?.version || 0), catalogID(item, namespace));
        }
    }
    return [...versions.values()].sort((left, right) => Number(right.label) - Number(left.label));
}

// versionCompletions, when given, supplies the workload version options
// (loaded commits or tags) offered inside `version = "…"`: an array or a
// function returning one, each item {label, apply, detail?, info?}.
function schemaCompletion(catalogs, versionCompletions) {
    return context => {
        const prefixStart = Math.max(0, context.pos - 160);
        const prefix = context.state.sliceDoc(prefixStart, context.pos);
        // Versioned references: type("space", "folder/name"[, version]).
        const versionReference = /(secret|plain_value|asset)\(\s*"((?:\\.|[^"\\])*)"\s*,\s*"((?:\\.|[^"\\])*)"\s*,\s*([0-9]*)$/.exec(prefix);
        if (versionReference) {
            let spaceName;
            let path;
            try {
                spaceName = JSON.parse(`"${versionReference[2]}"`);
                path = JSON.parse(`"${versionReference[3]}"`);
            } catch {
                return null;
            }
            return {
                from: context.pos - versionReference[4].length,
                options: catalogVersionCompletionOptions(versionReference[1], catalogs, spaceName, path),
                validFor: /^[0-9]*$/,
            };
        }

        const pathReference = /(secret|plain_value|asset)\(\s*"((?:\\.|[^"\\])*)"\s*,\s*(?:"([^"\n]*)|([A-Za-z0-9_./-]*))$/.exec(prefix);
        if (pathReference) {
            let spaceName;
            try {
                spaceName = JSON.parse(`"${pathReference[2]}"`);
            } catch {
                return null;
            }
            const partial = pathReference[3] ?? pathReference[4] ?? "";
            const insideQuotes = pathReference[3] !== undefined;
            return {
                from: context.pos - partial.length,
                options: referencePathOptions(pathReference[1], catalogs, spaceName, insideQuotes),
                validFor: insideQuotes ? /^[^"\n]*$/ : /^[A-Za-z0-9_./-]*$/,
            };
        }

        const referenceSpace = /(secret|plain_value|asset)\(\s*(?:"([^"\n]*)|([A-Za-z0-9_.-]*))$/.exec(prefix);
        if (referenceSpace) {
            const partial = referenceSpace[2] ?? referenceSpace[3] ?? "";
            const insideQuotes = referenceSpace[2] !== undefined;
            return {
                from: context.pos - partial.length,
                options: referenceSpaceOptions(catalogs, context.state.doc.toString(), insideQuotes),
                validFor: insideQuotes ? /^[^"\n]*$/ : /^[A-Za-z0-9_.-]*$/,
            };
        }

        // The image tag after `image = "repository:` completes from the
        // same loaded versions as the Nix commit string.
        const imageTag = /(?:^|\n)\s*image\s*=\s*"([^"\n]*)$/.exec(prefix);
        const imageTagTyped = imageTag && imageTag[1].length > imageRepositoryFromReference(imageTag[1]).length
            ? [imageTag[1].slice(imageRepositoryFromReference(imageTag[1]).length + 1)]
            : null;
        const workloadVersion = imageTagTyped || /(?:^|\n)\s*version\s*=\s*"([^"\n]*)$/.exec(prefix);
        if (workloadVersion && versionCompletions) {
            const items = typeof versionCompletions === "function" ? versionCompletions() : versionCompletions;
            // Match the typed text against the full version and the label
            // ourselves: CodeMirror's fuzzy filter would drop every option
            // once a full sha sits in the string, and a message word should
            // find its commit even though the label starts with the sha.
            const typed = workloadVersion[1].toLowerCase();
            const options = (items || [])
                .filter(item => !typed || `${item.apply ?? item.label} ${item.label}`.toLowerCase().includes(typed))
                .map(item => ({
                    label: String(item.label),
                    apply: String(item.apply ?? item.label),
                    detail: item.detail,
                    info: item.info,
                    type: "constant",
                }));
            if (!options.length) return null;
            return {
                from: context.pos - workloadVersion[1].length,
                options,
                filter: false,
            };
        }

        const deploymentName = /(address|deployment)\(\s*"((?:\\.|[^"\\])*)"\s*,\s*(?:"([^"\n]*)|([A-Za-z0-9_.-]*))$/.exec(prefix);
        if (deploymentName) {
            const refs = catalogArrays(catalogs);
            let spaceName = deploymentName[2];
            try {
                spaceName = JSON.parse(`"${spaceName}"`);
            } catch {
                return null;
            }
            const spaceID = refs.spaces.find(item => !item?.deleted && item?.name === spaceName)?.id ?? null;
            const partial = deploymentName[3] ?? deploymentName[4] ?? "";
            const insideQuotes = deploymentName[3] !== undefined;
            return {
                from: context.pos - partial.length,
                options: catalogCompletionOptions("deployment", catalogs, context.state.doc.toString(), insideQuotes, spaceID),
                validFor: insideQuotes ? /^[^"\n]*$/ : /^[A-Za-z0-9_.-]*$/,
            };
        }

        const deploymentSpace = /(address|deployment)\(\s*(?:"([^"\n]*)|([A-Za-z0-9_.-]*))$/.exec(prefix);
        if (deploymentSpace) {
            const partial = deploymentSpace[2] ?? deploymentSpace[3] ?? "";
            const insideQuotes = deploymentSpace[2] !== undefined;
            return {
                from: context.pos - partial.length,
                options: catalogCompletionOptions("space", catalogs, context.state.doc.toString(), insideQuotes),
                validFor: insideQuotes ? /^[^"\n]*$/ : /^[A-Za-z0-9_.-]*$/,
            };
        }

        const reference = /(address|deployment|space|node|cluster_service_account|service_account)\(\s*(?:"([^"\n]*)|([A-Za-z0-9_.-]*))$/.exec(prefix);
        if (reference) {
            const partial = reference[2] ?? reference[3] ?? "";
            const insideQuotes = reference[2] !== undefined;
            return {
                from: context.pos - partial.length,
                options: catalogCompletionOptions(
                    reference[1],
                    catalogs,
                    context.state.doc.toString(),
                    insideQuotes,
                ),
                validFor: insideQuotes ? /^[^"\n]*$/ : /^[A-Za-z0-9_.-]*$/,
            };
        }

        const protocol = /port_forward\(\s*(?:"([^"\n]*)|([A-Za-z0-9_-]*))$/.exec(prefix);
        if (protocol) {
            const partial = protocol[1] ?? protocol[2] ?? "";
            const insideQuotes = protocol[1] !== undefined;
            return {
                from: context.pos - partial.length,
                options: ["tcp", "udp"].map(value => ({
                    label: value,
                    apply: insideQuotes ? value : JSON.stringify(value),
                    type: "enum",
                })),
                validFor: insideQuotes ? /^[^"\n]*$/ : /^[A-Za-z0-9_-]*$/,
            };
        }

        const enumValue = /(?:^|\n)\s*(mode|strategy)\s*=\s*(?:"([^"\n]*)|([A-Za-z0-9_-]*))$/.exec(prefix);
        if (enumValue) {
            const values = enumValue[1] === "mode" ? ["virtual", "host"] : ["recreate", "rollover"];
            const partial = enumValue[2] ?? enumValue[3] ?? "";
            const insideQuotes = enumValue[2] !== undefined;
            return {
                from: context.pos - partial.length,
                options: values.map(value => ({
                    label: value,
                    apply: insideQuotes ? value : JSON.stringify(value),
                    type: "enum",
                })),
                validFor: insideQuotes ? /^[^"\n]*$/ : /^[A-Za-z0-9_-]*$/,
            };
        }

        const booleanValue = /(?:^|\n)\s*desired_running\s*=\s*([A-Za-z]*)$/.exec(prefix);
        if (booleanValue) {
            return {
                from: context.pos - booleanValue[1].length,
                options: ["true", "false"].map(label => ({label, type: "constant"})),
                validFor: /^[A-Za-z]*$/,
            };
        }

        const word = context.matchBefore(/[A-Za-z_]\w*/);
        if (!context.explicit && (!word || word.from === word.to)) return null;
        return {
            from: word ? word.from : context.pos,
            options: completionOptions,
            validFor: /^[A-Za-z_]\w*$/,
        };
    };
}

function referenceDecorations(view) {
    const decorations = [];
    for (const range of view.visibleRanges) {
        const text = view.state.sliceDoc(range.from, range.to);
        const functionPattern = /\b(?:secret|plain_value|asset|address|deployment|space|node|mount|default_volume|host_path|port_forward)(?=\s*\()/g;
        const symbolPattern = /\b(?:secret|plain_value|asset|address|deployment|space|node)\(\s*("(?:\\.|[^"\\])*")/g;
        let match;
        while ((match = functionPattern.exec(text))) {
            const from = range.from + match.index;
            decorations.push(Decoration.mark({class: "cm-reference-function"}).range(from, from + match[0].length));
        }
        while ((match = symbolPattern.exec(text))) {
            const callFrom = range.from + match.index;
            const symbol = match[1];
            const symbolOffset = match[0].indexOf(symbol);
            decorations.push(Decoration.mark({class: "cm-reference-symbol"})
                .range(callFrom + symbolOffset, callFrom + symbolOffset + symbol.length));
        }
    }
    decorations.sort((left, right) => left.from - right.from || left.to - right.to);
    return Decoration.set(decorations, true);
}

const referenceHighlighting = ViewPlugin.fromClass(class {
    constructor(view) {
        this.decorations = referenceDecorations(view);
    }

    update(update) {
        if (update.docChanged || update.viewportChanged) {
            this.decorations = referenceDecorations(update.view);
        }
    }
}, {decorations: plugin => plugin.decorations});

export function syntaxDiagnostics(state) {
    const diagnostics = [];
    const seen = new Set();
    const cursor = syntaxTree(state).cursor();
    do {
        if (!cursor.type.isError) continue;
        const from = Math.max(0, Math.min(state.doc.length, cursor.from));
        const to = Math.max(from, Math.min(state.doc.length, cursor.to || from + 1));
        const snippet = state.doc.sliceString(from, Math.min(to, from + 24)).replace(/\s+/g, " ").trim();
        // The parser can emit several error nodes for one bad token; one row
        // per line and snippet is all the reader needs.
        const key = `${state.doc.lineAt(from).number}:${snippet}`;
        if (seen.has(key)) continue;
        seen.add(key);
        diagnostics.push({
            from,
            to,
            severity: "error",
            message: snippet ? `Syntax invalid near "${snippet}".` : "Syntax invalid: unexpected end of input.",
        });
    } while (cursor.next());
    return diagnostics;
}

export function deploymentCodeWidget(args) {
    const documentModel = args?.document;
    if (typeof documentModel?.read !== "function" || typeof documentModel?.replace !== "function") {
        throw new Error("deploymentCodeWidget requires document.read() and document.replace(next)");
    }

    const catalogs = args.catalogs || {};
    const constraints = args.constraints || {};
    // args.theme: optional CodeMirror extensions (colour theme + syntax
    // highlighting) replacing the default palette; layout is always applied.
    const themeExtensions = Array.isArray(args.theme) && args.theme.length
        ? args.theme
        : deploymentHclTheme;
    const serializerOptions = {pinVersions: Boolean(constraints.updateMode)};
    const diagnostics = van.state([]);
    const staleDraft = van.state(false);
    // draftInvalid mirrors invalidDraft for callers: true while the text holds
    // edits that have not reached the shared document.
    const draftInvalid = van.state(false);
    let currentText = deploymentDocumentToHcl(documentModel.read(), catalogs, serializerOptions);
    const host = div({
        class: "flex-1 min-h-0 min-w-0 overflow-hidden",
        "data-testid": "deployment-hcl-editor",
    });
    const element = div(
        {
            class: "editor-code flex h-full flex-1 min-h-0 min-w-0 flex-col overflow-hidden",
            "data-testid": "deployment-code-widget",
        },
        host,
        div(
            {class: "editor-code-bar shrink-0 text-[11px]"},
            div(
                {class: "flex min-h-8 items-center justify-end gap-3 px-3 py-1.5"},
                div(
                    {class: "flex shrink-0 items-center gap-3"},
                    span(
                        {class: () => diagnostics.val.length ? "editor-attention" : "text-gray-500"},
                        () => `${diagnostics.val.length} diagnostic${diagnostics.val.length === 1 ? "" : "s"}`,
                    ),
                    button({
                        type: "button",
                        class: () => staleDraft.val ? "text-blue-300 hover:text-blue-200 cursor-pointer" : "hidden",
                        onclick: () => setCanonicalDocument(),
                    }, "Reload UI state"),
                ),
            ),
            () => diagnostics.val.length
                ? div(
                    {class: "app-scroll max-h-28 overflow-y-auto px-3 pb-2"},
                    ...diagnostics.val.map(item => {
                        const line = currentText.slice(0, Math.max(0, item.from || 0)).split("\n").length;
                        const error = item.severity === "error";
                        return div(
                            {class: "editor-diag-row grid grid-cols-[auto_auto_minmax(0,1fr)] items-start gap-2 rounded-md px-2 py-1.5"},
                            span({class: error ? "mt-1 h-1.5 w-1.5 rounded-full bg-red-400" : "mt-1 h-1.5 w-1.5 rounded-full bg-amber-300"}),
                            span({class: "font-mono text-gray-500"}, `L${line}`),
                            span({class: error ? "break-words text-red-200" : "break-words text-amber-100"}, item.message),
                        );
                    }),
                )
                : '',
        ),
    );

    let invalidDraft = false;
    let view = null;
    let suppressUpdates = false;
    let activationPending = false;
    let invalidBaseKey = '';

    const documentKey = () => JSON.stringify(documentModel.read());

    const parseDraft = text => parseDeploymentHcl(text, catalogs, constraints);
    diagnostics.val = parseDraft(currentText).diagnostics;

    const evaluate = (state, commit) => {
        const text = state.doc.toString();
        const parsed = parseDraft(text);
        // The hand-written parser is authoritative for the deployment dialect;
        // when it fully succeeds there is nothing for the syntax pass to add.
        const parsedClean = Boolean(parsed.document) && !parsed.diagnostics.some(item => item.severity === "error");
        const syntax = parsedClean ? [] : syntaxDiagnostics(state);
        const sharedDocumentChanged = Boolean(invalidBaseKey && invalidBaseKey !== documentKey());
        const conflict = commit && Boolean(parsed.document) && !syntax.some(item => item.severity === "error")
            && !parsed.diagnostics.some(item => item.severity === "error") && sharedDocumentChanged;
        const conflictDiagnostic = conflict
            ? [{from: 0, to: Math.min(1, state.doc.length), severity: "error", message: "The UI changed after this invalid draft was saved. Reload the UI state before continuing."}]
            : [];
        const nextDiagnostics = [...syntax, ...parsed.diagnostics, ...conflictDiagnostic];
        const hasSyntaxErrors = syntax.some(item => item.severity === "error");
        const hasSchemaErrors = parsed.diagnostics.some(item => item.severity === "error");
        const hasErrors = hasSyntaxErrors || hasSchemaErrors || !parsed.document || conflict;

        currentText = text;
        diagnostics.val = nextDiagnostics;

        if (!commit) return nextDiagnostics;
        if (hasErrors) {
            if (!invalidDraft) invalidBaseKey = documentKey();
            invalidDraft = true;
            staleDraft.val = staleDraft.val || conflict;
        } else {
            documentModel.replace(parsed.document);
            invalidDraft = false;
            invalidBaseKey = '';
            staleDraft.val = false;
        }
        draftInvalid.val = invalidDraft;
        return nextDiagnostics;
    };

    const setCanonicalDocument = () => {
        const canonical = deploymentDocumentToHcl(documentModel.read(), catalogs, serializerOptions);
        currentText = canonical;
        if (canonical !== view.state.doc.toString()) {
            suppressUpdates = true;
            try {
                view.dispatch({
                    changes: {from: 0, to: view.state.doc.length, insert: canonical},
                    annotations: Transaction.addToHistory.of(false),
                });
            } finally {
                suppressUpdates = false;
            }
        }
        invalidDraft = false;
        invalidBaseKey = '';
        staleDraft.val = false;
        draftInvalid.val = false;
        evaluate(view.state, false);
    };

    const createEditor = () => {
        const state = EditorState.create({
            doc: currentText,
            extensions: [
                lineNumbers(),
                highlightActiveLineGutter(),
                foldGutter(),
                history(),
                drawSelection(),
                indentOnInput(),
                bracketMatching(),
                closeBrackets(),
                editorLayoutTheme,
                ...themeExtensions,
                deploymentHcl(),
                referenceHighlighting,
                autocompletion({override: [schemaCompletion(catalogs, args.versionCompletions)]}),
                linter(editorView => {
                    const parsed = parseDraft(editorView.state.doc.toString());
                    const parsedClean = Boolean(parsed.document) && !parsed.diagnostics.some(item => item.severity === "error");
                    const syntax = parsedClean ? [] : syntaxDiagnostics(editorView.state);
                    return [...syntax, ...parsed.diagnostics];
                }, {delay: 250}),
                lintGutter(),
                highlightActiveLine(),
                EditorView.lineWrapping,
                keymap.of([
                    ...closeBracketsKeymap,
                    ...defaultKeymap,
                    ...historyKeymap,
                    ...completionKeymap,
                    ...foldKeymap,
                    indentWithTab,
                ]),
                EditorView.updateListener.of(update => {
                    if (update.docChanged && !suppressUpdates) evaluate(update.state, true);
                }),
            ],
        });
        view = new EditorView({state, parent: host});
        evaluate(view.state, false);
    };

    const finishActivation = () => {
        if (!activationPending || !host.isConnected) return;
        activationPending = false;

        if (!view) {
            if (!invalidDraft) currentText = deploymentDocumentToHcl(documentModel.read(), catalogs, serializerOptions);
            createEditor();
        } else if (invalidDraft) {
            staleDraft.val = Boolean(invalidBaseKey && invalidBaseKey !== documentKey());
            evaluate(view.state, true);
        } else {
            setCanonicalDocument();
        }

        view.requestMeasure();
        requestAnimationFrame(() => view?.focus());
    };

    // Activation may be requested before the host is in the document (an
    // editor that opens straight into code mode); wait a bounded number of
    // frames for it to land rather than dropping the request.
    const activate = () => {
        activationPending = true;
        let framesLeft = 120;
        const tick = () => {
            if (!activationPending) return;
            if (host.isConnected) {
                finishActivation();
                return;
            }
            if (framesLeft-- > 0) requestAnimationFrame(tick);
        };
        tick();
    };

    // setWorkloadVersion rewrites only the version already in the text — the
    // Nix block's `version = "…"` string, or the tag of the container image
    // reference — so a version picked outside the editor lands without
    // re-serialising the document over the user's comments and formatting.
    // The change goes through the normal update path, which commits it to
    // the shared document. Falls back to the canonical text when neither
    // attribute is present.
    const setWorkloadVersion = version => {
        if (!view) return;
        const text = view.state.doc.toString();
        const versionMatch = /(^|\n)([ \t]*version[ \t]*=[ \t]*")([^"\n]*)"/.exec(text);
        const imageMatch = /(^|\n)([ \t]*image[ \t]*=[ \t]*")([^"\n]*)"/.exec(text);
        const match = versionMatch || imageMatch;
        if (!match) {
            if (!invalidDraft) setCanonicalDocument();
            return;
        }
        const from = match.index + match[1].length + match[2].length;
        const to = from + match[3].length;
        const insert = match === versionMatch ? String(version) : imageReference(match[3], String(version));
        if (match[3] === insert) return;
        view.dispatch({changes: {from, to, insert}});
    };

    return {
        element,
        activate,
        setWorkloadVersion,
        invalidReason: () => diagnostics.val.find(item => item.severity === "error")?.message || "",
        diagnostics,
        draftInvalid,
    };
}

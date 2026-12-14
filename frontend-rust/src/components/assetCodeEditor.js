import van from "vanjs-core";
import {basicSetup, minimalSetup} from "codemirror";
import {yaml} from "@codemirror/lang-yaml";
import {HighlightStyle, syntaxHighlighting} from "@codemirror/language";
import {Compartment, EditorState} from "@codemirror/state";
import {EditorView} from "@codemirror/view";
import {tags} from "@lezer/highlight";

const {div} = van.tags;

const codeEditorTheme = EditorView.theme({
    "&": {height: "100%", color: "var(--explorer-code-fg)", backgroundColor: "var(--explorer-code-bg)"},
    ".cm-scroller": {overflow: "auto", scrollbarColor: "var(--explorer-code-thumb) var(--explorer-code-bg)", scrollbarWidth: "thin"},
    ".cm-scroller::-webkit-scrollbar": {width: "8px", height: "8px"},
    ".cm-scroller::-webkit-scrollbar-track": {background: "var(--explorer-code-bg)"},
    ".cm-scroller::-webkit-scrollbar-thumb": {
        background: "var(--explorer-code-thumb)",
        border: "2px solid var(--explorer-code-bg)",
        borderRadius: "999px",
    },
    ".cm-content": {
        minHeight: "100%",
        padding: "8px 0",
        fontFamily: 'ui-monospace, "SFMono-Regular", Menlo, Monaco, Consolas, "Liberation Mono", monospace',
        fontSize: "0.875rem",
        lineHeight: "1.625",
        caretColor: "var(--explorer-code-caret)",
    },
    ".cm-line": {padding: "0 12px"},
    ".cm-gutters": {backgroundColor: "var(--explorer-code-bg)", color: "var(--explorer-code-gutter)", border: "none"},
    ".cm-activeLine": {backgroundColor: "transparent"},
    ".cm-activeLineGutter": {backgroundColor: "transparent", color: "inherit"},
    ".cm-selectionBackground, &.cm-focused .cm-selectionBackground, ::selection": {
        backgroundColor: "var(--explorer-code-selection) !important",
    },
    ".cm-cursor": {borderLeftColor: "var(--explorer-code-caret)"},
}, {dark: true});

const yamlHighlightStyle = HighlightStyle.define([
    {tag: [tags.propertyName, tags.labelName], color: "var(--explorer-code-key)"},
    {tag: [tags.string, tags.special(tags.string)], color: "var(--explorer-code-string)"},
    {tag: [tags.number, tags.bool], color: "var(--explorer-code-number)"},
    {tag: [tags.null, tags.tagName, tags.meta], color: "var(--explorer-code-null)"},
    {tag: tags.comment, color: "var(--explorer-code-comment)", fontStyle: "italic"},
    {tag: [tags.punctuation, tags.contentSeparator], color: "var(--explorer-code-punct)"},
    {tag: tags.invalid, color: "var(--explorer-code-invalid)"},
]);

const stateValue = value => typeof value === "function" ? value() : (value?.val ?? value);

export const createEditorValueBridge = value => {
    let applyingExternalValue = false;
    return {
        applyExternalValue: dispatch => {
            applyingExternalValue = true;
            try {
                dispatch();
            } finally {
                applyingExternalValue = false;
            }
        },
        updateFromEditor: next => {
            if (!applyingExternalValue) value.val = next;
        },
    };
};

export function assetCodeEditor({
    value,
    disabled,
    ariaLabel,
    yamlSyntax = false,
    bare = false,
    wrap = false,
    lineNumbers = true,
    fontSize = "",
    lineHeight = "",
    background = "",
    extensions = [],
}) {
    const editable = new Compartment();
    const valueBridge = createEditorValueBridge(value);
    let view;

    const isDisabled = () => Boolean(stateValue(disabled));

    const host = div({
        class: `h-full min-h-0 flex-1 overflow-hidden ${bare
            ? "" : "rounded-lg border border-gray-600 focus-within:ring-1 focus-within:ring-brand"}`,
        "aria-label": ariaLabel,
    });

    const createEditor = () => {
        if (!host.isConnected || view) return;
        view = new EditorView({
            parent: host,
            state: EditorState.create({
                doc: stateValue(value) || "",
                extensions: [
                    // minimalSetup drops the gutters and fold UI for prose-like
                    // blocks (a command line, a prompt) where line numbers are
                    // noise.
                    lineNumbers ? basicSetup : minimalSetup,
                    ...(wrap ? [EditorView.lineWrapping] : []),
                    // Before codeEditorTheme: earlier extensions take
                    // precedence, so this is what lets a caller's overrides
                    // win over the theme's defaults.
                    ...(fontSize ? [EditorView.theme({".cm-content": {fontSize}})] : []),
                    ...(lineHeight ? [EditorView.theme({".cm-content": {lineHeight}})] : []),
                    ...(background ? [EditorView.theme({
                        "&": {backgroundColor: background},
                        ".cm-gutters": {backgroundColor: background},
                    })] : []),
                    codeEditorTheme,
                    ...(yamlSyntax ? [yaml(), syntaxHighlighting(yamlHighlightStyle)] : []),
                    // Caller-supplied language/lint extensions, so this editor
                    // needs no knowledge of the dialects that use it.
                    ...extensions,
                    editable.of(EditorView.editable.of(!isDisabled())),
                    EditorView.updateListener.of(update => {
                        if (update.docChanged) valueBridge.updateFromEditor(update.state.doc.toString());
                    }),
                ],
            }),
        });
    };

    requestAnimationFrame(createEditor);
    const syncValue = () => {
        const next = stateValue(value) || "";
        if (view && next !== view.state.doc.toString()) {
            valueBridge.applyExternalValue(() => {
                view.dispatch({changes: {from: 0, to: view.state.doc.length, insert: next}});
            });
        }
        return "";
    };
    const syncEditable = () => {
        const nextEditable = !isDisabled();
        if (view) view.dispatch({effects: editable.reconfigure(EditorView.editable.of(nextEditable))});
        return "";
    };

    return div(
        {class: "h-full w-full min-w-0", onclick: event => event.stopPropagation()},
        host,
        syncValue,
        syncEditable,
    );
}

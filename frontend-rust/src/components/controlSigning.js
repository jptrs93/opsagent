// Signature collection for a decision file or a root write file. The core
// verifies the control sequence from the cluster ID, reads the file, signs
// it with the key of the root phrase and submits it. This component holds
// the status the core gave of the file, and nothing of the phrase.
import van from "vanjs-core";
import {api} from "../browser/index.js";
import {fileName, fileView, submittedText} from "../lib/controlState.js";
import {machinesS} from "../state/deployments.js";
import {spinnerButton} from "./spinnerbutton.js";

const {a, div, input, li, p, span, ul} = van.tags;

export function saveFile(name, content) {
    const url = URL.createObjectURL(new Blob([content]));
    const link = a({href: url, download: name, class: "hidden"});
    document.body.append(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
}

// phrase gives the root phrase when an action runs, and tenant the cluster
// ID that a page without a session holds. fileS is the open file: a page
// sets it to the status of a file that one of its own actions made.
export function signingPanel({phrase, tenant = () => undefined, fileS = van.state(null), onSubmitted = () => {}}) {
    const error = van.state("");
    const done = van.state("");

    const root = () => {
        const rootKey = phrase();
        if (!rootKey) throw new Error("Enter the root phrase.");
        return {rootKey, tenant: tenant()};
    };
    const run = (work) => async () => {
        error.val = "";
        done.val = "";
        try {
            await work();
        } catch (e) {
            error.val = e?.message || "The request failed.";
        }
    };
    const action = (text, testid, work, disabledWhen) => {
        const button = spinnerButton(text, run(work), "cluster-btn", "button", disabledWhen, {base: ""});
        button.dataset.testid = testid;
        return button;
    };

    const chooser = input({type: "file", class: "hidden", "data-testid": "control-file-input", onchange: run(async () => {
        const [chosen] = chooser.files;
        if (!chosen) return;
        const file = await chosen.text();
        chooser.value = "";
        fileS.val = await api.controlFileStatus({...root(), file});
    })});

    const open = action("Open file", "control-file-open", async () => chooser.click());
    const sign = action("Sign", "control-file-sign", async () => {
        fileS.val = await api.signControl({...root(), file: fileS.val.file});
    }, () => !fileS.val);
    const download = action("Download", "control-file-download", async () => saveFile(fileName(fileS.val), fileS.val.file), () => !fileS.val);
    const submit = action("Submit", "control-file-submit", async () => {
        const status = fileS.val;
        const result = await api.submitControl({...(status.clusterCa ? root() : {}), file: status.file});
        fileS.val = null;
        done.val = submittedText(result);
        onSubmitted();
    }, () => !fileS.val?.ready);

    const part = (title, testid, ...children) => div({class: "flex flex-col gap-1", "data-testid": testid},
        span({class: "col-head classic:text-[10px]"}, title), ...children);
    const lines = (items) => ul({class: "flex flex-col gap-0.5 text-xs text-gray-300"}, ...items);
    const none = (text) => span({class: "text-xs text-gray-500"}, text);
    const mono = (text) => span({class: "break-all font-mono text-[11px] text-gray-400 select-all"}, text);

    const body = () => {
        const status = fileS.val;
        if (!status) return "";
        const view = fileView(status, {nodes: machinesS.val});
        return div({class: "flex flex-col gap-3", "data-testid": "control-file"},
            div({class: "flex flex-wrap items-center gap-2"},
                span({class: "text-sm font-medium text-gray-100", "data-testid": "control-file-title"}, view.title),
                span({class: "cluster-status", "data-tone": view.ready ? "ok" : "warn", "data-testid": "control-file-state"},
                    span({class: "cluster-status-dot"}), view.ready ? "ready to submit" : "needs signatures")),
            view.controlHead ? part("Control head after the decision", "control-file-head", mono(view.controlHead)) : "",
            part("Changes", "control-file-changes", lines(view.changes.map((change) => li({class: "break-all"}, change)))),
            part("Signed", "control-file-signed", view.signed.length
                ? lines(view.signed.map((signature) => li(`${signature.text} · ${signature.role}`)))
                : none("No signature")),
            part("Still needed", "control-file-needed", view.needed.length
                ? lines(view.needed.map((group) => li(`${group.count} of ${group.signers.map((signer) => signer.text).join(", ")} · ${group.role}`)))
                : none("Nothing"),
            view.grantees.length
                ? span({class: "text-xs text-gray-400"}, `Or one grantee: ${view.grantees.map((grantee) => grantee.text).join(", ")}`)
                : ""));
    };

    return div({class: "flex flex-col gap-3", "data-testid": "control-signing"},
        div({class: "flex flex-wrap items-center gap-2"}, chooser, open, sign, download, submit),
        () => error.val ? p({class: "text-xs text-red-300", role: "alert", "data-testid": "control-file-error"}, error.val) : "",
        () => done.val ? p({class: "break-all text-xs text-gray-300", "data-testid": "control-file-submitted"}, done.val) : "",
        body);
}

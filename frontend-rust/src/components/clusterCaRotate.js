import van from "vanjs-core";
import {api} from "../browser/index.js";
import {hex} from "../lib/controlState.js";
import {saveFile} from "./controlSigning.js";
import {spinnerButton} from "./spinnerbutton.js";

const {button, div, h2, p, pre, textarea} = van.tags;
const overlayClass = "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4";
const dialogClass = "card w-full max-w-md flex flex-col gap-3 shadow-2xl border-amber-600";
const small = "text-xs px-3 py-1 rounded-md font-medium cursor-pointer whitespace-nowrap";
const neutral = small + " bg-gray-700 text-gray-200 hover:bg-gray-600";
const primary = "bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100";
const hint = "text-xs text-gray-400";
const actions = (...items) => div({class: "flex items-center justify-end gap-2"}, ...items);
const title = text => h2({class: "text-base font-semibold text-amber-400"}, text);

// The phrase goes to the signer in this tab. It does not go into the viewer,
// storage or a network request. A root with a threshold of one rotates in
// this call. A higher threshold gives the decision with the signature of
// this phrase, as a file for the other signers.
export function rotateClusterCa() {
    const heading = "Rotate cluster CA";
    const dialog = div({class: dialogClass, role: "dialog", "aria-modal": "true", "aria-label": heading});
    const overlay = div({class: overlayClass}, dialog);
    document.body.append(overlay);
    const close = () => overlay.remove();
    const current = textarea({class: "input font-mono text-xs w-full", rows: 3, autocomplete: "off", spellcheck: false,
        placeholder: "Root phrase", "aria-label": "Root phrase", "data-testid": "root-key-current"});
    const cancel = button({class: neutral, type: "button", onclick: close}, "Cancel");
    const error = p({class: "text-xs text-red-400", role: "alert"});
    const rotate = spinnerButton(heading, async () => {
        if (!current.value.trim()) return current.focus();
        error.textContent = "";
        cancel.disabled = current.disabled = true;
        try {
            const pending = api.rotateClusterCa({rootKey: current.value.trim()});
            current.value = "";
            const result = await pending;
            const pin = pre({class: "whitespace-pre-wrap break-all font-mono text-xs select-all", "data-testid": "cluster-ca-fingerprint"}, hex(result.fingerprint));
            if (result.file) {
                saveFile("decision.txt", result.file);
                dialog.replaceChildren(title("Decision saved"),
                    p({class: hint, "data-testid": "cluster-ca-decision"}, "decision.txt has the signature of this phrase. The other signers sign it under Control, Signatures, and the last one submits it there. It decides the CA with the SHA-256 public key fingerprint"),
                    pin,
                    actions(button({class: neutral, type: "button", onclick: close}, "Close")));
                return;
            }
            dialog.replaceChildren(title("Cluster CA rotated"),
                p({class: hint}, "Members will reconnect using the new CA. Its SHA-256 public key fingerprint is"),
                pin,
                actions(button({class: neutral, type: "button", onclick: close}, "Close")));
        } catch (e) {
            error.textContent = e?.message || "Could not confirm CA rotation.";
            dialog.replaceChildren(title("Check the cluster CA before retrying"), error,
                p({class: hint}, "If the connection was lost, the rotation may have committed. Compare the fingerprint in Settings with the previous one before starting another rotation."),
                actions(button({class: neutral, type: "button", onclick: close}, "Close")));
        }
    }, primary, "button", undefined, {base: small});
    rotate.dataset.testid = "root-key-prepare";
    dialog.append(title(heading),
        p({class: hint}, "This immediately disconnects all cluster members. Before rotating, check that workers and standbys can reach the public enrolment endpoint to obtain new certificates."),
        p({class: hint}, "A root with a threshold of one rotates here with the 24 words of its signer. With a higher threshold this makes the decision file for the signers. Use a trusted browser and application. For independent verification, use the native client on a trusted device."),
        current, error, actions(cancel, rotate));
    current.focus();
}

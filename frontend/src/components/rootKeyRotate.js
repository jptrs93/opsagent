import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {spinnerButton} from "./spinnerbutton.js";
import {secretsStatusS} from "../state/deployments.js";
import {checkIcon, copyIcon} from "../lib/icons.js";

const {button, div, h2, p, pre} = van.tags;

const overlayClass = "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4";
const dialogClass = "card w-full max-w-md flex flex-col gap-3 shadow-2xl border-amber-600";
const smallButtonClass = "text-xs px-3 py-1 rounded-md font-medium cursor-pointer whitespace-nowrap";
const neutralButtonClass = `${smallButtonClass} bg-gray-700 text-gray-200 hover:bg-gray-600`;
const primaryButtonClass = "bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100";

// rootKeyDialog shows a root key that was just made, once. keyS holds it
// until the operator says it is saved.
export const rootKeyDialog = (keyS) => {
    const copied = van.state(false);
    return () => keyS.val ? div(
        {class: overlayClass},
        div({class: dialogClass, role: "dialog", "aria-modal": "true", "aria-label": "Save the root key", "data-testid": "root-key-dialog"},
            h2({class: "text-base font-semibold text-amber-400"}, "Save the root key"),
            p({class: "text-xs text-gray-400"},
                "This is shown only once and is not stored anywhere. Keep it somewhere safe: it creates or recovers " +
                "a cluster admin when nobody can sign in, and it is the only way to recover secrets if this node is lost. " +
                "The key before it no longer works."),
            pre({class: "m-0 select-all whitespace-pre-wrap break-all rounded-md bg-code p-2.5 font-mono text-xs text-brand", "data-testid": "root-key-value"},
                keyS.val),
            div({class: "flex items-center justify-end gap-2"},
                button({type: "button", class: `${neutralButtonClass} inline-flex items-center gap-1.5`, onclick: async () => {
                    await navigator.clipboard.writeText(keyS.val);
                    copied.val = true;
                    setTimeout(() => { copied.val = false; }, 1500);
                }},
                () => copied.val ? checkIcon({class: "h-3.5 w-3.5 text-green-400"}) : copyIcon({class: "h-3.5 w-3.5"}),
                () => copied.val ? "Copied" : "Copy"),
                button({type: "button", class: `${smallButtonClass} ${primaryButtonClass}`, "data-testid": "root-key-saved", onclick: () => { keyS.val = ""; }}, "I've saved it"),
            ),
        ),
    ) : "";
};

// rootKeyRotatePrompt asks a cluster admin to replace a root key that the
// cluster does not record a user as having made, or to make one when the
// cluster has none. It shows on each load of the dashboard until a user has
// rotated the key.
export function rootKeyRotatePrompt({isAdmin}) {
    const newKey = van.state("");
    const later = van.state(false);
    const error = van.state("");
    const missing = () => Boolean(secretsStatusS.val && !secretsStatusS.val.rootKeyConfigured);
    const due = () => Boolean(secretsStatusS.val?.unlocked && (secretsStatusS.val.rootKeyRotationDue || missing())) && isAdmin() && !later.val && !newKey.val;

    const rotate = async () => {
        error.val = "";
        try {
            newKey.val = (await capi.postV1RootKeyRotate()).rootKey;
        } catch (e) {
            error.val = e?.message || "The root key could not be rotated.";
        }
    };

    return div(
        () => due() ? div(
            {class: overlayClass},
            div({class: dialogClass, role: "dialog", "aria-modal": "true", "aria-label": "Rotate the root key", "data-testid": "root-key-prompt"},
                h2({class: "text-base font-semibold text-amber-400"}, missing() ? "Make a root key" : "Rotate the root key"),
                p({class: "text-xs text-gray-400"}, missing()
                    ? "This cluster has no root key. Without one, nobody can create or recover a cluster admin when no admin can sign in, " +
                      "and the secrets of a backup cannot be unlocked. Make one now: it is shown once."
                    : "The cluster has no record that one of its users made the current root key. It is the key the installer printed, " +
                      "a key a command on the host printed, or the root key of an earlier release. Whoever saw it holds it. " +
                      "Rotate it now: the old key stops working and the new one is shown once."),
                () => error.val ? p({class: "text-xs text-red-400", "data-testid": "root-key-prompt-error"}, error.val) : "",
                div({class: "flex items-center justify-end gap-2"},
                    button({type: "button", class: neutralButtonClass, "data-testid": "root-key-prompt-later", onclick: () => { later.val = true; }}, "Later"),
                    (() => {
                        const b = spinnerButton(missing() ? "Make a root key" : "Rotate now", rotate, primaryButtonClass, "button", undefined, {base: smallButtonClass});
                        b.dataset.testid = "root-key-prompt-rotate";
                        return b;
                    })()),
            ),
        ) : "",
        rootKeyDialog(newKey),
    );
}

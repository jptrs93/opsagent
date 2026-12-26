import van from "vanjs-core";
import {api} from "../browser/index.js";
import {refusalOf} from "../lib/writeRefusal.js";
import {spinnerButton} from "./spinnerbutton.js";

const {button, dialog, div, h2, p} = van.tags;

const CLUSTER_SCOPES = {
    ingress: {name: "ingress", affected: "New ingress certificate keys"},
    leader: {name: "the cluster credentials", affected: "New cluster secrets and new versions of them"},
};

// rotateCustodialKeys asks for the next key of a scope: "ingress", "leader"
// or the number of a space.
export function rotateCustodialKeys(key, name) {
    const cluster = CLUSTER_SCOPES[key];
    const scope = cluster ? cluster.name : `space “${name}” (#${key})`;
    const heading = `Rotate custodial keys for ${scope}?`;
    const affected = cluster ? cluster.affected : "New secrets and new secret versions";
    const modal = dialog({class: "auth-card m-auto w-[min(26rem,94vw)] p-5 backdrop:bg-black/65",
        "aria-label": heading, onclose: () => modal.remove()});
    const close = button({type: "button", class: "toolbar-button", onclick: () => modal.close()}, "Cancel");
    const error = p({class: "text-xs text-red-300 empty:hidden", role: "alert"});
    const confirm = spinnerButton("Rotate custodial keys", async () => {
        error.textContent = "";
        close.disabled = true;
        try {
            await api.rotateCustodialKeys(key);
            modal.replaceChildren(div({class: "flex flex-col gap-4"},
                h2({class: "text-base font-semibold text-gray-100"}, "Rotation requested"),
                p({class: "text-sm text-gray-300"}, `The next key epoch is reserved for ${scope}. ${affected} can use it once the custodians establish the key.`),
                button({type: "button", class: "toolbar-button self-end", onclick: () => modal.close()}, "Close")));
        } catch (e) {
            close.disabled = false;
            if (e.refusal) error.textContent = refusalOf(e.refusal).text;
            else if (e.reason === 6) error.textContent = "The current custodial key is unavailable. A rotation may already be pending.";
            else if (e.disconnected) error.textContent = "Connection lost. Check whether rotation started before trying again.";
            else error.textContent = e.message;
        }
    }, "bg-brand/15 text-gray-200 hover:bg-brand/30 text-xs");
    modal.oncancel = e => { if (confirm.isSubmitting.val) e.preventDefault(); };
    van.add(modal, div({class: "flex flex-col gap-4"},
        h2({class: "text-base font-semibold text-gray-100"}, heading),
        p({class: "text-sm text-gray-300"}, `${affected} cannot be written until the custodians establish the new key. Existing values keep their original keys.`),
        error, div({class: "flex justify-end gap-2"}, close, confirm)));
    document.body.append(modal);
    modal.showModal();
}

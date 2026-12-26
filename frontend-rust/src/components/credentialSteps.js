import van from "vanjs-core";
import {authButtonBase, authButtonClass, authSecondaryButtonClass, authLinkClass, divider, fieldGroup, fieldInput, fieldRow, revealToggle} from "./authCard.js";
import {confirmPhrase, keyName, normalizePhrase} from "../lib/accountCredentials.js";
import {assertPasskey, browserSupportsPasskeys} from "../util/webauthn.js";

const {button, dialog, div, form, h2, label, input, p, span} = van.tags;
const primary = `${authButtonBase} ${authButtonClass} cursor-pointer`;
const secondary = `${authButtonBase} ${authSecondaryButtonClass} cursor-pointer`;
const hint = text => p({class: "text-sm text-gray-400"}, text);

export const phraseInput = testid => fieldInput({
    type: "password", "data-testid": testid, required: true, placeholder: "12 words in order",
    autocomplete: "off", autocapitalize: "none", spellcheck: false, autocorrect: "off",
});

export const offersPasskey = methods => methods.passkeyLoginEnabled && browserSupportsPasskeys();

export function credentialChoice(methods) {
    const passkey = offersPasskey(methods);
    const phrase = input({type: "radio", name: "credential", "data-testid": "credential-phrase", checked: !passkey});
    const option = (radio, title, help) => label({class: "auth-field flex cursor-pointer items-center gap-3"},
        radio, span({class: "flex flex-col gap-0.5"}, span({class: "text-sm text-gray-200"}, title), span({class: "text-xs text-gray-400"}, help)));
    return {
        node: fieldGroup(
            passkey ? option(input({type: "radio", name: "credential", checked: true, "data-testid": "credential-passkey"}),
                "Passkey", "Use your device or security key.") : "",
            option(phrase, "Signing phrase", "Generate and back up 12 words in this browser.")),
        kind: () => phrase.checked ? "phrase" : "passkey",
    };
}

// The word list lives only in the open dialog. Remove its fields and text
// on completion, Escape, navigation, or cancellation.
function prompt(title, render) {
    return new Promise((resolve, reject) => {
        const modal = dialog({class: "auth-card app-scroll m-auto w-[min(26rem,94vw)] max-h-[95dvh] p-5 backdrop:bg-black/65",
            "aria-label": title});
        const finish = result => {
            window.removeEventListener("pagehide", cancel);
            window.removeEventListener("popstate", cancel);
            for (const field of modal.querySelectorAll("input")) field.value = "";
            modal.close();
            modal.replaceChildren();
            modal.remove();
            if (result) resolve(result);
            else reject(new Error("Signing cancelled."));
        };
        const cancel = () => finish(null);
        modal.oncancel = cancel;
        van.add(modal, div({class: "flex flex-col gap-4"},
            h2({class: "text-base font-semibold text-gray-100"}, title),
            render(finish),
            button({type: "button", class: authLinkClass, onclick: cancel}, "Cancel")));
        document.body.append(modal);
        modal.showModal();
        window.addEventListener("pagehide", cancel);
        window.addEventListener("popstate", cancel);
    });
}

export function backupPhrase(words) {
    return prompt("Back up your signing phrase", finish => {
        const content = div({class: "flex flex-col gap-4"});
        const verify = () => {
            const field = phraseInput("signing-phrase-confirm-input");
            const error = p({class: "text-sm text-red-300", role: "alert"});
            content.replaceChildren(form({class: "flex flex-col gap-4", onsubmit: event => {
                event.preventDefault();
                if (!confirmPhrase(words, field.value)) {
                    error.textContent = "The words do not match. Re-enter them in order.";
                    return;
                }
                finish({phrase: words});
            }},
            hint("Enter all 12 words from your backup to confirm it."),
            fieldGroup(fieldRow("Signing phrase", field, revealToggle(field))),
            error, button({type: "submit", class: primary, "data-testid": "signing-phrase-confirm"}, "Confirm backup")));
            field.focus();
        };
        van.add(content,
            hint("Write these words down in order and store them privately. Anyone with the phrase can sign as you. This browser will not save it."),
            div({class: "grid grid-cols-3 gap-2 rounded-lg bg-black/20 p-3", "data-testid": "signing-phrase-backup"},
                ...words.split(" ").map((word, i) => span({class: "flex gap-1.5 font-mono text-xs text-gray-100"},
                    span({class: "select-none text-gray-500", "aria-hidden": "true"}, String(i + 1)), span({"data-word": i + 1}, word)))),
            button({class: primary, type: "button", onclick: verify, "data-testid": "signing-phrase-saved"}, "I’ve saved these words"));
        return content;
    });
}

export function signingPrompt(options) {
    if (options.challenge) return assertPasskey(options);
    const passkeys = browserSupportsPasskeys() ? options.passkeys : [];
    if (!options.phraseAllowed) {
        if (!passkeys.length) throw new Error("Use a browser that supports your passkey.");
        if (passkeys.length === 1) return {id: passkeys[0].id};
    }
    return prompt(options.purpose, finish => {
        const field = phraseInput("signing-phrase-input");
        return div({class: "flex flex-col gap-3"},
            ...passkeys.map(k => button({type: "button", class: secondary, "data-testid": `signing-passkey-${k.id}`, onclick: () => finish({id: k.id})},
                `Use ${keyName({...k, kind: "passkey"})}`)),
            passkeys.length && options.phraseAllowed ? divider("or") : "",
            options.phraseAllowed ? form({class: "flex flex-col gap-3", onsubmit: event => {
                event.preventDefault();
                finish({phrase: normalizePhrase(field.value)});
            }},
            hint("Use an existing signing phrase for this account. The phrase stays in this tab."),
            fieldGroup(fieldRow("Signing phrase", field, revealToggle(field))),
            button({type: "submit", class: primary, "data-testid": "signing-phrase-sign"}, "Sign with phrase")) : "");
    });
}

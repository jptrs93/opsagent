import van from "vanjs-core";
import {navigate} from "../lib/router.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {authButtonBase, authButtonClass, authCard, authLinkClass, fieldGroup, fieldInput, fieldRow, footerBand, footerText, notice, revealToggle} from "../components/authCard.js";
import {newPasswordInput, offersPasskey, passwordRequired} from "../components/credentialSteps.js";
import {capi} from "../capi/index.js";
import {createPasskey} from "../state/account.js";
import {passkeyNotAllowedMessage} from "../util/webauthn.js";
import {authMethodsS, loadAuthMethods} from "../state/authMethods.js";

const {a, form, input, label, p, span} = van.tags;

// A link sets credentials in one request. Sign-in follows approval.
export function linkLandingPage(kind, token) {
    const recovery = kind === "recovery";
    const status = van.state("");
    const phase = van.state("checking");
    const userName = van.state("");
    loadAuthMethods();

    queueMicrotask(async () => {
        try {
            const info = await capi.postV1AuthLinkInfo({token});
            userName.val = info.userName || "";
            phase.val = "form";
        } catch (err) {
            phase.val = "failed";
            status.val = notice("error", "landing-error", err?.message || "This link is not valid any more.");
        }
    });

    const credentialsForm = () => {
        const nameInput = recovery ? null : fieldInput({type: "text", "data-testid": "landing-name-input", required: true, placeholder: "Choose a username", autocomplete: "username"});
        const passwordInput = passwordRequired() ? newPasswordInput("landing-password-input") : null;
        if (!passwordInput && !offersPasskey()) {
            return notice("error", "landing-error", "This cluster requires a passkey. Open this link in a browser that supports passkeys.");
        }
        const addPasskey = passwordInput && offersPasskey() ? input({type: "checkbox", "data-testid": "landing-add-passkey"}) : null;
        const submit = spinnerButton(passwordInput ? (recovery ? "Set credentials" : "Create account") : "Register passkey", null, authButtonClass, "submit", null, {base: authButtonBase});
        submit.dataset.testid = "landing-submit";
        return form({
            class: "flex flex-col gap-4",
            onsubmit: async (e) => {
                e.preventDefault();
                submit.isSubmitting.val = true;
                status.val = "";
                try {
                    const name = nameInput?.value.trim();
                    const password = passwordInput?.value;
                    const passkey = !passwordInput || addPasskey?.checked
                        ? await createPasskey(await capi.postV1AuthLinkPasskeyStart({token, name}))
                        : undefined;
                    if (recovery) await capi.postV1AuthRecoveryRedeem({token, password, passkey});
                    else await capi.postV1AuthInviteAccept({token, name, password, passkey});
                    phase.val = "pending";
                } catch (err) {
                    status.val = notice("error", "landing-error", err?.name === "NotAllowedError"
                        ? passkeyNotAllowedMessage("Passkey registration", err)
                        : err?.message || "The request failed.");
                } finally {
                    submit.isSubmitting.val = false;
                }
            },
        },
        recovery
            ? p({class: "text-sm text-gray-400", "data-testid": "landing-recovery-intro"},
                "Set new credentials for ", span({class: "font-medium text-gray-200"}, userName.val || "your account"),
                ". Every passkey and session of the account is dropped, and the account is locked until a cluster admin approves it.")
            : p({class: "text-sm text-gray-400", "data-testid": "landing-invite-intro"},
                "You are invited to this cluster. Choose the username you will sign in with. A cluster admin approves the account before it can do anything."),
        nameInput || passwordInput ? fieldGroup(
            nameInput ? fieldRow("Username", nameInput) : "",
            passwordInput ? fieldRow("Password", passwordInput, revealToggle(passwordInput)) : "") : "",
        addPasskey ? label({class: "flex items-center gap-2 text-sm text-gray-300"}, addPasskey, "Also register a passkey") : "",
        submit);
    };

    // The form reads the login methods of the cluster. It is built once they
    // are loaded: a form built before would be built again when they arrive,
    // and what was typed into it would be lost.
    const body = () => {
        const checking = () => p({class: "text-sm text-gray-400", "data-testid": "landing-checking"}, "Checking the link…");
        switch (phase.val) {
            case "checking": return checking();
            case "form": return authMethodsS.val.status === "loading" ? checking() : credentialsForm();
            case "pending": return notice("success", "landing-pending",
                "Your credentials are set. A cluster admin must approve your account before you can sign in.");
            default: return p({class: "text-sm text-gray-400"}, "Ask a cluster admin for a new link.");
        }
    };

    return authCard({
        title: recovery ? "Recover" : "Welcome",
        body: [() => status.val || "", body],
        footer: () => footerBand(
            footerText(phase.val === "pending" ? "" : "Already have access? ", a({class: authLinkClass, "data-testid": "landing-back-to-login", onclick: () => navigate("/login")}, "Go to login")),
        ),
    });
}

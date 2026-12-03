import van from "vanjs-core";
import {spinnerButton} from "./spinnerbutton.js";
import {authButtonBase, authButtonClass, authLinkClass, fieldInput, notice, withIcon} from "./authCard.js";
import {authMethodsS} from "../state/authMethods.js";
import {registerPasskey} from "../state/account.js";
import {browserSupportsPasskeys, passkeyNotAllowedMessage, passkeyServerErrorMessage} from "../util/webauthn.js";
import {keyRoundIcon} from "../lib/icons.js";

const {a, div, p} = van.tags;

// The steps the pages that set credentials share: the root key page and the
// landing pages of an invite and of a recovery link. Each of them ends with a
// session of the user, so the passkey step registers one for that session.

export const passwordRequired = () => !authMethodsS.val.requirePasskey;

export const newPasswordInput = (testid) => fieldInput({
    type: "password",
    "data-testid": testid,
    required: true,
    minlength: 8,
    placeholder: "At least 8 characters",
    autocomplete: "new-password",
});

export const offersPasskey = () => browserSupportsPasskeys() && authMethodsS.val.passkeyLoginEnabled;

// A cluster that requires a passkey gave the account no password, so the
// step cannot be skipped there.
export const passkeyStep = ({status, onDone, text}) => {
    const register = spinnerButton(withIcon(keyRoundIcon({class: "h-4 w-4"}), "Add a passkey"), async () => {
        status.val = "";
        try {
            await registerPasskey();
            onDone();
        } catch (e) {
            status.val = notice("error", "credentials-error", e?.name === "NotAllowedError"
                ? passkeyNotAllowedMessage("Passkey registration", e)
                : passkeyServerErrorMessage("Passkey registration", e));
        }
    }, authButtonClass, "button", null, {base: authButtonBase});
    register.dataset.testid = "passkey-register";
    return div({class: "flex flex-col gap-4"},
        notice("success", "credentials-ready", text || "You are signed in. A passkey lets you sign in with Touch ID, Windows Hello, or a security key instead of a password."),
        register,
        passwordRequired()
            ? p({class: "text-center text-sm"}, a({class: authLinkClass, "data-testid": "passkey-skip", onclick: onDone}, "Skip for now"))
            : p({class: "auth-hint text-center text-xs"}, "This cluster requires passkey sign-in."));
};

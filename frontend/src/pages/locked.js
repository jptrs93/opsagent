import van from "vanjs-core";
import {navigate} from "../lib/router.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {authButtonBase, authCard, authLinkClass, authSecondaryButtonClass, footerBand, footerText, notice, withIcon} from "../components/authCard.js";
import {offersPasskey} from "../components/credentialSteps.js";
import {capi} from "../capi/index.js";
import {clearLoginState, isLocked, loginS, setLoginFromResponse} from "../state/login.js";
import {loadAuthMethods} from "../state/authMethods.js";
import {registerPasskey} from "../state/account.js";
import {userRecovering} from "../lib/userLinks.js";
import {passkeyNotAllowedMessage, passkeyServerErrorMessage} from "../util/webauthn.js";
import {keyRoundIcon} from "../lib/icons.js";

const {a, div, p, span} = van.tags;

const POLL_MS = 4000;

// What a locked user sees in place of the dashboard: its account exists and
// a cluster admin has not approved it yet. The page asks for the account
// every few seconds and goes on once the user is active. A user who
// was rejected has no session any more and returns to the login page.
export function lockedPage() {
    const status = van.state("");
    const recovering = userRecovering(loginS.val);
    const name = loginS.val?.name || "";
    loadAuthMethods();

    const root = div();
    const timer = setInterval(async () => {
        if (!root.isConnected || !isLocked(loginS.val)) {
            clearInterval(timer);
            return;
        }
        try {
            // The account is asked, not the session: the auth routes share a
            // tight rate limit for each address.
            const account = await capi.getV1Account();
            if (Number(account.status || 0) !== Number(loginS.val?.status || 0)) setLoginFromResponse(await capi.getV1AuthCurrentSession());
        } catch {
            // A 401 has already ended the session and gone to the login page.
        }
    }, POLL_MS);

    const addPasskey = () => {
        const register = spinnerButton(withIcon(keyRoundIcon({class: "h-4 w-4"}), "Add a passkey"), async () => {
            status.val = "";
            try {
                await registerPasskey();
                status.val = notice("success", "locked-passkey-added", "Passkey added.");
            } catch (e) {
                status.val = notice("error", "locked-error", e?.name === "NotAllowedError"
                    ? passkeyNotAllowedMessage("Passkey registration", e)
                    : passkeyServerErrorMessage("Passkey registration", e));
            }
        }, authSecondaryButtonClass, "button", null, {base: authButtonBase});
        register.dataset.testid = "locked-passkey-register";
        return register;
    };

    van.add(root, authCard({
        title: "Awaiting approval",
        body: [
            () => status.val || "",
            div({class: "flex flex-col gap-3", "data-testid": "locked-page"},
                p({class: "text-sm text-gray-300"},
                    recovering ? "New credentials are set for " : "The account ", span({class: "font-medium text-gray-100", "data-testid": "locked-name"}, name),
                    recovering ? "." : " is created."),
                p({class: "text-sm text-gray-400"},
                    "A cluster admin has to approve it before it can use this cluster. This page goes on by itself once that is done.")),
            () => offersPasskey() ? addPasskey() : "",
        ],
        footer: () => footerBand(
            footerText("Not you? ", a({class: authLinkClass, "data-testid": "locked-sign-out", onclick: () => { clearLoginState(); navigate("/login", {replace: true}); }}, "Sign out")),
        ),
    }));
    return root;
}

import van from "vanjs-core";
import {navigate} from "../lib/router.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {authButtonBase, authButtonClass, authCard, authSecondaryButtonClass, authLinkClass, divider, fieldGroup, fieldInput, fieldRow, footerBand, footerText, notice, revealToggle, transportRow, withIcon} from "../components/authCard.js";
import {api} from "../browser/index.js";
import {setLoginFromResponse} from "../state/login.js";
import {authMethodsS, loadAuthMethods} from "../state/authMethods.js";
import {browserSupportsPasskeys, passkeyNotAllowedMessage, passkeyServerErrorMessage} from "../util/webauthn.js";
import {phraseInput} from "../components/credentialSteps.js";
import {normalizePhrase} from "../lib/accountCredentials.js";
import {keyRoundIcon} from "../lib/icons.js";

const {a, button, div, form, p, span} = van.tags;

export function loginPage() {
    const loginErr = van.state('');
    // One attempt at a time across both methods, so a slow failing phrase
    // request can never land after a passkey login and clear its session.
    const busy = van.state(false);
    loadAuthMethods();

    // Controls are built inside the reactive branch that mounts them. VanJS
    // drops bindings on DOM that stays disconnected for about a second, so
    // anything constructed up front and mounted after discovery would lose
    // its spinner and disabled state.
    const passkeySection = (available, secondary = false) => {
        if (!available) {
            return p({class: "auth-hint text-center text-sm"}, "Passkeys are not enabled on this server.");
        }
        if (!browserSupportsPasskeys()) {
            return p({class: "auth-aside px-3 py-2 text-center text-sm"}, "This browser does not support passkeys.");
        }
        const signIn = async () => {
            busy.val = true;
            loginErr.val = '';
            try {
                const response = await api.passkeyLogin();
                setLoginFromResponse(response);
                navigate("/");
            } catch (e) {
                loginErr.val = e?.name === 'NotAllowedError'
                    ? passkeyNotAllowedMessage('Passkey sign-in', e)
                    : passkeyServerErrorMessage('Passkey sign-in', e);
            } finally {
                busy.val = false;
            }
        };
        const button = spinnerButton(withIcon(keyRoundIcon({class: "h-4 w-4"}), "Sign in with passkey"), signIn,
            secondary ? authSecondaryButtonClass : authButtonClass, 'button', () => busy.val, {base: authButtonBase});
        button.dataset.testid = "login-passkey-button";
        return button;
    };

    const phraseForm = () => {
        const usernameInput = fieldInput({
            type: "text",
            "data-testid": "login-username-input",
            required: true,
            placeholder: "Username",
            autocomplete: "username",
        });
        const signingPhrase = phraseInput("login-phrase-input");
        const submit = spinnerButton("Sign in with phrase", null, authButtonClass, 'submit', () => busy.val, {base: authButtonBase});
        submit.dataset.testid = "login-phrase-button";
        return form(
            {
                class: "flex flex-col gap-4",
                onsubmit: async (e) => {
                    e.preventDefault();
                    if (busy.val) return;
                    busy.val = true;
                    submit.isSubmitting.val = true;
                    loginErr.val = '';
                    try {
                        const signingIn = api.keyLogin({username: usernameInput.value.trim(), phrase: normalizePhrase(signingPhrase.value)});
                        signingPhrase.value = '';
                        const response = await signingIn;
                        setLoginFromResponse(response);
                        navigate("/");
                    } catch (err) {
                        loginErr.val = err.reason === 2 ? 'Invalid username or signing phrase' : err.message || 'Sign-in failed.';
                    } finally {
                        submit.isSubmitting.val = false;
                        busy.val = false;
                    }
                },
            },
            fieldGroup(
                fieldRow("Username", usernameInput),
                fieldRow("Signing phrase", signingPhrase, revealToggle(signingPhrase))),
            p({class: "auth-hint text-center text-xs"}, "Your 12 words sign a fresh challenge locally. The phrase stays in this tab."),
            submit,
        );
    };

    const methodsSection = () => {
        const methods = authMethodsS.val;
        if (methods.status === 'loading') {
            return div({class: "flex animate-pulse flex-col gap-4"},
                div({class: "auth-skeleton-fields h-[86px]"}), div({class: "auth-skeleton h-10"}), div({class: "auth-skeleton h-10"}));
        }
        if (methods.status === 'error') {
            return div(
                {class: "flex flex-col gap-4"},
                notice("warning", "login-methods-error",
                    "Could not load the available sign-in methods: ", span({class: "font-mono text-xs"}, methods.error), " ",
                    button({type: "button", class: "auth-retry cursor-pointer underline underline-offset-2", onclick: () => loadAuthMethods()}, "Retry")),
                phraseForm(),
            );
        }
        if (!methods.passkeyLoginEnabled) return phraseForm();
        return div({class: "flex flex-col gap-5"}, passkeySection(true, true), divider("or"), phraseForm());
    };

    return authCard({
        title: "Sign in",
        body: [
            () => loginErr.val ? notice("error", "login-error", loginErr.val) : '',
            methodsSection,
        ],
        footer: () => footerBand(
            transportRow(),
            footerText("No cluster admin can sign in? ", a({class: authLinkClass, "data-testid": "login-root-key-link", onclick: () => navigate("/root-key")}, "Use the root phrase")),
        ),
    });
}

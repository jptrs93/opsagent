import van from "vanjs-core";
import {navigate} from "../lib/router.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {authButtonBase, authButtonClass, authCard, authLinkClass, fieldGroup, fieldInput, fieldRow, footerBand, footerText, notice, revealToggle} from "../components/authCard.js";
import {newPasswordInput, offersPasskey, passkeyStep, passwordRequired} from "../components/credentialSteps.js";
import {api} from "../browser/index.js";
import {loginS, setLoginFromResponse} from "../state/login.js";
import {authMethodsS, loadAuthMethods} from "../state/authMethods.js";
import {userLocked} from "../lib/userLinks.js";
import {lifeBuoyIcon, userPlusIcon} from "../lib/icons.js";

const {a, button, div, form, p, span} = van.tags;

// The root key page is the way in when no cluster admin can sign in: the
// root key creates a cluster admin, or sets new credentials for one. There
// is no root session. Signed admission uses the code locally. The older
// administrator list and recovery exchanges send the code to the primary.
export function rootKeyPage() {
    // rawVal: the route must not render again when this page signs a user in.
    if (loginS.rawVal) {
        queueMicrotask(() => navigate("/", {replace: true}));
        return div();
    }
    const status = van.state("");
    const phase = van.state("key");
    const admins = van.state([]);
    const selectedId = van.state(0);
    let rootKey = "";
    loadAuthMethods();

    const fail = (err, fallback) => { status.val = notice("error", "root-key-error", err?.message || fallback); };
    const finish = (response) => {
        rootKey = "";
        setLoginFromResponse(response);
        if (offersPasskey()) phase.val = "passkey";
        else navigate("/");
    };

    const submitForm = (label, testid, work, ...children) => {
        const submit = spinnerButton(label, null, authButtonClass, "submit", null, {base: authButtonBase});
        submit.dataset.testid = testid;
        return form({
            class: "flex flex-col gap-4",
            onsubmit: async (e) => {
                e.preventDefault();
                submit.isSubmitting.val = true;
                status.val = "";
                try {
                    await work();
                } catch (err) {
                    fail(err, "The request failed.");
                } finally {
                    submit.isSubmitting.val = false;
                }
            },
        }, ...children, submit);
    };

    const keyStep = () => {
        const keyInput = fieldInput({type: "password", "data-testid": "root-key-input", required: true, placeholder: "Root key", autocomplete: "off"});
        return submitForm("Continue", "root-key-continue", async () => {
            const key = keyInput.value.trim();
            const list = await api.rootAdmins({rootKey: key});
            rootKey = key;
            admins.val = list.items || [];
            phase.val = "choose";
        },
        p({class: "text-sm text-gray-400"},
            "The root key creates a cluster admin, or sets new credentials for one, when nobody can sign in. " +
            "The installer printed it, and a cluster admin replaces it under Settings."),
        fieldGroup(fieldRow("Root key", keyInput, revealToggle(keyInput))));
    };

    const choice = (icon, heading, text, onclick, testid, disabled = false) => button({
        type: "button",
        disabled,
        class: `auth-choice group flex w-full items-start gap-3 px-4 py-3 text-left transition-colors ${disabled ? "cursor-not-allowed opacity-50" : "cursor-pointer"}`,
        "data-testid": testid,
        onclick,
    },
    span({class: "auth-choice-icon mt-0.5 flex h-8 w-8 flex-none items-center justify-center transition-colors"}, icon),
    span({class: "min-w-0"},
        span({class: "block text-sm font-medium text-gray-100"}, heading),
        span({class: "mt-0.5 block text-xs leading-relaxed text-gray-400"}, text)));

    const chooseStep = () => div({class: "flex flex-col gap-3"},
        choice(userPlusIcon({class: "h-4 w-4"}), "Create a cluster admin",
            "A new user with the cluster_admin grant. You are signed in as that user.",
            () => { status.val = ""; phase.val = "create"; }, "root-key-choose-create"),
        choice(lifeBuoyIcon({class: "h-4 w-4"}), "Recover a cluster admin",
            admins.val.length
                ? "Set new credentials for a cluster admin. Its passkeys and sessions are dropped, and you are signed in as that user."
                : "This cluster has no cluster admin to recover.",
            () => { status.val = ""; phase.val = "recover"; }, "root-key-choose-recover", !admins.val.length));

    const back = () => p({class: "text-center text-sm"},
        a({class: authLinkClass, "data-testid": "root-key-back", onclick: () => { status.val = ""; phase.val = "choose"; }}, "Back"));

    const passwordRow = (testid) => {
        if (!passwordRequired()) return {row: "", value: () => undefined};
        const passwordInput = newPasswordInput(testid);
        return {row: fieldRow("Password", passwordInput, revealToggle(passwordInput)), value: () => passwordInput.value};
    };

    const createStep = () => {
        const nameInput = fieldInput({type: "text", "data-testid": "root-key-name-input", required: true, placeholder: "Choose a username", autocomplete: "username"});
        const password = passwordRow("root-key-password-input");
        return div({class: "flex flex-col gap-4"},
            submitForm("Create and sign in", "root-key-create", async () => {
                finish(await api.createRootAdmin({rootKey, name: nameInput.value.trim(), password: password.value()}));
            },
            fieldGroup(fieldRow("Username", nameInput), password.row)),
            back());
    };

    const recoverStep = () => {
        const password = passwordRow("root-key-password-input");
        const adminRow = (admin) => button({
            type: "button",
            class: () => `flex w-full cursor-pointer items-center gap-3 px-3 py-1.5 text-left text-[13px] ` +
                (selectedId.val === admin.userId ? "bg-brand/15 text-gray-100" : "text-gray-300 hover:bg-surface-hover"),
            "data-testid": `root-key-admin-${admin.userId}`,
            onclick: () => { selectedId.val = admin.userId; },
        },
        span({class: "min-w-0 flex-1 truncate"}, admin.name || `user ${admin.userId}`),
        userLocked(admin) ? span({class: "shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] uppercase tracking-wide text-amber-300"}, "locked") : "",
        span({class: "w-8 text-right tabular-nums text-gray-500"}, String(admin.userId)));
        return div({class: "flex flex-col gap-4"},
            submitForm("Set credentials and sign in", "root-key-recover", async () => {
                if (!selectedId.val) throw new Error("Choose the cluster admin to recover.");
                finish(await api.recoverRootAdmin({rootKey, userId: selectedId.val, password: password.value()}));
            },
            div({class: "app-scroll max-h-44 overflow-y-auto rounded-md border border-gray-700/60"}, ...admins.val.map(adminRow)),
            password.row ? fieldGroup(password.row) : ""),
            back());
    };

    const body = () => {
        switch (phase.val) {
            case "key": return div(keyStep(),
                () => authMethodsS.val.signedAdmin ? button({
                    type:"button", class:authLinkClass, "data-testid":"signed-admin",
                    onclick:()=>{status.val="";phase.val="signed";},
                },"Create a passkey administrator with a local root signature") : "");
            case "signed": {
                const name=fieldInput({type:"text",required:true,placeholder:"Administrator name",autocomplete:"username"});
                const key=fieldInput({type:"password",required:true,placeholder:"Root key",autocomplete:"off"});
                return div(submitForm("Create administrator", "signed-admin-create",async()=>{
                    await api.admitAdmin({rootKey:key.value,name:name.value.trim()});
                    key.value="";
                    navigate("/login");
                },p({class:"text-sm text-gray-400"},"This browser signs the new administrator and passkey. Then sign in with the passkey."),
                fieldGroup(fieldRow("Name",name),fieldRow("Root key",key,revealToggle(key)))),back());
            }
            case "choose": return chooseStep();
            case "create": return createStep();
            case "recover": return recoverStep();
            default: return passkeyStep({status, onDone: () => navigate("/")});
        }
    };

    return authCard({
        title: "Root key",
        body: [() => status.val || "", body],
        footer: () => footerBand(
            footerText("Have an account? ", a({class: authLinkClass, "data-testid": "root-key-back-to-login", onclick: () => navigate("/login")}, "Go to login")),
        ),
    });
}

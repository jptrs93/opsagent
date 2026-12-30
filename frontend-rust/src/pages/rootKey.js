import van from "vanjs-core";
import {navigate} from "../lib/router.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {authButtonBase, authButtonClass, authCard, authLinkClass, fieldGroup, fieldInput, fieldRow, footerBand, footerText, notice, revealToggle} from "../components/authCard.js";
import {credentialChoice} from "../components/credentialSteps.js";
import {signingPanel} from "../components/controlSigning.js";
import {api} from "../browser/index.js";
import {loginS} from "../state/login.js";
import {authMethodsS, loadAuthMethods} from "../state/authMethods.js";
import {userLocked} from "../lib/userLinks.js";
import {editIcon, lifeBuoyIcon, userPlusIcon} from "../lib/icons.js";

const {a, button, div, form, p, span} = van.tags;

// The root page is the way in when no cluster admin can sign in: a signer of
// the root creates a cluster admin, or sets new credentials for one. There
// is no root session. The browser signs both the lookup and the write. A
// root with a threshold above one gets the write as a file, which the other
// signers sign here and the last one submits. A decision file is signed and
// submitted the same way.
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
    const fileS = van.state(null);
    let rootKey = "";
    let tenant;
    loadAuthMethods();

    const fail = (err, fallback) => { status.val = notice("error", "root-key-error", err?.message || fallback); };
    const finish = () => {
        rootKey = "";
        admins.val = [];
        navigate("/login", {replace: true});
    };
    // A root with a threshold of one has written. A higher threshold gives
    // the write with the signature of this phrase.
    const written = (file) => {
        if (!file) return finish();
        fileS.val = file;
        status.val = notice("success", "root-key-file", "The write has the signature of this phrase. Download it for the other signers.");
        phase.val = "sign";
    };

    const submitForm = (label, testid, work, ...children) => {
        const submit = spinnerButton(label, null, authButtonClass, "submit", null, {base: authButtonBase});
        submit.dataset.testid = testid;
        return form({
            class: "flex flex-col gap-4",
            onsubmit: async (e) => {
                e.preventDefault();
                if (submit.isSubmitting.val) return;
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
        const keyInput = fieldInput({type: "password", "data-testid": "root-key-input", required: true, placeholder: "24 words", autocomplete: "off"});
        return submitForm("Continue", "root-key-continue", async () => {
            const key = keyInput.value.trim();
            const list = await api.rootAdmins({rootKey: key});
            rootKey = key;
            keyInput.value = "";
            tenant = list.tenant;
            admins.val = list.items || [];
            phase.val = "choose";
        },
        p({class: "text-sm text-gray-400"},
            "The root phrase creates a cluster admin, sets new credentials for one, or signs a decision or a write of the root. " +
            "This browser signs locally. The phrase stays in this tab."),
        fieldGroup(fieldRow("Root phrase", keyInput, revealToggle(keyInput))));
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
            "Give a new user the cluster_admin grant. Sign in separately with the new key.",
            () => { status.val = ""; phase.val = "create"; }, "root-key-choose-create"),
        choice(lifeBuoyIcon({class: "h-4 w-4"}), "Recover a cluster admin",
            admins.val.length
                ? "Replace the administrator’s signing keys and end their current sessions."
                : "This cluster has no cluster admin to recover.",
            () => { status.val = ""; phase.val = "recover"; }, "root-key-choose-recover", !admins.val.length),
        choice(editIcon({class: "h-4 w-4"}), "Sign a decision or a write",
            "Open a decision file or a root write file, add the signature of this phrase, download it or submit it.",
            () => { status.val = ""; phase.val = "sign"; }, "root-key-choose-sign"));

    const back = () => p({class: "text-center text-sm"},
        a({class: authLinkClass, "data-testid": "root-key-back", onclick: () => { status.val = ""; phase.val = "choose"; }}, "Back"));

    const createStep = () => {
        const nameInput = fieldInput({type: "text", "data-testid": "root-key-name-input", required: true, placeholder: "Choose a username", autocomplete: "username"});
        const choice = credentialChoice(authMethodsS.val);
        return div({class: "flex flex-col gap-4"},
            submitForm("Create administrator", "root-key-create", async () => {
                written(await api.admitAdmin({rootKey, tenant, name: nameInput.value.trim(), kind: choice.kind()}));
            }, fieldGroup(fieldRow("Username", nameInput)), choice.node),
            back());
    };

    const recoverStep = () => {
        const choice = credentialChoice(authMethodsS.val);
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
            submitForm("Recover administrator", "root-key-recover", async () => {
                const admin = admins.val.find(a => a.userId === selectedId.val);
                if (!admin) throw new Error("Choose the cluster admin to recover.");
                written(await api.recoverRootAdmin({rootKey, tenant, admin, kind: choice.kind()}));
            },
            div({class: "app-scroll max-h-44 overflow-y-auto rounded-md border border-gray-700/60"}, ...admins.val.map(adminRow)),
            choice.node),
            back());
    };

    const signStep = () => div({class: "flex flex-col gap-4"},
        signingPanel({phrase: () => rootKey, tenant: () => tenant, fileS}),
        back());

    const body = () => {
        switch (phase.val) {
            case "key": return keyStep();
            case "choose": return chooseStep();
            case "create": return createStep();
            case "recover": return recoverStep();
            case "sign": return signStep();
        }
    };

    return authCard({
        title: "Root phrase",
        body: [() => status.val || "", body],
        footer: () => footerBand(
            footerText("Have an account? ", a({class: authLinkClass, "data-testid": "root-key-back-to-login", onclick: () => navigate("/login")}, "Go to login")),
        ),
    });
}

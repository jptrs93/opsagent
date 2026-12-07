import van from "vanjs-core";
import "/src/state/theme.js";
import {capi} from "/src/capi/index.js";
import "/src/state/deployments.js";
import {loginS} from "/src/state/login.js";
import {currentPath} from "/src/lib/router.js";
import {dashboard} from "/src/pages/dashboard.js";
import {loginPage} from "/src/pages/login.js";
import {rootKeyPage} from "/src/pages/rootKey.js";
import {linkLandingPage} from "/src/pages/linkLanding.js";
import {lockedPage} from "/src/pages/locked.js";
import {CURRENT_SESSION_ID, SIGNED_IN_USER} from "./data.js";
import {installServer} from "./server.js";

const {a, button, div, span} = van.tags;

const params = new URLSearchParams(location.search);
const view = params.get("view") || "app";
const fixtureUrl = location.pathname + location.search + location.hash;

const {store, unmocked} = installServer(capi);
window.__fixture = {store, unmocked, view};

const defaults = {
    opsagent_status_hidden_spaces: "[]",
    opsagent_status_hidden_states: "[]",
    opendeploySecretsExplorerView: JSON.stringify({expanded: ["space:1", "space:2", "space:3", "space:4", "dir:1", "dir:2", "dir:3", "dir:5", "dir:7", "dir:8"]}),
    opendeployAssetsExplorerView: JSON.stringify({expanded: ["space:1", "space:2", "space:3", "space:4", "dir:1", "dir:3", "dir:4", "dir:5"]}),
};
defaults.opsagent_agent_link_tokens = JSON.stringify({1: {1: "ai_1.Zm9yLXRoZS1maXh0dXJlLW9ubHktbm90LWEtcmVhbC10b2tlbg"}});
for (const [key, value] of Object.entries(defaults)) {
    try { if (localStorage.getItem(key) == null) localStorage.setItem(key, value); } catch {}
}

// The pages navigate with the app router; the fixture keeps its own URL so a
// reload lands back here instead of on the real app.
van.derive(() => {
    currentPath.val;
    if (location.pathname + location.search + location.hash !== fixtureUrl) history.replaceState(null, "", fixtureUrl);
});

const signIn = () => {
    loginS.val = {token: "fixture-0-1", userId: SIGNED_IN_USER, name: "joss", expiry: new Date(Date.now() + 6 * 864e5), status: 1, sessionId: CURRENT_SESSION_ID};
};

const views = {
    app: () => { signIn(); return () => loginS.val ? dashboard() : loginPage(); },
    login: () => () => loginS.val ? dashboard() : loginPage(),
    rootKey: () => rootKeyPage(),
    invite: () => linkLandingPage("invite", "i_1.fixture0e1f04b7d2a9c3"),
    recover: () => linkLandingPage("recovery", "r_1.fixture0e1f04b7d2a9c3"),
    locked: () => {
        loginS.val = {token: "fixture-0-7", userId: 7, name: "nina", expiry: new Date(Date.now() + 6 * 864e5), status: 2, sessionId: "us_locked_fixture"};
        return lockedPage();
    },
};

const chrome = () => {
    if (params.get("chrome") === "0") return "";
    const open = van.state(false);
    const link = (key) => a({href: `?view=${key}`, class: `px-2 py-0.5 rounded ${key === view ? "bg-white/15 text-white" : "text-gray-400 hover:text-gray-100"}`}, key);
    return div({class: "fixed top-1 right-1 z-[90] flex items-center gap-1 rounded border border-gray-700 bg-gray-900/90 px-1 py-0.5 text-[11px] shadow-lg"},
        () => open.val ? span({class: "flex items-center gap-0.5"}, ...Object.keys(views).map(link)) : "",
        button({type: "button", class: "px-1.5 text-gray-400 hover:text-gray-100 cursor-pointer", title: "Fixture views", onclick: () => { open.val = !open.val; }},
            () => open.val ? "×" : "fixture"));
};

van.add(document.body, (views[view] || views.app)(), chrome());

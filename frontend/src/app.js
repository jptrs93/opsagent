import van from "vanjs-core";
import "./state/theme.js";
import {loginPage} from "./pages/login.js";
import {rootKeyPage} from "./pages/rootKey.js";
import {linkLandingPage} from "./pages/linkLanding.js";
import {lockedPage} from "./pages/locked.js";
import {dashboard} from "./pages/dashboard.js";
import "./state/deployments.js";
import {clearLoginState, initLoginState, isLocked, loginS, setLoginFromResponse} from "./state/login.js";
import {currentPath, navigate} from "./lib/router.js";
import {capi} from "./capi/index.js";

// The pages that sign a user in themselves are matched before the session is
// read, so they stay as they are when the session changes under them.
function renderRoute() {
    const path = currentPath.val;
    const link = /^\/(invite|recover)\/([^/]+)$/.exec(path);
    if (link) return linkLandingPage(link[1] === "recover" ? "recovery" : "invite", decodeURIComponent(link[2]));
    if (path === "/root-key") return rootKeyPage();
    if (path === "/") return isLocked(loginS.val) ? lockedPage() : dashboard();
    return loginPage();
}

if (!window.__opsagentAppInited) {
    window.__opsagentAppInited = true;
    initLoginState().then(async () => {
        if (loginS.val) {
            try {
                const response = await capi.getV1AuthCurrentSession();
                setLoginFromResponse(response);
            } catch (e) {
                console.log(`error validating session, clearing: ${e}`);
                clearLoginState();
            }
        }
        if (window.location.pathname === "/" && !loginS.val) {
            navigate("/login", {replace: true});
        }
        van.add(document.body, renderRoute);
    });
}

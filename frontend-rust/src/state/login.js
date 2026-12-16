import van from "vanjs-core";
import {initialSession, signOut} from "../browser/index.js";
import {navigate} from "../lib/router.js";

// Keep only presentation fields in the view. Rust owns the credential
// and reconstructs the session from the server on a new connection.
export const loginS = van.state(null);
const handlers = new Set();
let expiryTimer;

export async function initLoginState() {
    try {
        const session = await initialSession();
        if (session) setLoginFromResponse(session);
    } catch (error) {
        if (error.reason === 2 || error.reason === 5) clearLoginState();
        else console.error("Could not resume session", error);
    }
}

export function onLogout(handler) {
    handlers.add(handler);
    return () => handlers.delete(handler);
}

export function clearLoginState() {
    clearTimeout(expiryTimer);
    signOut();
    for (const handler of handlers) handler();
    loginS.val = null;
}

export function setLoginFromResponse({userId, name, expiry, status, sessionId, clusterAdmin, signing}) {
    clearTimeout(expiryTimer);
    loginS.val = {userId, name, expiry, status, sessionId, clusterAdmin, signedWrites: Boolean(signing)};
    const check = () => {
        const remaining = expiry.getTime() - Date.now();
        if (remaining <= 0) {
            clearLoginState();
            navigate("/login", {replace: true});
        } else {
            expiryTimer = setTimeout(check, Math.min(remaining, 2147483647));
        }
    };
    check();
}

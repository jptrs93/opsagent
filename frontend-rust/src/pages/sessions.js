import van from "vanjs-core";
import {api} from "../browser/index.js";
import {revokeLink} from "../state/write.js";
import {AGENT_SESSION_INVITE} from "../state/tree.js";
import {agentSessionInvitesS, agentSessionsS, userSessionsS} from "../state/deployments.js";
import {loginS, signOutCurrent} from "../state/login.js";
import {plusIcon} from "../lib/icons.js";
import {formatHistoryTime} from "../lib/date.js";
import {
    agentLinkName, agentLinkStatus, agentLinkUses, sessionLinkName,
} from "../lib/agentLinks.js";
import {
    orderSessions,
    sessionExpiresAt,
    sessionPending,
    sessionStatus,
    sessionStoppable,
} from "../lib/agentSessions.js";
import {LINK_REVOKED} from "../lib/userLinks.js";
import {
    signingKeyExpiresAt, signingKeyStatus, summarizeUserAgent, userSessionExpiresAt, userSessionLive, userSessionStatus,
} from "../lib/userSessions.js";
import {tabButton, tabStrip} from "../components/tabs.js";
import {denseTable, emptyRow, errorLine, rowAction, rowActions, sectionButton, sectionHead, statusCell, tdCell, thCell} from "../components/accessTable.js";
import {agentLinkOverlay} from "../components/agentLinkOverlay.js";
import {confirmOverlay} from "../components/nodeInviteOverlay.js";

const {div, span, tr} = van.tags;

function agentSessionsTab() {
    const error = van.state("");
    const busyID = van.state("");
    const overlay = van.state(null);
    const closeOverlay = () => { overlay.val = null; };

    const run = async (id, fn) => {
        busyID.val = id;
        error.val = "";
        try {
            await fn();
        } catch (e) {
            error.val = e.message || "Request failed";
        } finally {
            busyID.val = "";
        }
    };

    const approve = (session) => run(session.id, () => api.approveAgentSession({sessionId: session.id}));
    const stop = (session) => run(session.id, () => api.revokeAgentSession({sessionId: session.id}));

    const row = (session) => {
        const pending = sessionPending(session);
        const status = sessionStatus(session);
        const stoppable = sessionStoppable(session);
        const busy = () => busyID.val === session.id;
        return tr(
            {class: `access-tr ${pending ? "access-tr-pending" : ""}`},
            tdCell("whitespace-nowrap text-gray-300 tabular-nums", formatHistoryTime(session.createdAt)),
            statusCell(status,
                status.label === "Active" ? `Active until ${formatHistoryTime(sessionExpiresAt(session))}` : status.label),
            tdCell("whitespace-nowrap font-mono",
                pending
                    ? span({class: "rounded bg-code px-1.5 py-0.5 text-gray-100"}, session.approvalCode || "")
                    : span({class: "text-gray-600"}, "—")),
            tdCell("whitespace-nowrap font-mono text-gray-500", session.requestingAddress || "unknown"),
            tdCell("whitespace-nowrap text-gray-400", session.signingKeyId ? `Agent #${session.signingKeyId}` : "—"),
            tdCell("whitespace-nowrap text-gray-400",
                session.invite
                    ? sessionLinkName(session, agentSessionInvitesS.val)
                    : span({class: "text-gray-600"}, "—")),
            tdCell("w-px",
                rowActions(
                    pending ? rowAction({
                        label: "Approve",
                        title: "Approve the agent’s signing key and let it activate its read session",
                        tone: "access-action-primary",
                        disabled: busy,
                        onclick: () => { void approve(session); },
                    }) : "",
                    stoppable ? rowAction({
                        label: pending ? "Reject" : "Revoke",
                        name: pending ? "Reject this request" : "Revoke this read session",
                        tone: "access-action-danger",
                        disabled: busy,
                        onclick: () => { void stop(session); },
                    }) : "",
                )),
        );
    };

    const openLink = existing => {
        overlay.val = agentLinkOverlay({userId: loginS.val?.userId || 0, onClose: closeOverlay, existing});
    };

    const linkRow = (link) => {
        const status = agentLinkStatus(link);
        const name = agentLinkName(link);
        const revoke = () => {
            overlay.val = confirmOverlay({
                title: `Revoke the agent link ${name}`,
                body: `Revoke the agent link ${name}? All copies stop accepting new requests. Existing sessions and pending requests are unaffected.`,
                confirmLabel: "Revoke",
                testid: "agent-link-revoke-overlay",
                onConfirm: () => revokeLink(AGENT_SESSION_INVITE, link.id),
                onClose: closeOverlay,
            });
        };
        return tr(
            {class: "access-tr", "data-testid": `agent-link-row-${link.id}`},
            tdCell(`whitespace-nowrap ${link.label ? "text-gray-300" : "text-gray-500"}`, name),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(link.createdAt)),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", span({"data-testid": `agent-link-uses-${link.id}`}, agentLinkUses(link))),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(link.expiresAt)),
            statusCell(status, span({"data-testid": `agent-link-status-${link.id}`}, status.label)),
            tdCell("w-px",
                rowActions(
                    status.open ? rowAction({
                        label: "Copy",
                        name: `Copy a new prompt or URL for ${name}`,
                        testid: `agent-link-copy-${link.id}`,
                        onclick: () => openLink(link),
                    }) : "",
                    link.status === LINK_REVOKED ? "" : rowAction({
                        label: "Revoke",
                        name: `Revoke the agent link ${name}`,
                        tone: "access-action-danger",
                        onclick: revoke,
                    }))),
        );
    };

    return div(
        {class: "flex flex-1 min-h-0 flex-col"},
        sectionHead("Agent links",
            "Give an agent a link to request a session on your behalf. Choose Copy to make a fresh prompt or URL. Each copy can be reused within the shared request limit, and you must approve each session.", "",
            sectionButton("New agent link", () => openLink(), "agent-link-open", plusIcon({class: "w-3.5 h-3.5"}))),
        () => {
            const links = agentSessionInvitesS.val;
            return div(
                {class: "app-scroll max-h-44 flex-none overflow-y-auto", "data-testid": "agent-link-list"},
                denseTable(
                    [thCell("Link"), thCell("Created"), thCell("Requests"), thCell("Expires"), thCell("Status"), thCell("", "w-px")],
                    links.length ? links.map(linkRow) : [emptyRow(6, "No agent links yet")],
                ),
            );
        },
        sectionHead("Sessions",
            "Approve a request only if its code matches the one your agent shows. Revoking a session ends read access. Revoke its signing key separately under Signing keys.",
            "mt-5 border-t border-gray-800"),
        errorLine(error, "agent-session-error"),
        () => {
            const ordered = orderSessions(agentSessionsS.val);
            return div(
                {class: "app-scroll flex-1 min-h-0 overflow-y-auto", "data-testid": "agent-session-list"},
                denseTable(
                    [thCell("Started"), thCell("Status"), thCell("Approval code"), thCell("IP address"), thCell("Signing key"), thCell("Link"), thCell("", "w-px")],
                    ordered.length ? ordered.map(row) : [emptyRow(7, "No sessions yet")],
                ),
            );
        },
        () => overlay.val || "",
    );
}

function userSessionsTab() {
    const busyID = van.state("");
    const error = van.state("");
    const isCurrent = (session) => session.id === loginS.val?.sessionId;

    const revoke = async (session) => {
        busyID.val = session.id;
        error.val = "";
        try {
            if (isCurrent(session)) await signOutCurrent();
            else await api.revokeSession({sessionId: session.id});
        } catch (e) {
            error.val = e.message || "Request failed";
        } finally {
            busyID.val = "";
        }
    };

    const row = (session) => {
        const status = userSessionStatus(session);
        const live = userSessionLive(session);
        const current = isCurrent(session);
        return tr(
            {class: "access-tr"},
            tdCell("whitespace-nowrap text-gray-300 tabular-nums", formatHistoryTime(session.createdAt)),
            statusCell(status, status.label),
            tdCell("whitespace-nowrap text-gray-300",
                summarizeUserAgent(session.userAgent),
                current
                    ? span({class: "ml-2 rounded bg-brand/15 px-1.5 py-px text-[10px] font-medium text-blue-300"}, "This browser")
                    : ""),
            tdCell("whitespace-nowrap font-mono text-gray-500", session.requestingAddress || "unknown"),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(userSessionExpiresAt(session))),
            tdCell("w-px",
                rowActions(
                    live ? rowAction({
                        label: current ? "Sign out" : "Revoke",
                        name: current ? "Sign out this browser" : "Revoke this session",
                        tone: "access-action-danger",
                        disabled: () => busyID.val === session.id,
                        onclick: () => { void revoke(session); },
                    }) : "",
                )),
        );
    };

    return div(
        {class: "flex flex-1 min-h-0 flex-col"},
        sectionHead("Read sessions",
            "Revoking a session ends its read access. Signing out also tries to revoke this tab’s signing key. Manage other keys under Signing keys."),
        errorLine(error, "user-session-error"),
        () => div(
            {class: "app-scroll flex-1 min-h-0 overflow-y-auto", "data-testid": "user-session-list"},
            denseTable(
                [thCell("Signed in"), thCell("Status"), thCell("Device"), thCell("IP address"),
                    thCell("Expires"), thCell("", "w-px")],
                userSessionsS.val.length ? userSessionsS.val.map(row) : [emptyRow(6, "No sessions yet")],
            ),
        ),
    );
}

function signingKeysTab() {
    const keys = van.state(null);
    const busy = van.state(false);
    const error = van.state("");

    const load = async (revoke) => {
        if (busy.rawVal) return;
        busy.val = true;
        error.val = "";
        try {
            if (revoke) await api.revokeSigningKey(revoke);
            keys.val = await api.signingKeys();
        } catch (e) {
            error.val = e.message || "Could not load signing keys";
        } finally {
            busy.val = false;
        }
    };
    void load();

    const row = key => {
        const label = `${key.agent ? "Agent" : "User"} #${key.id}`;
        const status = signingKeyStatus(key);
        return tr(
            {class: "access-tr"},
            tdCell("whitespace-nowrap text-gray-300", label,
                key.current
                    ? span({class: "ml-2 rounded bg-brand/15 px-1.5 py-px text-[10px] font-medium text-blue-300"}, "This tab")
                    : ""),
            statusCell(status, status.label),
            tdCell("whitespace-nowrap text-gray-400", key.userKeyId ? `User key #${key.userKeyId}` : "Trusted leader"),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(key.acceptedAt)),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(signingKeyExpiresAt(key))),
            tdCell("w-px", rowActions(rowAction({
                label: "Revoke",
                name: `Revoke signing key ${label}`,
                tone: "access-action-danger",
                disabled: () => busy.val,
                onclick: () => { void load(key); },
            }))),
        );
    };

    return div(
        {class: "flex flex-1 min-h-0 flex-col"},
        sectionHead("Temporary signing keys",
            "Revoking a key ends its signing authority. Read sessions stay open and must be revoked separately.",
            "", sectionButton("Refresh", () => { void load(); }, "signing-keys-refresh")),
        errorLine(error, "signing-keys-error"),
        () => div(
            {class: "app-scroll flex-1 min-h-0 overflow-y-auto", "data-testid": "signing-key-list"},
            denseTable(
                [thCell("Key"), thCell("Status"), thCell("Approved by"), thCell("Accepted"), thCell("Expires"), thCell("", "w-px")],
                keys.val?.length ? keys.val.map(row) : [emptyRow(6, busy.val ? "Loading…" : error.val ? "Keys unavailable" : "No live signing keys")],
            ),
        ),
    );
}

export function sessionsPage() {
    const tab = van.state("agent");

    return div(
        {class: "page"},
        tabStrip({label: "Sessions"},
            tabButton({id: "agent", activeTab: tab, title: "Agent sessions", testid: "sessions-tab-agent", count: () => String(agentSessionsS.val.length)}),
            tabButton({id: "user", activeTab: tab, title: "User sessions", testid: "sessions-tab-user", count: () => String(userSessionsS.val.length)}),
            tabButton({id: "keys", activeTab: tab, title: "Signing keys", testid: "sessions-tab-keys"}),
        ),
        // The tab body is a flex column, not a scroller: each tab owns its
        // own scrolling list so the table header stays fixed.
        div(
            {class: "page-body flex flex-col overflow-hidden"},
            () => tab.val === "agent" ? agentSessionsTab() : tab.val === "user" ? userSessionsTab() : signingKeysTab(),
        ),
    );
}

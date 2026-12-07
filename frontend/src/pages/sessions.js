import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {approveAgentSession, revokeLink} from "../state/write.js";
import {AGENT_SESSION_INVITE} from "../state/tree.js";
import {agentSessionInvitesS, agentSessionsS, userSessionsS} from "../state/deployments.js";
import {clearLoginState, loginS} from "../state/login.js";
import {plusIcon} from "../lib/icons.js";
import {formatHistoryTime} from "../lib/date.js";
import {
    agentLinkInstructionsUrl, agentLinkName, agentLinkPrompt, agentLinkStatus, agentLinkUses, pruneAgentLinkTokens, sessionLinkName,
} from "../lib/agentLinks.js";
import {
    orderSessions,
    sessionExpiresAt,
    sessionPending,
    sessionStatus,
    sessionStoppable,
} from "../lib/agentSessions.js";
import {userSessionLive, userSessionStatus, summarizeUserAgent} from "../lib/userSessions.js";
import {tabButton, tabStrip} from "../components/tabs.js";
import {agentLinkOverlay, browserStorage} from "../components/agentLinkOverlay.js";
import {confirmOverlay} from "../components/nodeInviteOverlay.js";

const {button, div, p, span, table, tbody, td, th, thead, tr} = van.tags;

// Header cells stick to the top of the scrolling list, so they need an opaque
// background and an inset shadow in place of a bottom border, which a sticky
// cell in a border-separate table drops (styles/access.css).
const thCell = (label, extra = "") => th({class: `access-th ${extra}`}, label);
const tdCell = (extra, ...children) => td({class: `access-td ${extra}`}, ...children);

const statusCell = (status, text) => tdCell(`whitespace-nowrap ${status.tone}`,
    span({class: "inline-flex items-center gap-1.5"},
        span({class: "access-status-dot h-1.5 w-1.5 flex-none rounded-full bg-current"}),
        span({class: status.tone === "text-green-400" ? "access-status-ok" : ""}, text)));

const denseTable = (headers, bodyRows) => table(
    {class: "w-full border-separate border-spacing-0 text-xs"},
    thead(tr(...headers)),
    tbody(...bodyRows),
);

const emptyRow = (colCount, text) => tr(
    td({class: "access-td text-gray-500", colspan: colCount},
        div({class: "flex h-8 items-center justify-center text-xs"}, text)));

const rowAction = ({label, name = label, title = name, tone, disabled, onclick}) => button({
    type: "button",
    class: `access-action ${tone}`,
    disabled,
    title,
    "aria-label": name,
    onclick,
}, label);

// A row action that copies a text and says so for a moment.
const copyAction = ({label, name, text, testid}) => {
    const copied = van.state(false);
    return button({
        type: "button",
        class: "access-action access-action-quiet",
        title: name,
        "aria-label": name,
        "data-testid": testid,
        onclick: async () => {
            try { await navigator.clipboard.writeText(text); } catch {}
            copied.val = true;
            setTimeout(() => { copied.val = false; }, 1500);
        },
    }, () => copied.val ? "Copied" : label);
};

const sectionHead = (title, text, extra = "", ...actions) => div(
    {class: `flex flex-none items-start justify-between gap-3 px-2 pt-2 pb-4 slate:px-3 slate:pt-3 slate:pb-5 graphite:px-3 graphite:pt-2.5 graphite:pb-5 ${extra}`},
    div({class: "flex min-w-0 max-w-3xl flex-col gap-1"},
        span({class: "text-xs font-semibold text-gray-200"}, title),
        p({class: "text-xs leading-relaxed text-gray-400"}, text)),
    ...actions);

const errorLine = (error, testId) => () => error.val
    ? p({class: "px-2 pt-1.5 text-xs text-red-400 slate:px-3 graphite:px-3", "data-testid": testId}, error.val)
    : "";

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

    const approve = (session) => run(session.id, () => approveAgentSession(session.id));
    const stop = (session) => run(session.id, () => capi.postV1AgentSessionsRevoke({sessionId: session.sessionId}));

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
            tdCell("whitespace-nowrap text-gray-400",
                session.invite
                    ? sessionLinkName(session, agentSessionInvitesS.val)
                    : span({class: "text-gray-600"}, "—")),
            tdCell("w-px",
                div({class: "flex items-center justify-end gap-1.5"},
                    pending ? rowAction({
                        label: "Approve",
                        title: "Approve this request and let the agent collect its token",
                        tone: "access-action-primary",
                        disabled: busy,
                        onclick: () => { void approve(session); },
                    }) : "",
                    stoppable ? rowAction({
                        label: pending ? "Reject" : "Revoke",
                        name: pending ? "Reject this request" : "Revoke this session",
                        tone: "access-action-danger",
                        disabled: busy,
                        onclick: () => { void stop(session); },
                    }) : "",
                )),
        );
    };

    // The tokens this browser holds are read again once it has made a link.
    const made = van.state(0);
    const userId = () => loginS.val?.userId || 0;
    const openLink = () => {
        overlay.val = agentLinkOverlay({userId: userId(), onClose: closeOverlay, onCreated: () => { made.val++; }});
    };

    const linkRow = (link, token) => {
        const status = agentLinkStatus(link);
        const name = agentLinkName(link);
        const url = token && status.open ? agentLinkInstructionsUrl(window.location.origin, token) : "";
        const revoke = () => {
            overlay.val = confirmOverlay({
                title: `Revoke the agent link ${name}`,
                body: `Revoke the agent link ${name}? An agent can no longer ask for a session with it. The sessions it was used for, and the requests that wait, are not changed.`,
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
                div({class: "flex items-center justify-end gap-1.5"},
                    url ? copyAction({
                        label: "Copy prompt",
                        name: `Copy the agent link ${name} with a prompt for the agent`,
                        text: agentLinkPrompt(url),
                        testid: `agent-link-copy-prompt-${link.id}`,
                    }) : "",
                    url ? copyAction({
                        label: "Copy link",
                        name: `Copy the agent link ${name}`,
                        text: url,
                        testid: `agent-link-copy-url-${link.id}`,
                    }) : "",
                    link.revokedAt ? "" : rowAction({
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
            "Give a link to your agent and it can request a session to act on the cluster on your behalf. You can reuse the same link for many session requests. Only revoke it if you worry it has leaked. Every session must be approved by you after it is requested.", "",
            button({
                type: "button", "data-testid": "agent-link-open",
                class: "access-toolbar-button access-toolbar-primary flex-none",
                onclick: openLink,
            }, plusIcon({class: "w-3.5 h-3.5"}), "New agent link")),
        () => {
            made.val;
            const links = agentSessionInvitesS.val;
            const tokens = pruneAgentLinkTokens(browserStorage(), userId(), links);
            return div(
                {class: "app-scroll max-h-44 flex-none overflow-y-auto", "data-testid": "agent-link-list"},
                denseTable(
                    [thCell("Link"), thCell("Created"), thCell("Requests"), thCell("Expires"), thCell("Status"), thCell("", "w-px")],
                    links.length ? links.map((link) => linkRow(link, tokens[Number(link.id)])) : [emptyRow(6, "No agent links yet")],
                ),
            );
        },
        sectionHead("Sessions",
            "Each request waits here for your approval. Approve it when its code is the one your agent shows.",
            "mt-5 border-t border-gray-800"),
        errorLine(error, "agent-session-error"),
        () => {
            const ordered = orderSessions(agentSessionsS.val);
            return div(
                {class: "app-scroll flex-1 min-h-0 overflow-y-auto", "data-testid": "agent-session-list"},
                denseTable(
                    [thCell("Started"), thCell("Status"), thCell("Approval code"), thCell("IP address"), thCell("Link"), thCell("", "w-px")],
                    ordered.length ? ordered.map(row) : [emptyRow(6, "No sessions yet")],
                ),
            );
        },
        () => overlay.val || "",
    );
}

function userSessionsTab() {
    const busyID = van.state("");
    const error = van.state("");
    const isCurrent = (session) => session.sessionId === (loginS.val?.sessionId || "");

    const revoke = async (session) => {
        busyID.val = session.id;
        error.val = "";
        try {
            await capi.postV1UserSessionsRevoke({sessionId: session.sessionId});
            if (isCurrent(session)) clearLoginState();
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
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(session.expiresAt)),
            tdCell("w-px",
                div({class: "flex items-center justify-end"},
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

export function sessionsPage() {
    const tab = van.state("agent");

    return div(
        {class: "page"},
        tabStrip({label: "Sessions"},
            tabButton({id: "agent", activeTab: tab, title: "Agent sessions", testid: "sessions-tab-agent", count: () => String(agentSessionsS.val.length)}),
            tabButton({id: "user", activeTab: tab, title: "User sessions", testid: "sessions-tab-user", count: () => String(userSessionsS.val.length)}),
        ),
        // The tab body is a flex column, not a scroller: each tab owns its
        // own scrolling list so the table header stays fixed.
        div(
            {class: "page-body flex flex-col overflow-hidden"},
            () => tab.val === "agent" ? agentSessionsTab() : userSessionsTab(),
        ),
    );
}

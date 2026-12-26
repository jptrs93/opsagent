// The dialog of the Sessions page that makes an agent link: an agent session
// invite of the user who is signed in. It is built from the pieces of the
// user link dialogs.
import van from "vanjs-core";
import {api} from "../browser/index.js";
import {AGENT_SESSION_INVITE} from "../state/tree.js";
import {create, created as createdId, write} from "../state/write.js";
import {
    DEFAULT_AGENT_LINK_DAYS, DEFAULT_AGENT_LINK_REQUESTS, MAX_AGENT_LINK_DAYS, agentLinkEntity, agentLinkInstructionsUrl, agentLinkPrompt, agentLinkRequest,
} from "../lib/agentLinks.js";
import {MAX_LINK_USES} from "../lib/userLinks.js";
import {formatDate} from "../lib/date.js";
import {actionButton, actionRow, copyButton, field, frame, notice, numberField, quietButton, runner, section} from "./userLinks.js";

const {code, div, input, p, span} = van.tags;

const createdPanel = ({created, onClose}) => {
    const url = agentLinkInstructionsUrl(window.location.origin, created.token);
    const prompt = agentLinkPrompt(url);
    const showPrompt = van.state(false);
    return div({class: "flex flex-col gap-4"},
        notice("ok", "An agent given this link can ask for a session. Each request still waits on this page until you approve it."),
        div({class: "flex flex-col gap-1.5"},
            div({class: "flex items-center justify-between gap-2"},
                span({class: "auth-label"}, "Give this to an agent"),
                div({class: "flex items-center gap-1.5"},
                    copyButton(prompt, "agent-link-prompt-copy", "Copy prompt", () => { showPrompt.val = true; }),
                    copyButton(url, "agent-link-url-copy", "Copy link"))),
            code({class: "block select-all whitespace-pre-wrap break-all rounded bg-code p-3 text-xs text-gray-200", "data-testid": "agent-link-url"}, url),
            () => showPrompt.val ? code({class: "block select-all whitespace-pre-wrap break-words rounded bg-code p-3 text-xs text-gray-200", "data-testid": "agent-link-prompt"}, prompt) : "",
            p({class: "text-[11px] text-gray-500"},
                `All copies share the request limit and expire on ${formatDate(created.expiresAt)}. Revoking the link disables every copy.`)),
        actionRow(actionButton("Done", onClose, {primary: true, testid: "agent-link-done"})));
};

// An agent link is a link of the user who is signed in. An agent that holds
// it may ask for a session of that user, and each request waits for an
// approval.
export function agentLinkOverlay({userId, onClose, existing}) {
    const error = van.state("");
    const created = van.state(null);
    const label = van.state("");
    const maxUses = van.state(String(DEFAULT_AGENT_LINK_REQUESTS));
    const days = van.state(String(DEFAULT_AGENT_LINK_DAYS));
    const run = runner(error);

    // Retry registration against the same parent if the second write fails.
    const parent = van.state(existing);
    const copy = async () => {
        const {id, expiresAt} = parent.val;
        created.val = {token: await api.copyAgentLink(id), expiresAt};
    };
    if (existing) run(copy);

    const createLink = () => run(async () => {
        const request = agentLinkRequest({label: label.val, maxUses: maxUses.val, days: days.val});
        const link = agentLinkEntity(request, userId);
        const receipt = await write(create(AGENT_SESSION_INVITE, link));
        parent.val = {id: createdId(receipt, AGENT_SESSION_INVITE), expiresAt: link.expiresAt};
        await copy();
    });

    const formPanel = div({class: "flex flex-col gap-5"},
        section("Agent link", null,
            div({class: "divide-y divide-gray-800 rounded-md border border-gray-700/60 bg-gray-950/30"},
                field("Label", "A note for the links list, such as which agent the link is for.",
                    input({class: "text-input text-sm", type: "text", placeholder: "e.g. laptop", autocomplete: "off", "data-testid": "agent-link-label-input",
                        value: label, oninput: (e) => { label.val = e.target.value; }})),
                field("Expires in", `Days, up to ${MAX_AGENT_LINK_DAYS}.`,
                    numberField(days, {max: MAX_AGENT_LINK_DAYS, "data-testid": "agent-link-days-input"})),
                field("Requests", `How many sessions may be requested with the link, up to ${MAX_LINK_USES}. A rejected request stays counted.`,
                    numberField(maxUses, {max: MAX_LINK_USES, "data-testid": "agent-link-max-uses-input"})))),
        actionRow(
            quietButton("Cancel", onClose, "agent-link-cancel"),
            actionButton("Create agent link", createLink, {primary: true, testid: "agent-link-create"})));

    return frame({title: existing ? "Copy agent link" : "New agent link", testid: "agent-link-overlay", onClose},
        () => error.val ? notice("error", error.val) : "",
        () => {
            if (created.val) return createdPanel({created: created.val, onClose});
            if (!parent.val) return formPanel;
            if (!error.val) return p({class: "text-sm text-gray-400"}, "Registering a fresh copy…");
            return actionRow(actionButton("Try again", () => run(copy), {primary: true}));
        });
}

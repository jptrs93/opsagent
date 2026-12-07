// The dialogs of the Enrollments tab: a node invite, and the confirmation of
// a revoke or a reject. They are built from the pieces of the user link
// dialogs.
import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {NODE_INVITE} from "../state/tree.js";
import {create, created as createdId, held, write} from "../state/write.js";
import {sha256Of} from "../lib/sha256.js";
import {
    MAX_NODE_INVITE_DAYS, nodeInviteEntity, nodeInviteLink, nodeInviteRequest, nodeInviteSecret, nodeInviteToken, secondaryInstallCommand,
} from "../lib/nodeInvites.js";
import {formatDate} from "../lib/date.js";
import {actionButton, actionRow, copyButton, field, frame, notice, numberField, quietButton, runner, section} from "./userLinks.js";

const {code, div, input, p, span} = van.tags;

const copyBlock = (label, value, testid, hint) => div({class: "flex flex-col gap-1.5"},
    div({class: "flex items-center justify-between gap-2"},
        span({class: "auth-label"}, label),
        copyButton(value, `${testid}-copy`)),
    code({class: "app-scroll-x block overflow-x-auto whitespace-pre rounded bg-code p-3 text-xs text-gray-200", "data-testid": testid}, value),
    hint ? p({class: "text-[11px] text-gray-500"}, hint) : "");

const createdPanel = ({created, clusterAddr, version, onClose}) => {
    const link = nodeInviteLink(window.location.origin, created.token, created.clusterCaFingerprint);
    const command = secondaryInstallCommand({clusterAddr, link, version});
    const until = created.expiresAt ? `It can be followed until ${formatDate(created.expiresAt)}, or until it is revoked.` : "It can be followed until it is revoked.";
    return div({class: "flex flex-col gap-4"},
        notice("ok", "A machine that follows this link asks to join. It joins when a request under Pending requests is accepted, and not before."),
        command
            ? copyBlock("Install command", command, "node-invite-command", "Run it on each machine to add. The same command serves every machine of this invite.")
            : notice("error", "The install command needs the cluster listen address and the version of the primary, which this page does not hold yet. The link below is what the installer takes as --invite."),
        copyBlock("Link", link, "node-invite-link", `${until} It is shown here once, so copy it now and keep it private.`),
        actionRow(actionButton("Done", onClose, {primary: true, testid: "node-invite-done"})));
};

// A node invite is a link that many machines may follow. Each of them makes
// a node that waits for a user to accept it.
export function nodeInviteOverlay({clusterAddr, version, onClose}) {
    const error = van.state("");
    const created = van.state(null);
    const label = van.state("");
    const maxUses = van.state("");
    const days = van.state("");
    const run = runner(error);

    // The browser makes the secret of the token and states its hash. The
    // primary gives the invite its id, and never receives the secret.
    const createInvite = () => run(async () => {
        const request = nodeInviteRequest({label: label.val, maxUses: maxUses.val, days: days.val});
        const secret = nodeInviteSecret();
        const hash = await sha256Of(new TextEncoder().encode(secret));
        const [{fingerprint}, receipt] = await Promise.all([
            capi.getV1NodeInvitesClusterCa(),
            write(create(NODE_INVITE, nodeInviteEntity(request, hash))),
        ]);
        const id = createdId(receipt, NODE_INVITE);
        created.val = {token: nodeInviteToken(id, secret), clusterCaFingerprint: fingerprint, expiresAt: held(NODE_INVITE, id)?.entity?.expiresAt};
    });

    const formPanel = div({class: "flex flex-col gap-5"},
        section("Node invite", null,
            div({class: "divide-y divide-gray-800 rounded-md border border-gray-700/60 bg-gray-950/30"},
                field("Label", "A note for the invites list, such as which machines the link is for.",
                    input({class: "text-input text-sm", type: "text", placeholder: "e.g. rack 4", autocomplete: "off", "data-testid": "node-invite-label-input",
                        value: label, oninput: (e) => { label.val = e.target.value; }})),
                field("Nodes", "How many machines may request enrolment with the link. A rejected request stays counted. Empty for no limit.",
                    numberField(maxUses, {placeholder: "no limit", "data-testid": "node-invite-max-uses-input"})),
                field("Expires in", `Days, up to ${MAX_NODE_INVITE_DAYS}. Empty for a link that lasts until it is revoked.`,
                    numberField(days, {max: MAX_NODE_INVITE_DAYS, placeholder: "never", "data-testid": "node-invite-days-input"})))),
        actionRow(
            quietButton("Cancel", onClose, "node-invite-cancel"),
            actionButton("Create node invite", createInvite, {primary: true, testid: "node-invite-create"})));

    return frame({title: "Invite nodes", testid: "node-invite-overlay", onClose},
        () => error.val ? notice("error", error.val) : "",
        () => created.val ? createdPanel({created: created.val, clusterAddr, version, onClose}) : formPanel);
}

// A confirmation that runs onConfirm and closes. A refusal stays in the
// dialog.
export function confirmOverlay({title, body, confirmLabel, testid, onConfirm, onClose}) {
    const error = van.state("");
    const run = runner(error);
    const confirm = () => run(async () => {
        await onConfirm();
        onClose();
    });
    return frame({title, testid, onClose},
        () => error.val ? notice("error", error.val) : "",
        p({class: "text-sm text-gray-300"}, body),
        actionRow(
            quietButton("Cancel", onClose, `${testid}-cancel`),
            actionButton(confirmLabel, confirm, {primary: true, testid: `${testid}-confirm`})));
}

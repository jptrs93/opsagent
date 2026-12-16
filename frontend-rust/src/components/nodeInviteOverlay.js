// The dialogs of the Enrollments tab: a node invite, and the confirmation of
// a revoke or a reject. They are built from the pieces of the user link
// dialogs.
import van from "vanjs-core";
import {api} from "../browser/index.js";
import {loginS} from "../state/login.js";
import {NODE_INVITE} from "../state/tree.js";
import {create, created as createdId, write} from "../state/write.js";
import {
    MAX_NODE_INVITE_DAYS, nodeInviteEntity, nodeInviteLink, nodeInviteRequest, nodeInviteToken, secondaryInstallCommand,
} from "../lib/nodeInvites.js";
import {DEFAULT_LINK_USES, MAX_LINK_USES, newLinkKey} from "../lib/userLinks.js";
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
    const until = created.token.startsWith("signed.")
        ? "This copy stops working when your signing key expires or is revoked, or if you lose enrolment permission."
        : created.expiresAt ? `It expires on ${formatDate(created.expiresAt)} unless revoked sooner.` : "It stays valid until revoked or used up.";
    return div({class: "flex flex-col gap-4"},
        notice("ok", "The link lets a machine request membership. Check its fingerprint before approving the request."),
        command
            ? copyBlock("Install command", command, "node-invite-command", "Run as root on each machine. Check the detected underlay address on machines with multiple interfaces. For a private CA, supply its file to curl with --cacert and to the installer with --web-ca.")
            : notice("error", "The install command needs the cluster listen address. The link below is what the installer takes as --invite."),
        copyBlock("Link", link, "node-invite-link", `${until} Copy this link now. It is only shown once.`),
        actionRow(actionButton("Done", onClose, {primary: true, testid: "node-invite-done"})));
};

// A node invite is a link that many machines may follow. Each of them makes
// a node that waits for a user to accept it.
export function nodeInviteOverlay({clusterAddr, version, onClose, existing}) {
    const error = van.state("");
    const created = van.state(null);
    const label = van.state("");
    const maxUses = van.state(String(DEFAULT_LINK_USES));
    const days = van.state("");
    const run = runner(error);

    const copy = async (id, invite) => {
        const {fingerprint, ca} = await api.clusterCaFingerprint();
        const token = invite.linkKey ? nodeInviteToken({...invite, id}) : await api.copyNodeLink({id, ca});
        created.val = {token, clusterCaFingerprint: fingerprint, expiresAt: invite.expiresAt};
    };
    if (existing) run(() => copy(existing.id, existing));

    const createInvite = () => run(async () => {
        const request = nodeInviteRequest({label: label.val, maxUses: maxUses.val, days: days.val});
        const invite = nodeInviteEntity(request, loginS.val?.signedWrites ? "" : newLinkKey());
        const receipt = await write(create(NODE_INVITE, invite));
        await copy(createdId(receipt, NODE_INVITE), invite);
    });

    const formPanel = div({class: "flex flex-col gap-5"},
        section("Node invite", null,
            div({class: "divide-y divide-gray-800 rounded-md border border-gray-700/60 bg-gray-950/30"},
                field("Label", "A note for the invites list, such as which machines the link is for.",
                    input({class: "text-input text-sm", type: "text", placeholder: "e.g. rack 4", autocomplete: "off", "data-testid": "node-invite-label-input",
                        value: label, oninput: (e) => { label.val = e.target.value; }})),
                field("Nodes", `How many machines may request enrolment with the link, up to ${MAX_LINK_USES}. A rejected request stays counted.`,
                    numberField(maxUses, {max: MAX_LINK_USES, "data-testid": "node-invite-max-uses-input"})),
                field("Expires in", `Days, up to ${MAX_NODE_INVITE_DAYS}. Empty for a link that lasts until it is revoked.`,
                    numberField(days, {max: MAX_NODE_INVITE_DAYS, placeholder: "never", "data-testid": "node-invite-days-input"})))),
        actionRow(
            quietButton("Cancel", onClose, "node-invite-cancel"),
            actionButton("Create node invite", createInvite, {primary: true, testid: "node-invite-create"})));

    return frame({title: "Invite nodes", testid: "node-invite-overlay", onClose},
        () => error.val ? notice("error", error.val) : "",
        () => created.val ? createdPanel({created: created.val, clusterAddr, version, onClose}) : existing ? "" : formPanel);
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

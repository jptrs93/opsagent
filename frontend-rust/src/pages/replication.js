// The Replication tab of the State page: the backup of the write log as the
// backup status sidecar states it, and where the sealed log and metrics files
// of each node are.
import van from "vanjs-core";
import {api} from "../browser/index.js";
import {backupStatusS, machinesS} from "../state/deployments.js";
import {blocksBehind, databaseSizeText, syncFresh} from "../lib/backupStatus.js";
import {archiveLabel, archiveRows, archiveSentence, archiveTone, kindHint, kindText, pendingText} from "../lib/archiveStatus.js";
import {absoluteTime, asDate, formatDateTime, relativeTime} from "../lib/date.js";

const {button, div, p, span, table, tbody, td, th, thead, tr} = van.tags;

const ARCHIVE_STALE_MS = 10_000;

// The dot of the tab: the tone of the backup.
export const replicationDot = () => span({
    class: () => `inline-block h-1.5 w-1.5 rounded-full ${backupToneDot(backupStatusS.val)}`,
    title: () => backupStatusLabel(backupStatusS.val),
});

// shown says whether the tab is the one on screen. The archive status is
// loaded when the tab is shown and what is held is older than 10 seconds.
export function replicationPanel({shown}) {
    const archive = van.state({status: "loading", data: null, error: ""});
    let archiveAt = 0;
    const loadArchive = async () => {
        archiveAt = Date.now();
        try {
            archive.val = {status: "loaded", data: await api.archiveStatus({}), error: ""};
        } catch (e) {
            archive.val = e?.status === 403
                ? {status: "hidden", data: null, error: ""}
                : {status: "error", data: archive.val.data, error: e?.message || "Loading the archive status failed"};
        }
    };
    van.derive(() => {
        if (shown() && Date.now() - archiveAt > ARCHIVE_STALE_MS) void loadArchive();
    });

    const headerRow = (...labels) => thead(tr(
        {class: "cluster-head-row"},
        ...labels.map(([text, cls]) => th({
            class: `cluster-th col-head classic:text-[10px] ${cls || ""}`,
        }, text)),
    ));

    const tile = (labelText, value, {tone = "", testId = "", hint = ""} = {}) => div(
        {class: "cluster-tile"},
        span({class: "col-head classic:text-[10px]"}, labelText),
        span({class: `cluster-tone font-mono text-sm ${tone ? "" : "text-gray-200"}`, "data-tone": tone, "data-testid": testId, title: hint}, value));

    const replicationBody = () => {
        const status = backupStatusS.val;
        const configured = Boolean(status?.configured);
        const sizeTile = () => tile("Primary log size", databaseSizeText(status),
            {tone: status?.dbSizeBytes ? "" : "off", testId: "backup-replication-db-size", hint: "Physical length of the local primary log"});
        if (!configured && !assetsSyncing(status) && !status?.assetError) {
            return div({class: "flex flex-col gap-3 px-3 py-3", "data-testid": "backup-replication-unconfigured"},
                div({class: "flex flex-col gap-2 py-1"},
                    p({class: "text-sm text-gray-300"}, "Backups are not configured."),
                    p({class: "text-xs text-gray-500"}, "Set a backup target under Settings to copy complete outer blocks from the primary log to a remote bucket.")),
                div({class: "grid grid-cols-2 gap-2 md:grid-cols-3 xl:grid-cols-5"}, sizeTile()));
        }
        const lag = blocksBehind(status);
        const lastSync = asDate(status.lastSyncAt);
        return div({class: "flex flex-col gap-3 px-3 py-3", "data-testid": "backup-replication-card"},
            div({class: "flex flex-wrap items-center gap-2"},
                backupStatusBadge(status),
                span({class: "text-xs text-gray-400"}, backupStatusSentence(status))),
            div({class: "grid grid-cols-2 gap-2 md:grid-cols-3 xl:grid-cols-5"},
                tile("Last outer block", `#${status.localBlockSeq || 0}`, {testId: "backup-replication-local-block", hint: "Sequence of the last complete outer block in the primary log"}),
                tile("Backed up outer block", `#${status.remoteBlockSeq || 0}`,
                    {testId: "backup-replication-remote-block", hint: `The last complete outer block the bucket holds, in ${status.files || 0} file(s) of storage format ${status.format || 0}`}),
                tile("Lag", lag === 0 ? "0" : `${lag} ${lag === 1 ? "block" : "blocks"}`, {tone: lag === 0 || syncFresh(status) ? "ok" : "warn", hint: "Complete outer blocks awaiting upload"}),
                tile("Last sync", lastSync ? `${formatDateTime(lastSync)} · ${relativeTime(lastSync)}` : "never",
                    {tone: lastSync ? "" : "off", testId: "backup-replication-last-sync", hint: absoluteTime(lastSync)}),
                sizeTile()),
            assetsSyncing(status)
                ? div({class: "rounded border border-amber-900/60 bg-amber-950/30 px-3 py-2 text-xs text-amber-200 slate:rounded-md slate:border-amber-500/25 slate:bg-amber-500/[0.07] graphite:border-[#d8b36a]/30 graphite:bg-[#d8b36a]/[0.06] graphite:text-[#d8b36a]"},
                    `${status.assetPending || 0} asset(s) ${assetPendingDescription(status)}.`)
                : "",
            status.assetError
                ? div({class: "rounded border border-red-900/60 bg-red-950/30 px-3 py-2 text-xs text-red-200 break-words slate:rounded-md slate:border-red-500/30 slate:bg-red-500/[0.08] graphite:border-red-500/30 graphite:bg-red-500/[0.06]"},
                    span({class: "font-semibold"}, "Asset sync: "), status.assetError)
                : "",
            status.error
                ? div({class: "rounded border border-red-900/60 bg-red-950/30 px-3 py-2 text-xs text-red-200 break-words slate:rounded-md slate:border-red-500/30 slate:bg-red-500/[0.08] graphite:border-red-500/30 graphite:bg-red-500/[0.06]", "data-testid": "backup-replication-error"},
                    span({class: "font-semibold"}, "Log backup: "), status.error)
                : "");
    };

    const archiveBody = () => {
        const {status: loadState, data, error} = archive.val;
        if (loadState === "hidden") return "";
        const rows = archiveRows(data, machinesS.val);
        const heading = div({class: "flex flex-wrap items-center gap-2"},
            span({class: "col-head classic:text-[10px]"}, "Log and metrics archive"),
            data ? span({class: "cluster-status", "data-tone": archiveTone(data, rows), "data-testid": "archive-status"},
                span({class: "cluster-status-dot"}), archiveLabel(data, rows)) : "",
            button({
                type: "button", class: "cluster-btn ml-auto", "data-testid": "archive-refresh",
                disabled: loadState === "loading" && !data,
                onclick: () => { void loadArchive(); },
            }, "Refresh"));
        if (!data) {
            return div({class: "flex flex-col gap-2 border-t border-white/5 px-3 py-3", "data-testid": "archive-card", "data-state": loadState},
                heading,
                p({class: `text-xs ${loadState === "error" ? "text-red-300" : "text-gray-500"}`}, loadState === "error" ? error : "Loading…"));
        }
        const cell = (cls, ...children) => td({class: `truncate py-1 pr-3 ${cls}`}, ...children);
        const archiveRow = (row) => {
            const last = asDate(row.lastArchivedAt);
            return tr({class: "data-row align-middle classic:border-gray-800/80 classic:last:border-0", "data-testid": `archive-row-${row.id}`},
                td({class: "truncate py-1 pl-3 pr-3"},
                    span({class: `font-mono ${row.evicted ? "text-gray-500" : "text-gray-100"}`}, row.name),
                    row.evicted ? span({class: "ml-1.5 text-[11px] text-gray-500"}, "evicted") : ""),
                ...row.kinds.map((kind) => cell("font-mono tabular-nums text-gray-300",
                    span({title: kindHint(kind), "data-testid": `archive-${kind.key}-${row.id}`}, kindText(kind)))),
                cell("tabular-nums", span({
                    class: "cluster-tone", "data-tone": row.pending.chunks && data.enabled ? "warn" : row.pending.chunks ? "" : "off",
                    "data-testid": `archive-pending-${row.id}`,
                }, pendingText(row.pending))),
                cell("tabular-nums text-gray-400", span({title: absoluteTime(last)}, last ? relativeTime(last) : "never")));
        };
        return div({class: "flex flex-col gap-2 border-t border-white/5 py-3", "data-testid": "archive-card", "data-state": loadState},
            div({class: "flex flex-col gap-1.5 px-3"},
                heading,
                p({class: "text-xs text-gray-400", "data-testid": "archive-sentence"}, archiveSentence(data, rows)),
                loadState === "error" ? p({class: "text-xs text-red-300"}, error) : ""),
            rows.length
                ? table({class: "w-full table-fixed text-[13px]", "data-testid": "archive-table"},
                    headerRow(["Node", "pl-3"], ["Logs"], ["Deployment metrics"], ["Node metrics"], ["Not archived"], ["Last archived"]),
                    tbody(...rows.map(archiveRow)))
                : "",
            rows.length
                ? p({class: "px-3 text-[11px] text-gray-500"}, "Each count is files in the bucket out of files recorded for the node.")
                : "");
    };

    return div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "replication-tab-panel"},
        div({class: "app-scroll flex flex-1 min-h-0 flex-col overflow-y-auto"}, replicationBody, archiveBody),
    );
}

function assetsSyncing(status) {
    return (status?.assetPending || 0) > 0;
}

function assetSyncLabel(status) {
    if (status.assetKeepLocal) return "syncing assets to S3 and local";
    return status.assetTargetS3 ? "moving assets to S3" : "moving assets local";
}

function assetPendingDescription(status) {
    if (status.assetKeepLocal) return "waiting to sync between S3 and local storage";
    return status.assetTargetS3 ? "waiting to move to S3" : "waiting to move to local storage";
}

function backupStatusLabel(status) {
    if (status?.error || status?.assetError) return "error";
    if (assetsSyncing(status)) return assetSyncLabel(status);
    if (!status || !status.configured) return "not configured";
    if (!status.running) return "not running";
    if (following(status)) return "in sync";
    return "syncing";
}

// The log moves between two uploads, so a bucket that is a few blocks behind
// with a fresh sync follows the log.
const following = (status) => Boolean(status?.inSync) || syncFresh(status);

function backupStatusSentence(status) {
    if (status?.error || status?.assetError) return "Replication is reporting an error. See the details below.";
    if (assetsSyncing(status)) return "Assets are still being moved to their configured target.";
    if (!status?.running) return "Backups are configured but the replicator is not running.";
    if (status.inSync) return "The bucket holds every block of the write log.";
    if (syncFresh(status)) return "The bucket follows the write log, a few seconds behind it.";
    return "The bucket is catching up with the write log.";
}

function backupToneDot(status) {
    if (status?.error || status?.assetError) return "bg-red-400";
    if (following(status) && !assetsSyncing(status)) return "bg-green-400";
    if (status?.configured || assetsSyncing(status)) return "bg-yellow-400";
    return "bg-gray-600";
}

function backupStatusBadge(status) {
    const tone = status?.error || status?.assetError
        ? "error"
        : following(status) && !assetsSyncing(status)
            ? "ok"
            : status?.configured || assetsSyncing(status)
                ? "warn"
                : "off";
    return span({class: "cluster-status", "data-tone": tone, "data-testid": "backup-replication-status"},
        span({class: "cluster-status-dot"}), backupStatusLabel(status));
}

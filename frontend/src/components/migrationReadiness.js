import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {accountS} from "../state/account.js";
import {blockerText, readinessSummary} from "../lib/migration.js";
import {spinnerButton} from "./spinnerbutton.js";

const {div, input, li, span, ul} = van.tags;

const mutedClass = "text-[11px] text-gray-500";
const warnClass = "text-[11px] text-amber-300";
const okClass = "text-[11px] text-green-400";
const buttonBase = "inline-flex h-6 items-center gap-1 whitespace-nowrap rounded border px-2 text-[11px]";
const buttonTone = "border-gray-600 text-gray-300 hover:bg-surface-hover slate:border-transparent slate:bg-white/[0.06] slate:hover:bg-white/10 graphite:border-line graphite:hover:bg-white/[0.04]";

// Built once with the page: the derive below would die with the DOM of a
// reactive binding.
export function migrationReadiness() {
    const readiness = van.state(null);
    const error = van.state("");
    const code = van.state("");
    const isAdmin = () => Boolean(accountS.val?.clusterAdmin);

    const load = async () => {
        try {
            error.val = "";
            readiness.val = await capi.getV1MigrationReadiness();
        } catch (e) {
            error.val = e.message;
        }
    };
    const prepare = async () => {
        try {
            error.val = "";
            readiness.val = await capi.postV1MigrationPrepare({rootKey: code.val});
            code.val = "";
        } catch (e) {
            error.val = e.message;
        }
    };
    van.derive(() => {
        if (isAdmin()) load();
        else readiness.val = null;
    });

    const waiting = (content) => () => readiness.val ? content(readiness.val) : span({class: mutedClass}, "Loading…");

    const check = spinnerButton("Check again", load, buttonTone, "button", undefined, {base: buttonBase});
    check.dataset.testid = "migration-check";
    const summaryRow = div({class: "flex min-w-0 flex-wrap items-center gap-2"},
        check,
        () => readiness.val
            ? span({class: readiness.val.ready ? okClass : warnClass, "data-testid": "migration-summary", "data-ready": String(readiness.val.ready)}, readinessSummary(readiness.val))
            : span({class: mutedClass}, "Loading…"),
        () => error.val ? span({class: "text-[11px] text-red-400", "data-testid": "migration-error"}, error.val) : "");

    const codeInput = input({
        class: "input h-6 w-72 min-w-0 font-mono text-xs",
        type: "text",
        autocomplete: "off",
        spellcheck: false,
        placeholder: "Current root key",
        "aria-label": "Current root key",
        "data-testid": "migration-root-key",
        value: code,
        oninput: (e) => { code.val = e.target.value; },
    });
    const prepareButton = spinnerButton("Prepare", prepare, buttonTone, "button", () => !code.val.trim(), {base: buttonBase});
    prepareButton.dataset.testid = "migration-prepare";
    const rootRow = waiting((r) => r.rootPrepared
        ? span({class: okClass, "data-testid": "migration-root-prepared"}, "Prepared with the current root key.")
        : div({class: "flex min-w-0 flex-wrap items-center gap-2"},
            codeInput,
            prepareButton,
            span({class: mutedClass}, "Enter the root key to prepare it. Rotating the root key prepares the new one.")));

    const workersRow = waiting((r) => r.nodes.length === 0
        ? span({class: mutedClass}, "This cluster has no workers.")
        : ul({class: "m-0 flex list-none flex-col gap-0.5 p-0", "data-testid": "migration-workers"},
            r.nodes.map((node) => li({class: "flex items-center gap-2 text-[11px]", "data-testid": `migration-worker-${node.nodeId}`, "data-stated": String(node.keyStated)},
                span({class: "text-gray-300"}, node.name),
                node.keyStated
                    ? span({class: okClass}, "signing key stated")
                    : span({class: warnClass}, "no signing key yet: upgrade the worker to this release and let it connect")))));

    const blockersRow = waiting((r) => r.blockers.length === 0
        ? span({class: mutedClass, "data-testid": "migration-no-blockers"}, "Nothing blocks.")
        : ul({class: "m-0 flex list-none flex-col gap-0.5 p-0", "data-testid": "migration-blockers"},
            r.blockers.map((blocker) => li({class: warnClass}, blockerText(blocker)))));

    return {
        isAdmin,
        reload: () => { if (isAdmin()) load(); },
        rows: [
            ["MIGRATION_READINESS", "Readiness", summaryRow, {}],
            ["MIGRATION_ROOT_KEY", "Root key", rootRow, {}],
            ["MIGRATION_WORKERS", "Workers", workersRow, {top: true}],
            ["MIGRATION_BLOCKERS", "Blockers", blockersRow, {top: true}],
        ],
    };
}

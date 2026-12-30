import van from "vanjs-core";
import {DOMAIN_ALLOCATION} from "../state/tree.js";
import {create, remove, update, write} from "../state/write.js";
import {domainAllocationsS, spacesS} from "../state/deployments.js";
import {allocationProblem, parseDomains} from "../lib/domainPolicies.js";

const {button, div, h2, label, option, p, select, span, textarea} = van.tags;

export function domainPoliciesPage() {
    const editor = van.state(null);
    const spaces = () => (spacesS.val || []).filter(s => s.id && !s.deleted);
    const allocations = () => domainAllocationsS.val || [];
    const spaceName = id => spaces().find(s => s.id === id)?.name || `Space #${id}`;
    const open = (allocation, deleting = false) => {
        editor.val = {
            allocation, deleting, error: van.state(""), busy: van.state(false),
            spaceId: van.state(Number(allocation?.spaceId || spaces()[0]?.id || 0)),
            text: van.state(allocation?.domains.join("\n") || ""),
        };
    };

    const dialog = ({allocation, deleting, error, busy, spaceId, text}) => {
        const close = () => { if (!busy.val) editor.val = null; };
        const problem = () => deleting ? "" : allocationProblem(spaceId.val, parseDomains(text.val), allocations());
        const save = async () => {
            if (busy.val || problem()) return;
            busy.val = true;
            error.val = "";
            try {
                const domains = parseDomains(text.val).domains;
                if (deleting) {
                    await write(remove(DOMAIN_ALLOCATION, allocation.id, {blockSeq: allocation.blockSeq}));
                } else if (allocation) {
                    await write(update(DOMAIN_ALLOCATION, allocation.id, entity => { entity.domains = domains; }, {blockSeq: allocation.blockSeq}));
                } else {
                    await write(create(DOMAIN_ALLOCATION, {id: 0, spaceId: spaceId.val, domains}));
                }
                editor.val = null;
            } catch (e) {
                error.val = e.message;
            } finally {
                busy.val = false;
            }
        };
        const title = deleting ? "Release domain allocation" : allocation ? "Edit domain allocation" : "Allocate domains";
        return div({class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div({class: "dialog flex w-full max-w-lg flex-col gap-4 p-4", role: "dialog", "aria-modal": "true",
                "aria-label": title, onkeydown: e => { if (e.key === "Escape") close(); }},
                h2({class: "text-base font-semibold"}, title),
                deleting ? p({class: "text-sm break-words"}, `Release ${allocation.domains.join(", ")} from ${spaceName(spaceId.val)}? Every published hostname must remain covered.`)
                    : div({class: "flex flex-col gap-3 text-sm"},
                        label({class: "flex flex-col gap-1"}, "Space",
                            select({class: "text-input", disabled: () => Boolean(allocation) || busy.val,
                                onchange: e => { spaceId.val = Number(e.target.value); }},
                                ...spaces().map(s => option({value: s.id, selected: s.id === spaceId.val}, s.name)))),
                        label({class: "flex flex-col gap-1"}, "Hostnames and wildcards",
                            textarea({class: "text-input font-mono", rows: 5, value: text, spellcheck: false,
                                disabled: busy, placeholder: "example.org\n*.example.org", oninput: e => { text.val = e.target.value; }})),
                        p({class: "text-xs text-gray-400"}, "Enter one pattern per line. *.example.org includes subdomains at any depth and excludes example.org.")),
                p({class: "text-xs text-red-400"}, () => error.val || (text.val ? problem() : "")),
                div({class: "flex justify-end gap-2"},
                    button({class: "toolbar-button", disabled: busy, onclick: close}, "Cancel"),
                    button({class: "toolbar-button", disabled: () => busy.val || Boolean(problem()), onclick: save},
                        deleting ? "Release" : "Save"))));
    };
    return div({class: "flex min-h-0 h-full flex-col"},
        div({class: "page-toolbar cluster-toolbar gap-3 classic:py-2"},
            p({class: "min-w-0 flex-1 text-xs text-gray-500"}, "Each hostname belongs to one space. Its deployments can publish that hostname through Ingress."),
            button({class: "toolbar-button", "data-testid": "domain-allocation-add", onclick: () => open(null)}, "Allocate domains")),
        div({class: "app-scroll min-h-0 flex-1 overflow-auto px-4"}, () => allocations().length
            ? div(...allocations().map(a => div({class: "data-row flex gap-3 items-center py-2 text-sm"},
                span({class: "w-40 truncate"}, spaceName(a.spaceId)),
                span({class: "min-w-0 flex-1 break-words font-mono text-xs"}, a.domains.join(", ")),
                button({class: "toolbar-button", onclick: () => open(a)}, "Edit"),
                button({class: "toolbar-button", onclick: () => open(a, true)}, "Release"))))
            : p({class: "py-3 text-sm text-gray-400"}, "No domain allocations visible.")),
        () => editor.val ? dialog(editor.val) : "");
}

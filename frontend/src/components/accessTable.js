// The pieces of a page that lists links and sessions: a section head with
// a title, a line of help and its actions, and a dense table with a sticky
// header, a status cell and text actions in the last cell of a row. The
// Sessions page, the Invites tab of the Users page and the Enrollments tab
// of the Nodes page are built from them (styles/access.css).
import van from "vanjs-core";

const {button, div, h2, p, span, table, tbody, td, th, thead, tr} = van.tags;

// Header cells stick to the top of the scrolling list, so they need an opaque
// background and an inset shadow in place of a bottom border, which a sticky
// cell in a border-separate table drops (styles/access.css).
export const thCell = (label, extra = "") => th({class: `access-th ${extra}`}, label);
export const tdCell = (extra, ...children) => td({class: `access-td ${extra}`}, ...children);

export const statusCell = (status, text) => tdCell(`whitespace-nowrap ${status.tone}`,
    span({class: "inline-flex items-center gap-1.5"},
        span({class: "access-status-dot h-1.5 w-1.5 flex-none rounded-full bg-current"}),
        span({class: status.tone === "text-green-400" ? "access-status-ok" : ""}, text)));

export const denseTable = (headers, bodyRows) => table(
    {class: "w-full border-separate border-spacing-0 text-xs"},
    thead(tr(...headers)),
    tbody(...bodyRows),
);

export const emptyRow = (colCount, text) => tr(
    td({class: "access-td text-gray-500", colspan: colCount},
        div({class: "flex h-8 items-center justify-center text-xs"}, text)));

export const rowActions = (...actions) => div({class: "flex items-center justify-end gap-1.5"}, ...actions);

export const rowAction = ({label, name = label, title = name, tone, disabled, onclick, testid}) => button({
    type: "button",
    class: `access-action ${tone}`,
    disabled,
    title,
    "aria-label": name,
    ...(testid ? {"data-testid": testid} : {}),
    onclick,
}, label);

export const copyAction = ({label, name, text, testid}) => {
    const copied = van.state(false);
    return button({
        type: "button",
        class: "access-action access-action-quiet",
        title: name,
        "aria-label": name,
        "data-testid": testid,
        onclick: async () => {
            try { await navigator.clipboard.writeText(typeof text === "function" ? text() : text); } catch {}
            copied.val = true;
            setTimeout(() => { copied.val = false; }, 1500);
        },
    }, () => copied.val ? "Copied" : label);
};

export const sectionHead = (title, text, extra = "", ...actions) => div(
    {class: `flex flex-none items-start justify-between gap-3 px-2 pt-2 pb-4 slate:px-3 slate:pt-3 slate:pb-5 graphite:px-3 graphite:pt-2.5 graphite:pb-5 ${extra}`},
    div({class: "flex min-w-0 max-w-3xl flex-col gap-1"},
        h2({class: "text-xs font-semibold text-gray-200"}, title),
        p({class: "text-xs leading-relaxed text-gray-400"}, text)),
    ...actions);

export const sectionButton = (label, onclick, testid, icon) => button({
    type: "button",
    ...(testid ? {"data-testid": testid} : {}),
    class: "access-toolbar-button access-toolbar-primary flex-none",
    onclick,
}, icon || "", label);

export const errorLine = (error, testId) => () => error.val
    ? p({class: "px-2 pt-1.5 text-xs text-red-400 slate:px-3 graphite:px-3", "data-testid": testId}, error.val)
    : "";

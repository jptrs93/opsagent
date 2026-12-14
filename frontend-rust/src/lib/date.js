const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

function pad2(n) {
    return String(n).padStart(2, '0');
}

export function formatDateTime(value, fallback = '') {
    if (!(value instanceof Date) || value.getTime() <= 0) return fallback;
    return `${MONTHS[value.getMonth()]} ${value.getDate()}, ${pad2(value.getHours())}:${pad2(value.getMinutes())}`;
}

export function formatDate(value, fallback = '') {
    if (!(value instanceof Date) || value.getTime() <= 0) return fallback;
    return `${MONTHS[value.getMonth()]} ${value.getDate()}, ${value.getFullYear()}`;
}

export function formatHistoryTime(value) {
    if (!(value instanceof Date) || value.getTime() <= 0) return '';
    return `${MONTHS[value.getMonth()]} ${value.getDate()} ${pad2(value.getHours())}:${pad2(value.getMinutes())}:${pad2(value.getSeconds())}`;
}

export function formatClockTime(value) {
    if (!(value instanceof Date) || value.getTime() <= 0) return '';
    return `${pad2(value.getHours())}:${pad2(value.getMinutes())}:${pad2(value.getSeconds())}`;
}

export const asDate = (t) => {
    if (!t) return null;
    const d = t instanceof Date ? t : new Date(t);
    return isNaN(d.getTime()) || d.getTime() <= 0 ? null : d;
};

export const relativeTime = (t) => {
    const d = asDate(t);
    if (!d) return "-";
    const s = Math.max(0, (Date.now() - d.getTime()) / 1000);
    if (s < 60) return "just now";
    if (s < 3600) return `${Math.floor(s / 60)}m ago`;
    if (s < 86400) return `${Math.floor(s / 3600)}h ago`;
    return `${Math.floor(s / 86400)}d ago`;
};

export const absoluteTime = (t) => {
    const d = asDate(t);
    return d ? `${formatDateTime(d)} (${d.toLocaleString()})` : "";
};

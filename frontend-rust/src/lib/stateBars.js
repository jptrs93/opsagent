// Pure helpers of the State page: the bar layout and the number formats. No
// van, no DOM, so `node` can run them.

// The length of a bar in a track of `width` pixels, on a linear or a log
// scale up to `max`.
export function barLength(n, max, width, scale = "linear") {
    if (!n || !max) return 0;
    const f = scale === "log" ? Math.log10(n + 1) / Math.log10(max + 1) : n / max;
    return Math.max(3, Math.round(f * width));
}

// The widths of the parts of a bar, one for each state, each at least two
// pixels when it holds a row. The largest part gives up what the small ones
// take.
export function splitBar(states, width) {
    const total = states.reduce((sum, s) => sum + s.count, 0);
    if (!total || !width) return states.map(() => 0);
    const widths = states.map((s) => s.count ? Math.max(2, (s.count / total) * width) : 0);
    const over = widths.reduce((a, b) => a + b, 0) - width;
    if (over > 0) {
        const big = widths.indexOf(Math.max(...widths));
        widths[big] = Math.max(2, widths[big] - over);
    }
    return widths;
}

// --- formats -------------------------------------------------------------------

export const formatCount = (n) => Number(n || 0).toLocaleString("en-US");

export function formatCompact(n) {
    const v = Number(n || 0);
    if (v < 1000) return String(v);
    if (v < 10_000) return `${(v / 1000).toFixed(1).replace(/\.0$/, "")}k`;
    if (v < 1_000_000) return `${Math.round(v / 1000)}k`;
    return `${(v / 1_000_000).toFixed(v < 10_000_000 ? 2 : 1).replace(/\.?0+$/, "")}M`;
}

export function age(ms, now = Date.now()) {
    const s = Math.max(0, (now - ms) / 1000);
    if (s < 5) return "just now";
    if (s < 60) return `${Math.floor(s)}s ago`;
    if (s < 3600) return `${Math.floor(s / 60)}m ago`;
    if (s < 86400) return `${Math.floor(s / 3600)}h ago`;
    return `${Math.floor(s / 86400)}d ago`;
}

export const percent = (part, whole) => {
    if (!whole) return "0%";
    const p = (part / whole) * 100;
    if (p > 0 && p < 0.1) return "<0.1%";
    return `${p < 10 ? p.toFixed(1).replace(/\.0$/, "") : Math.round(p)}%`;
};

import van from "vanjs-core";
import {written, SECRET, SYSTEM_CONFIG} from "../state/tree.js";
import {createSecret, setSecret, update, write} from "../state/write.js";
import {api} from "../browser/index.js";
import {canRotateCustody} from "../access/live.js";
import {rotateCustodialKeys} from "../components/custodialKeyRotate.js";
import {rotateClusterCa} from "../components/clusterCaRotate.js";
import {codeBlock} from "../components/codeBlock.js";
import {referencePicker} from "../components/referencePicker.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {valueOverlay} from "../components/valueOverlay.js";
import {
    closeIcon, eyeOpenIcon, infoIcon, plusIcon, searchIcon, secretKeyIcon,
} from "../lib/icons.js";
import {secretRefsS, secretsStatusS, systemConfigS, plainValueRefsS} from "../state/deployments.js";
import {SYSTEM_SPACE_ID} from "../lib/valueExplorer.js";

const {button, col, colgroup, div, h2, input, label: labelEl, option, p, select, span, table, tbody, td, tr} = van.tags;

const boolValue = (value) => value ? "true" : "false";
const RESTORE_BLOCKS_DIR = "opendeploy-blocks";
const shellQuote = (value) => {
    const s = String(value ?? "");
    if (!s) return "''";
    if (/^\$[A-Za-z_][A-Za-z0-9_]*$/.test(s)) return s;
    if (/^[A-Za-z0-9_@%+=:,./-]+$/.test(s)) return s;
    return `'${s.replace(/'/g, `'"'"'`)}'`;
};

const refKey = (id, version) => (Number(id || 0) && Number(version || 0) ? `${Number(id)}:${Number(version)}` : "");
const plainValueRefKeyOf = (ref) => refKey(ref?.plainValueId, ref?.version);
const secretRefKeyOf = (ref) => refKey(ref?.secretId, ref?.version);
const catalogRefKey = (ref) => refKey(ref?.stableId, ref?.version);
const refFromKey = (key) => {
    const [id, version] = String(key || "").split(":").map(Number);
    return {id: id || 0, version: version || 0};
};
const plainValueRefFromKey = (key) => {
    const {id, version} = refFromKey(key);
    return {plainValueId: id, version};
};
const secretRefFromKey = (key) => {
    const {id, version} = refFromKey(key);
    return {secretId: id, version};
};
// A bool or string setting holds exactly one of a literal or a plain value
// reference; a secret-valued setting is a SecretRef that is absent when unset.
const literalSetting = (literal) => ({value: {value: {literal}}});
const plainValueRefSetting = (key) => ({value: {value: {plainValueRef: plainValueRefFromKey(key)}}});
const stringSetting = (value = "") => literalSetting(value);
const boolSetting = (value = false) => literalSetting(value);
const secretSetting = (key = "") => (key ? secretRefFromKey(key) : undefined);
const settingValue = (setting) => setting?.value?.value || {};
const latestRefs = (refs, selectedKey = "") => {
    const latest = new Map();
    const byKey = new Map();
    for (const ref of refs || []) {
        const key = ref?.name || "";
        if (!key || !catalogRefKey(ref)) continue;
        byKey.set(catalogRefKey(ref), ref);
        const current = latest.get(key);
        if (!current || Number(ref.version || 0) > Number(current.version || 0)) latest.set(key, ref);
    }
    const options = Array.from(latest.values());
    const selected = byKey.get(selectedKey || "");
    if (selected && !options.some(ref => catalogRefKey(ref) === catalogRefKey(selected))) options.push(selected);
    return options.sort((a, b) => (a.name || "").localeCompare(b.name || "") || Number(a.version || 0) - Number(b.version || 0));
};
const refLabel = (ref) => `${ref.name} v${ref.version || 0}`;
const findRef = (refs, key) => (key ? (refs || []).find(ref => catalogRefKey(ref) === key) : undefined);
const settingPayload = (setting, item) => {
    if (setting.type === "secret") return secretSetting(item.secretKey);
    if (item.mode === "plainValue") return plainValueRefSetting(item.plainValueRefKey);
    return setting.type === "bool" ? boolSetting(item.value === "true") : stringSetting(item.value);
};
const applyTo = (group, field) => (doc, item, setting) => { (doc[group] ||= {})[field] = settingPayload(setting, item); };
const emptySettings = () => ({
    httpsWeb: {
        enabled: boolSetting(true),
        listen: stringSetting(":443"),
        tlsSelfManaged: boolSetting(false),
        tlsCertPem: secretSetting(),
        acmeHosts: stringSetting("opendeploy.dev"),
        acmeEmail: stringSetting(""),
    },
    cluster: {
        listen: stringSetting(":9443"),
    },
    auth: {},
    repo: {
        githubToken: secretSetting(),
    },
    backup: {
        enabled: boolSetting(false),
        s3AccessKeyId: stringSetting(""),
        s3SecretAccessKey: secretSetting(),
        s3Bucket: stringSetting(""),
        s3Path: stringSetting("opendeploy/primary"),
        assetsPath: stringSetting("opendeploy/assets"),
        archivePath: stringSetting("opendeploy/archive"),
        s3Region: stringSetting("us-east-1"),
        s3Endpoint: stringSetting(""),
    },
    largeAssets: {
        useSeparateS3: boolSetting(false),
        s3AccessKeyId: stringSetting(""),
        s3SecretAccessKey: secretSetting(),
        s3Bucket: stringSetting(""),
        s3Path: stringSetting("opendeploy/assets"),
        s3Region: stringSetting("us-east-1"),
        s3Endpoint: stringSetting(""),
        keepLocalCopy: boolSetting(false),
    },
    archive: {
        enabled: boolSetting(false),
        useSeparateS3: boolSetting(false),
        s3AccessKeyId: stringSetting(""),
        s3SecretAccessKey: secretSetting(),
        s3Bucket: stringSetting(""),
        s3Path: stringSetting("opendeploy/archive"),
        s3Region: stringSetting("us-east-1"),
        s3Endpoint: stringSetting(""),
    },
});

// releaseDefaults is the settings whose default a release states. The other
// settings take their first value from the install.
const releaseDefaults = () => {
    const {auth, backup, largeAssets, archive} = emptySettings();
    return {auth, backup, largeAssets, archive};
};

const isStated = (setting) => {
    const value = settingValue(setting);
    return value.literal !== undefined || value.plainValueRef !== undefined;
};

// statedSettings is the settings with every setting stated. A setting that a
// later release added is absent until the settings are written, and takes its
// default here. A secret setting is optional and stays absent.
const statedSettings = (current) => {
    const out = current || {};
    for (const [group, fields] of Object.entries(releaseDefaults())) {
        for (const [field, value] of Object.entries(fields)) {
            if (value !== undefined && !isStated(out[group]?.[field])) (out[group] ||= {})[field] = value;
        }
    }
    return out;
};

// defaultOf is the default of a setting as a draft holds a value, or
// undefined for a setting with no default of a release.
const defaultOf = (setting) => {
    if (setting.type === "secret") return undefined;
    const literal = settingValue(setting.setting(releaseDefaults())).literal;
    if (literal === undefined) return undefined;
    return setting.type === "bool" ? boolValue(literal) : literal;
};

const resolvedPlainValue = (key) => findRef(plainValueRefsS.val, key)?.value || "";

const effectiveStringSettingValue = (setting, fallback = "") => {
    if (!setting) return fallback;
    const value = settingValue(setting);
    if (value.plainValueRef) return resolvedPlainValue(plainValueRefKeyOf(value.plainValueRef)) || fallback;
    return value.literal ?? fallback;
};

const parsedBoolValue = (value) => {
    const normalized = String(value ?? "").trim().toLowerCase();
    if (["1", "t", "true"].includes(normalized)) return true;
    if (["0", "f", "false"].includes(normalized)) return false;
    return undefined;
};

const effectiveDraftBoolValue = (item, fallback = false) => {
    if (!item) return fallback;
    if (item.mode === "plainValue") {
        return parsedBoolValue(resolvedPlainValue(item.plainValueRefKey)) ?? fallback;
    }
    return parsedBoolValue(item.value) ?? fallback;
};

const settingsSections = [
    {
        key: "web",
        title: "Web UI",
        settings: [
            {label: "Web UI HTTPS enabled", key: "WEB_HTTPS_ENABLED", type: "bool", setting: (cfg) => cfg.httpsWeb?.enabled, apply: applyTo("httpsWeb", "enabled")},
            {label: "Public listen address", key: "WEB_HTTPS_LISTEN", type: "text", setting: (cfg) => cfg.httpsWeb?.listen, apply: applyTo("httpsWeb", "listen")},
            {label: "Web UI use self managed TLS cert", key: "WEB_TLS_SELF_MANAGED", type: "bool", setting: (cfg) => cfg.httpsWeb?.tlsSelfManaged, apply: applyTo("httpsWeb", "tlsSelfManaged")},
            {label: "Web UI TLS cert PEM", key: "WEB_TLS_CERT_PEM", type: "secret", secret: (cfg) => cfg.httpsWeb?.tlsCertPem, apply: applyTo("httpsWeb", "tlsCertPem"), defaultSecretName: "opendeploy.config.web_tls_cert_pem", visible: (draft) => effectiveDraftBoolValue(draft?.WEB_TLS_SELF_MANAGED)},
            {label: "Public hostnames", key: "ACME_HOSTS", type: "text", setting: (cfg) => cfg.httpsWeb?.acmeHosts, apply: applyTo("httpsWeb", "acmeHosts")},
            {label: "Web UI ACME email", key: "ACME_EMAIL", type: "text", setting: (cfg) => cfg.httpsWeb?.acmeEmail, apply: applyTo("httpsWeb", "acmeEmail")},
        ],
    },
    {
        key: "auth",
        title: "Authentication",
        settings: [
            {
                label: "Public origin", key: "PUBLIC_ORIGIN", type: "text",
                setting: (cfg) => stringSetting(cfg.auth?.publicOrigin),
                apply: (doc, item) => { (doc.auth ||= {}).publicOrigin = item.value.trim() || undefined; },
                placeholder: "https://cluster.example.org",
            },
        ],
    },
    {
        key: "cluster",
        title: "Cluster",
        settings: [
            {label: "Cluster listen", key: "CLUSTER_LISTEN", type: "text", setting: (cfg) => cfg.cluster?.listen, apply: applyTo("cluster", "listen")},
        ],
    },
    {
        key: "repo",
        title: "Repository credentials",
        settings: [
            {label: "GitHub token", key: "GITHUB_TOKEN", type: "secret", secret: (cfg) => cfg.repo?.githubToken, apply: applyTo("repo", "githubToken"), defaultSecretName: "opendeploy.config.github_token"},
        ],
    },
    {
        key: "backup",
        title: "Backup",
        enabledKey: "BACKUP_ENABLED",
        settings: [
            {label: "Backup enabled", key: "BACKUP_ENABLED", type: "bool", setting: (cfg) => cfg.backup?.enabled, apply: applyTo("backup", "enabled")},
            {label: "Backup S3 access key ID", key: "BACKUP_S3_ACCESS_KEY_ID", type: "text", setting: (cfg) => cfg.backup?.s3AccessKeyId, apply: applyTo("backup", "s3AccessKeyId")},
            {label: "Backup S3 secret access key", key: "BACKUP_S3_SECRET_ACCESS_KEY", type: "secret", secret: (cfg) => cfg.backup?.s3SecretAccessKey, apply: applyTo("backup", "s3SecretAccessKey"), defaultSecretName: "opendeploy.config.backup_s3_secret_access_key"},
            {label: "Backup S3 bucket", key: "BACKUP_S3_BUCKET", type: "text", setting: (cfg) => cfg.backup?.s3Bucket, apply: applyTo("backup", "s3Bucket")},
            {label: "Backup S3 path", key: "BACKUP_S3_PATH", type: "text", setting: (cfg) => cfg.backup?.s3Path, apply: applyTo("backup", "s3Path")},
            {label: "Backup S3 region", key: "BACKUP_S3_REGION", type: "text", setting: (cfg) => cfg.backup?.s3Region, apply: applyTo("backup", "s3Region")},
            {label: "Backup S3 endpoint", key: "BACKUP_S3_ENDPOINT", type: "text", setting: (cfg) => cfg.backup?.s3Endpoint, apply: applyTo("backup", "s3Endpoint")},
            {label: "Asset prefix in the backup bucket", key: "BACKUP_ASSETS_PATH", type: "text", setting: (cfg) => cfg.backup?.assetsPath, apply: applyTo("backup", "assetsPath")},
            {label: "Archive prefix in the backup bucket", key: "BACKUP_ARCHIVE_PATH", type: "text", setting: (cfg) => cfg.backup?.archivePath, apply: applyTo("backup", "archivePath")},
        ],
    },
    {
        key: "assets",
        title: "Large assets",
        settings: [
            {label: "Keep local copies of large assets", key: "LARGE_ASSETS_KEEP_LOCAL_COPY", type: "bool", setting: (cfg) => cfg.largeAssets?.keepLocalCopy, apply: applyTo("largeAssets", "keepLocalCopy"), visible: (draft) => effectiveDraftBoolValue(draft?.BACKUP_ENABLED) || effectiveDraftBoolValue(draft?.LARGE_ASSETS_USE_SEPARATE_S3)},
            {label: "Large asset S3 path", key: "LARGE_ASSET_S3_PATH", type: "text", setting: (cfg) => cfg.largeAssets?.s3Path, apply: applyTo("largeAssets", "s3Path"), visible: (draft) => effectiveDraftBoolValue(draft?.LARGE_ASSETS_USE_SEPARATE_S3)},
            {label: "Use separate large assets S3", key: "LARGE_ASSETS_USE_SEPARATE_S3", type: "bool", setting: (cfg) => cfg.largeAssets?.useSeparateS3, apply: applyTo("largeAssets", "useSeparateS3")},
            {label: "Large asset S3 access key ID", key: "LARGE_ASSET_S3_ACCESS_KEY_ID", type: "text", setting: (cfg) => cfg.largeAssets?.s3AccessKeyId, apply: applyTo("largeAssets", "s3AccessKeyId"), visible: (draft) => effectiveDraftBoolValue(draft?.LARGE_ASSETS_USE_SEPARATE_S3)},
            {label: "Large asset S3 secret access key", key: "LARGE_ASSET_S3_SECRET_ACCESS_KEY", type: "secret", secret: (cfg) => cfg.largeAssets?.s3SecretAccessKey, apply: applyTo("largeAssets", "s3SecretAccessKey"), defaultSecretName: "opendeploy.config.large_asset_s3_secret_access_key", visible: (draft) => effectiveDraftBoolValue(draft?.LARGE_ASSETS_USE_SEPARATE_S3)},
            {label: "Large asset S3 bucket", key: "LARGE_ASSET_S3_BUCKET", type: "text", setting: (cfg) => cfg.largeAssets?.s3Bucket, apply: applyTo("largeAssets", "s3Bucket"), visible: (draft) => effectiveDraftBoolValue(draft?.LARGE_ASSETS_USE_SEPARATE_S3)},
            {label: "Large asset S3 region", key: "LARGE_ASSET_S3_REGION", type: "text", setting: (cfg) => cfg.largeAssets?.s3Region, apply: applyTo("largeAssets", "s3Region"), visible: (draft) => effectiveDraftBoolValue(draft?.LARGE_ASSETS_USE_SEPARATE_S3)},
            {label: "Large asset S3 endpoint", key: "LARGE_ASSET_S3_ENDPOINT", type: "text", setting: (cfg) => cfg.largeAssets?.s3Endpoint, apply: applyTo("largeAssets", "s3Endpoint"), visible: (draft) => effectiveDraftBoolValue(draft?.LARGE_ASSETS_USE_SEPARATE_S3)},
        ],
    },
    {
        key: "archive",
        title: "Logs and metrics",
        enabledKey: "ARCHIVE_ENABLED",
        settings: [
            {label: "Archive logs and metrics", key: "ARCHIVE_ENABLED", type: "bool", setting: (cfg) => cfg.archive?.enabled, apply: applyTo("archive", "enabled")},
            {label: "Use separate archive S3", key: "ARCHIVE_USE_SEPARATE_S3", type: "bool", setting: (cfg) => cfg.archive?.useSeparateS3, apply: applyTo("archive", "useSeparateS3")},
            {label: "Archive S3 access key ID", key: "ARCHIVE_S3_ACCESS_KEY_ID", type: "text", setting: (cfg) => cfg.archive?.s3AccessKeyId, apply: applyTo("archive", "s3AccessKeyId"), visible: (draft) => effectiveDraftBoolValue(draft?.ARCHIVE_USE_SEPARATE_S3)},
            {label: "Archive S3 secret access key", key: "ARCHIVE_S3_SECRET_ACCESS_KEY", type: "secret", secret: (cfg) => cfg.archive?.s3SecretAccessKey, apply: applyTo("archive", "s3SecretAccessKey"), defaultSecretName: "opendeploy.config.archive_s3_secret_access_key", visible: (draft) => effectiveDraftBoolValue(draft?.ARCHIVE_USE_SEPARATE_S3)},
            {label: "Archive S3 bucket", key: "ARCHIVE_S3_BUCKET", type: "text", setting: (cfg) => cfg.archive?.s3Bucket, apply: applyTo("archive", "s3Bucket"), visible: (draft) => effectiveDraftBoolValue(draft?.ARCHIVE_USE_SEPARATE_S3)},
            {label: "Archive S3 region", key: "ARCHIVE_S3_REGION", type: "text", setting: (cfg) => cfg.archive?.s3Region, apply: applyTo("archive", "s3Region"), visible: (draft) => effectiveDraftBoolValue(draft?.ARCHIVE_USE_SEPARATE_S3)},
            {label: "Archive S3 endpoint", key: "ARCHIVE_S3_ENDPOINT", type: "text", setting: (cfg) => cfg.archive?.s3Endpoint, apply: applyTo("archive", "s3Endpoint"), visible: (draft) => effectiveDraftBoolValue(draft?.ARCHIVE_USE_SEPARATE_S3)},
            {label: "Archive S3 path", key: "ARCHIVE_S3_PATH", type: "text", setting: (cfg) => cfg.archive?.s3Path, apply: applyTo("archive", "s3Path"), visible: (draft) => effectiveDraftBoolValue(draft?.ARCHIVE_USE_SEPARATE_S3)},
        ],
    },
];

const settings = settingsSections.flatMap((section) => section.settings);
const literalOnly = new Set([
    "PUBLIC_ORIGIN",
    "WEB_HTTPS_ENABLED", "WEB_HTTPS_LISTEN", "WEB_TLS_SELF_MANAGED", "CLUSTER_LISTEN",
    "BACKUP_ENABLED", "LARGE_ASSETS_USE_SEPARATE_S3", "ARCHIVE_ENABLED", "ARCHIVE_USE_SEPARATE_S3",
]);
const settingUsesPlainValueRef = (setting) => setting.type !== "secret" && !literalOnly.has(setting.key);

const draftValue = (setting, cfg) => {
    if (setting.type === "secret") {
        const secretKey = secretRefKeyOf(setting.secret(cfg));
        return {
            value: "",
            secretKey,
            originalSecretKey: secretKey,
        };
    }
    const current = settingValue(setting.setting(cfg));
    const refId = plainValueRefKeyOf(current.plainValueRef);
    const original = setting.type === "bool"
        ? boolValue(current.literal)
        : (current.literal || "");
    return {
        value: original,
        original,
        mode: refId ? "plainValue" : "value",
        originalMode: refId ? "plainValue" : "value",
        plainValueRefKey: refId,
        originalPlainValueRefKey: refId,
    };
};

const configDraft = (cfg) => {
    const stated = statedSettings(structuredClone(cfg || {}));
    return Object.fromEntries(settings.map((setting) => [setting.key, draftValue(setting, stated)]));
};

const isDirty = (setting, item) => {
    if (setting.type === "secret") return (item.secretKey || "") !== (item.originalSecretKey || "");
    if (item.mode !== item.originalMode) return true;
    if (item.mode === "plainValue") return (item.plainValueRefKey || "") !== (item.originalPlainValueRefKey || "");
    return item.value !== item.original;
};

const dirtySettingsFor = (draft) => settings
    .map((setting) => ({setting, item: draft?.[setting.key]}))
    .filter(({setting, item}) => item && isDirty(setting, item));

const describeOriginal = (setting, item) => {
    if (setting.type === "secret") {
        const ref = findRef(secretRefsS.val, item.originalSecretKey);
        return item.originalSecretKey ? `secret ${ref ? refLabel(ref) : `#${item.originalSecretKey}`}` : "no secret";
    }
    if (item.originalMode === "plainValue") {
        const ref = findRef(plainValueRefsS.val, item.originalPlainValueRefKey);
        return item.originalPlainValueRefKey ? `plain value ${ref ? refLabel(ref) : `#${item.originalPlainValueRefKey}`}` : "no plain value";
    }
    return item.original === "" ? "empty" : JSON.stringify(item.original);
};

const rowHint = (setting, item) => {
    if (!item) return "";
    if (isDirty(setting, item)) return `was ${describeOriginal(setting, item)}`;
    if (setting.type !== "secret" && item.mode === "plainValue" && item.plainValueRefKey) {
        const resolved = resolvedPlainValue(item.plainValueRefKey);
        return `→ ${resolved === "" ? "empty" : JSON.stringify(resolved)}`;
    }
    return "";
};

const cellClass = "px-2 py-[3px] align-middle";
const controlClass = "input h-6 w-full min-w-0 text-xs";
const rowButtonBase = "inline-flex h-6 items-center gap-1 whitespace-nowrap rounded border px-2 text-[11px]";
const rowButtonTone = "border-gray-600 text-gray-300 hover:bg-surface-hover slate:border-transparent slate:bg-white/[0.06] slate:hover:bg-white/10 graphite:border-line graphite:hover:bg-white/[0.04]";
const iconButtonClass = "inline-flex h-6 w-6 flex-none items-center justify-center rounded text-gray-500 hover:text-gray-100 hover:bg-white/10 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed disabled:hover:bg-transparent disabled:hover:text-gray-500";
const hintClass = "min-w-0 flex-1 truncate font-mono text-[11px] text-gray-500";
const mutedClass = "text-[11px] text-gray-500";

const dirtyDotClass = "bg-amber-300 graphite:bg-[#d8b36a]";

const iconButton = (icon, title, onclick, attrs = {}) => button({
    type: "button",
    title,
    "aria-label": title,
    class: iconButtonClass,
    onclick,
    ...attrs,
}, icon);

const focusLater = (el) => { setTimeout(() => el.focus(), 0); return el; };

// Built once by the dashboard, outside its page-switch binding, and kept
// mounted but hidden while other pages show.
// The rows read `draft` in their bindings, so building the page inside the
// switch would make every draft edit rebuild the whole page; and caching a
// detached node instead loses its derives to VanJS's collector, which left the
// page stuck on "Loading..." after a sign-out.
export function settingsPage() {
    const draft = van.state(null);
    const dirtyCount = van.state(0);
    const loaded = van.state(false);
    const settingsChangedElsewhere = van.state(false);
    const error = van.state(null);
    const saving = van.state(false);
    const search = van.state("");
    const createSecretTarget = van.state(null);
    const editSecretTarget = van.state(null);
    const openingSecretKey = van.state("");

    const setDraft = (next) => {
        draft.val = next;
        dirtyCount.val = dirtySettingsFor(next).length;
    };

    const patchDraft = (key, next) => {
        const current = draft.val;
        if (!current?.[key]) return;
        setDraft({...current, [key]: {...current[key], ...next}});
    };

    const currentSettings = () => systemConfigS.val?.settings || null;
    let loadedConfigSeq = null;
    van.derive(() => {
        const versioned = systemConfigS.val;
        const settings = versioned?.settings;
        if (!settings) {
            loadedConfigSeq = null;
            if (loaded.val) {
                draft.val = null;
                dirtyCount.val = 0;
                loaded.val = false;
                settingsChangedElsewhere.val = false;
            }
            return;
        }
        if (Number(versioned.blockSeq) === loadedConfigSeq) return;
        loadedConfigSeq = Number(versioned.blockSeq);
        loaded.val = true;
        if (!draft.val || dirtySettingsFor(draft.val).length === 0) {
            setDraft(configDraft(settings));
            settingsChangedElsewhere.val = false;
        } else {
            settingsChangedElsewhere.val = true;
        }
    });

    const dirtySettings = () => dirtySettingsFor(draft.val);

    const resetChanges = () => {
        const settings = currentSettings();
        if (!settings) return;
        setDraft(configDraft(settings));
        settingsChangedElsewhere.val = false;
    };

    const openCreateSecret = (setting) => {
        createSecretTarget.val = {
            settingKey: setting.key,
            name: setting.defaultSecretName || "",
        };
    };

    const closeCreateSecret = () => {
        createSecretTarget.val = null;
    };

    const saveCreatedSecret = async (value, name) => {
        const target = createSecretTarget.val;
        if (!target) throw new Error("No setting selected for the new secret");
        try {
            error.val = null;
            const saved = await createSecret({spaceId: SYSTEM_SPACE_ID, key: name, value});
            const secret = written(saved, SECRET);
            patchDraft(target.settingKey, {secretKey: refKey(secret?.id, secret?.meta?.valueVersion)});
        } catch (e) {
            error.val = e.message;
            throw e;
        }
    };

    const openEditSecret = async (setting) => {
        const key = draft.val?.[setting.key]?.secretKey || "";
        if (!key || openingSecretKey.val) return;
        openingSecretKey.val = key;
        try {
            error.val = null;
            const meta = findRef(secretRefsS.val, key);
            if (!meta) throw new Error("Selected secret metadata is unavailable");
            const res = await api.revealSecret({secretId: Number(meta.stableId || 0), version: Number(meta.version || 0)});
            editSecretTarget.val = {
                settingKey: setting.key,
                stableId: Number(meta.stableId || 0),
                name: meta.name,
                version: Number(meta.version || 0),
                createdAt: meta.createdAt,
                value: new TextDecoder().decode(res.value),
            };
        } catch (e) {
            error.val = e.message;
        } finally {
            openingSecretKey.val = "";
        }
    };

    const closeEditSecret = () => {
        editSecretTarget.val = null;
    };

    const saveEditedSecret = async (value) => {
        const target = editSecretTarget.val;
        if (!target) throw new Error("No secret selected for editing");
        try {
            error.val = null;
            const saved = await setSecret(target.stableId, value);
            const secret = written(saved, SECRET);
            patchDraft(target.settingKey, {secretKey: refKey(secret?.id, secret?.meta?.valueVersion)});
        } catch (e) {
            error.val = e.message;
            throw e;
        }
    };

    const saveChanges = async () => {
        if (saving.val) return;
        try {
            saving.val = true;
            error.val = null;
            const changes = dirtySettings();
            if (changes.some(({setting}) => setting.key === "PUBLIC_ORIGIN") &&
                !window.confirm("Changing the public origin permanently revokes all passkeys and restarts the server. Make sure a signer of the root has the phrase for recovery. Continue?")) return;
            const receipt = await write(update(SYSTEM_CONFIG, 1, (config) => {
                config.settings = statedSettings(config.settings);
                changes.forEach(({setting, item}) => setting.apply(config.settings, item, setting));
            }));
            setDraft(configDraft(written(receipt, SYSTEM_CONFIG)?.entity?.settings || currentSettings()));
            settingsChangedElsewhere.val = false;
        } catch (e) {
            error.val = e.message;
        } finally {
            saving.val = false;
        }
    };

    const recoveryInstallExample = () => {
        const cfg = currentSettings() || {};
        const backup = cfg.backup || {};
        const bucket = effectiveStringSettingValue(backup.s3Bucket) || "$S3_BUCKET";
        const path = effectiveStringSettingValue(backup.s3Path).replace(/^\/+|\/+$/g, "");
        const prefix = path ? path + "/physical-v1" : "physical-v1";
        const endpoint = effectiveStringSettingValue(backup.s3Endpoint);
        const region = effectiveStringSettingValue(backup.s3Region);
        const options = [
            endpoint && "--endpoint-url " + shellQuote(endpoint),
            region && "--region " + shellQuote(region),
        ].filter(Boolean).join(" ");
        return [
            "# Run from the extracted Linux bundle on an isolated replacement host.",
            "# Configure the AWS CLI first. Choose one physical history, including compacted files.",
            "base=s3://" + shellQuote(bucket) + "/" + shellQuote(prefix),
            'aws s3 ls "$base/" ' + options,
            'aws s3 sync "$base/${LOG_ID:?Set LOG_ID to the chosen directory name}/" ' + RESTORE_BLOCKS_DIR + " " + options,
            "",
            "# Use a new data directory. Save the phrase of a signer of the root in a private file.",
            "# Set CLUSTER_ID to the trusted genesis you recorded. The first command stops and prints the head of this history.",
            "# Compare that head with one seen elsewhere. The second command refuses any other head than HEAD.",
            "# The restore on a host without the node seed of the leader is not built yet. The second command stops there.",
            "sudo ./opendeploy-node root replace-leader-identity --backup " + RESTORE_BLOCKS_DIR +
                " --trusted-genesis \"$CLUSTER_ID\" --phrase-file /run/private/root-phrase",
            "sudo ./opendeploy-node root replace-leader-identity --accept-head \"$HEAD\"" +
                " --trusted-genesis \"$CLUSTER_ID\" --phrase-file /run/private/root-phrase",
            "# A root with a threshold above one: add --submission decision.txt to the second command.",
            "# It writes the decision for the signers and stops. Run it again with the same file once they have signed.",
            "# Restore local asset files separately and supply the original host and TLS settings.",
            "sudo ./opendeploy-node install primary --origin " + shellQuote(window.location.origin) + " --underlay-address \"$NODE_IP\"" +
                (window.location.protocol === "https:" ? " --cert /etc/tls/web-chain.pem --key /etc/tls/web-key.pem" : ""),
        ].join("\n");
    };

    const createSecretDialog = () => {
        const target = createSecretTarget.val;
        if (!target) return "";
        return valueOverlay({
            mode: "create",
            type: "secret",
            name: target.name,
            onSave: saveCreatedSecret,
            onClose: closeCreateSecret,
        });
    };

    const editSecretDialog = () => {
        const target = editSecretTarget.val;
        if (!target) return "";
        return valueOverlay({
            type: "secret",
            name: target.name,
            value: target.value,
            version: target.version,
            createdAt: target.createdAt,
            onSave: saveEditedSecret,
            onClose: closeEditSecret,
        });
    };

    const query = () => search.val.trim().toLowerCase();
    const matchesSearch = (section, text) => {
        const q = query();
        return !q || text.toLowerCase().includes(q) || section.title.toLowerCase().includes(q);
    };

    const settingVisible = (section, setting) => {
        if (setting.visible && !setting.visible(draft.val)) return false;
        if (currentSettings()?.host.value.managedHost &&
            (["web", "cluster", "backup"].includes(section.key) || setting.key === "LARGE_ASSETS_KEEP_LOCAL_COPY")) return false;
        if (section.key === "web" && ["WEB_TLS_SELF_MANAGED", "WEB_TLS_CERT_PEM", "ACME_EMAIL"].includes(setting.key)) {
            if (!effectiveDraftBoolValue(draft.val?.WEB_HTTPS_ENABLED)) return false;
            if (setting.key === "ACME_EMAIL") return !effectiveDraftBoolValue(draft.val?.WEB_TLS_SELF_MANAGED);
        }
        return !section.enabledKey
            || setting.key === section.enabledKey
            || effectiveDraftBoolValue(draft.val?.[section.enabledKey]);
    };
    const settingShown = (section, setting) => settingVisible(section, setting) && matchesSearch(section, setting.label);

    const labelCell = (text, dirty = () => false) => td({class: `${cellClass} overflow-hidden whitespace-nowrap`},
        div({class: "flex min-w-0 items-center gap-1.5"},
            span({class: () => `h-1.5 w-1.5 flex-none rounded-full ${dirty() ? dirtyDotClass : "invisible"}`}),
            span({class: "min-w-0 truncate text-gray-300"}, text)));

    const sourceCell = (setting, item, patch) => td({class: cellClass},
        settingUsesPlainValueRef(setting)
            ? select({
                class: "input h-6 w-full cursor-pointer text-[11px]",
                "aria-label": `${setting.label} source`,
                disabled: () => saving.val,
                value: () => item()?.mode || "value",
                onchange: (e) => patch({mode: e.target.value}),
            },
            option({value: "value", selected: () => (item()?.mode || "value") === "value"}, "Value"),
            option({value: "plainValue", selected: () => item()?.mode === "plainValue"}, "Plain value"))
            : literalOnly.has(setting.key) ? span({class: "text-[11px] text-gray-500"}, "Value")
            : span({class: "inline-flex h-6 items-center gap-1 px-1 text-[11px] text-gray-500"},
                secretKeyIcon({class: "h-3 w-3 text-purple-300"}), "Secret"));

    const plainValuePicker = (setting, item, patch) => referencePicker({
        refs: () => latestRefs(plainValueRefsS.val || [], item()?.plainValueRefKey || ""),
        selectedKey: () => item()?.plainValueRefKey || "",
        selectedLabel: "",
        getKey: catalogRefKey,
        getLabel: refLabel,
        placeholder: "Search plain values",
        noMatchesLabel: "No matching plain values",
        emptyLabel: "No plain values available",
        inputClass: controlClass,
        containerClass: "relative w-full min-w-0",
        disabled: () => saving.val,
        onSelect: (ref) => patch({plainValueRefKey: catalogRefKey(ref)}),
    });

    const textControl = (setting, item, patch) => input({
        class: controlClass,
        type: "text",
        placeholder: setting.placeholder || "",
        "aria-label": setting.label,
        disabled: () => saving.val,
        value: () => item()?.value || "",
        oninput: (e) => patch({value: e.target.value}),
    });

    const boolControl = (setting, item, patch) => {
        const on = () => item()?.value === "true";
        return labelEl({class: "inline-flex h-6 cursor-pointer select-none items-center gap-2"},
            span({class: "relative h-4 w-7 flex-none"},
                input({
                    class: "peer absolute inset-0 m-0 h-full w-full cursor-pointer opacity-0",
                    type: "checkbox",
                    "aria-label": setting.label,
                    disabled: () => saving.val,
                    checked: on,
                    onchange: (e) => patch({value: e.target.checked ? "true" : "false"}),
                }),
                span({
                    class: () => `pointer-events-none absolute inset-0 rounded-full transition-colors peer-focus-visible:ring-1 peer-focus-visible:ring-brand ${
                        on() ? "bg-brand" : "bg-gray-600"
                    } before:absolute before:left-0.5 before:top-0.5 before:h-3 before:w-3 before:rounded-full before:bg-white before:transition-transform ${
                        on() ? "before:translate-x-3" : ""}`,
                })),
            span({class: "w-8 font-mono text-[11px] text-gray-400"}, () => on() ? "true" : "false"));
    };

    const secretControl = (setting, item, patch) => div({class: "flex min-w-0 items-center gap-0.5"},
        div({class: "mr-1 w-[26rem] max-w-full min-w-0"}, referencePicker({
            refs: () => latestRefs(
                secretRefsS.val.filter(ref => (ref.spaceId ?? SYSTEM_SPACE_ID) === SYSTEM_SPACE_ID
                    && !ref.name.startsWith("internal.")),
                item()?.secretKey || "",
            ),
            selectedKey: () => item()?.secretKey || "",
            selectedLabel: "",
            getKey: catalogRefKey,
            getLabel: refLabel,
            placeholder: "Search secrets",
            noMatchesLabel: "No matching secrets",
            emptyLabel: "No secrets available",
            inputClass: controlClass,
            containerClass: "relative w-full min-w-0",
            disabled: () => saving.val,
            onSelect: (ref) => patch({secretKey: catalogRefKey(ref)}),
        })),
        iconButton(eyeOpenIcon({class: "h-3.5 w-3.5"}), "Open secret editor", () => { void openEditSecret(setting); },
            {disabled: () => saving.val || !item()?.secretKey || openingSecretKey.val === item()?.secretKey}),
        iconButton(closeIcon({class: "h-3.5 w-3.5"}), "Clear secret", () => patch({secretKey: ""}),
            {disabled: () => saving.val || !item()?.secretKey}),
        iconButton(plusIcon({class: "h-3.5 w-3.5"}), "Create secret", () => openCreateSecret(setting),
            {disabled: () => saving.val}));

    // The value/plain value choice is a child binding keyed on a derived mode:
    // switching re-renders the control, while typing never rebuilds it.
    const control = (setting, item, patch) => {
        if (setting.type === "secret") return secretControl(setting, item, patch);
        const modeS = van.derive(() => item()?.mode || "value");
        return div(
            {class: () => modeS.val === "plainValue" || setting.type !== "bool" ? "w-[26rem] max-w-full min-w-0" : "flex-none"},
            () => modeS.val === "plainValue"
                ? plainValuePicker(setting, item, patch)
                : setting.type === "bool" ? boolControl(setting, item, patch) : textControl(setting, item, patch),
        );
    };

    // defaultControl returns a setting to the default of its release. The
    // save writes the default as the value of the setting.
    const defaultControl = (setting, item, patch) => {
        const value = defaultOf(setting);
        if (value === undefined) return "";
        return () => {
            const it = item();
            if (!it || (it.mode === "value" && it.value === value)) return "";
            return button({
                type: "button", class: `${rowButtonBase} ${rowButtonTone}`, "data-testid": `setting-default-${setting.key}`,
                title: `Return to the default: ${value === "" ? "empty" : value}`,
                onclick: () => patch({mode: "value", value, plainValueRefKey: ""}),
            }, "Default");
        };
    };

    const valueCell = (setting, item, patch) => td({class: cellClass},
        div({class: "flex min-w-0 items-center gap-3"},
            control(setting, item, patch),
            defaultControl(setting, item, patch),
            span({class: hintClass}, () => rowHint(setting, item()))));

    const settingRow = (section, setting) => {
        const item = () => draft.val?.[setting.key];
        const patch = (next) => patchDraft(setting.key, next);
        const dirty = () => { const it = item(); return Boolean(it && isDirty(setting, it)); };
        return tr(
            {
                "data-testid": `setting-row-${setting.key}`,
                class: () => !settingShown(section, setting) ? "hidden" : dirty() ? "bg-amber-500/5 graphite:bg-[#d8b36a]/[0.05]" : "hover:bg-gray-700/25 slate:hover:bg-white/[0.03] graphite:hover:bg-white/[0.04]",
            },
            labelCell(setting.label, dirty),
            sourceCell(setting, item, patch),
            valueCell(setting, item, patch),
        );
    };

    const actionRow = (section, key, label, content, {top = false} = {}) => tr(
        {
            "data-testid": `setting-row-${key}`,
            class: () => matchesSearch(section, label) ? "hover:bg-gray-700/25 slate:hover:bg-white/[0.03] graphite:hover:bg-white/[0.04]" : "hidden",
        },
        top ? td({class: `${cellClass} overflow-hidden whitespace-nowrap align-top pt-2.5`},
            div({class: "flex min-w-0 items-center gap-1.5"},
                span({class: "h-1.5 w-1.5 flex-none rounded-full invisible"}),
                span({class: "min-w-0 truncate text-gray-300"}, label)))
            : labelCell(label),
        td({class: cellClass, colspan: 2}, content),
    );

    const guardKeyRow = () => {
        const status = secretsStatusS.val;
        if (!status) return span({class: mutedClass}, "Loading…");
        return div({class: "flex min-w-0 flex-wrap items-center gap-2"},
            span({class: "text-gray-300", "data-testid": "guard-key-version"}, `Version ${status.guardVersion}`),
            span({class: mutedClass}, status.unlocked
                ? "This node holds it. Every secret key of a scope is stored under it."
                : "This node does not hold it, so no secret can be read or written."));
    };

    const restoreCommandRow = div({class: "flex max-w-4xl flex-col gap-1.5 py-1"},
        p({class: mutedClass}, "To recover from S3, copy one complete history into an empty directory. Set LOG_ID and NODE_IP for the replacement host. Verify the paths and settings before running each step."),
        codeBlock({
            title: "Restore the Rust primary",
            value: recoveryInstallExample,
            wrap: true,
            lineNumbers: false,
            testId: "restore-command",
        }));

    const settingsTable = (...rows) => table(
        {class: "w-full table-fixed border-separate border-spacing-0 text-xs"},
        colgroup(col({style: "width:16rem"}), col({style: "width:7.5rem"}), col()),
        tbody(...rows),
    );

    const groupEl = (section, rows, shownCount, ruled) => div(
        {class: () => `${shownCount() ? "flex flex-col classic:flex-row" : "hidden"}${ruled() ? " classic:border-t classic:border-gray-700" : ""}`, "data-testid": `settings-section-${section.key}`},
        div({class: "band classic:hidden"},
            span({class: "band-title"}, section.title),
            span({class: "band-count"}, () => String(shownCount())),
            span({class: "band-rule"})),
        div({class: "flex w-[7.5rem] flex-none items-center justify-center border-r border-gray-800/80 px-2 py-1.5 text-center slate:hidden graphite:hidden"},
            h2({class: "text-[10.5px] font-semibold uppercase leading-tight tracking-wider text-gray-400"}, section.title)),
        div({class: "min-w-0 flex-1 py-1.5 slate:px-1 graphite:px-1 graphite:py-0.5"}, settingsTable(...rows)),
    );

    const extraRows = {};
    const groups = settingsSections.map((section) => {
        const extras = extraRows[section.key] || [];
        return {
            section,
            rows: [
                ...section.settings.map((s) => settingRow(section, s)),
                ...extras.map((r) => actionRow(section, r.key, r.label, r.content)),
            ],
            shownCount: () => section.settings.filter((s) => settingShown(section, s)).length
                + extras.filter((r) => matchesSearch(section, r.label)).length,
        };
    });
    const recoverySection = {key: "recovery", title: "Root and recovery"};
    const caRow = () => {
        const bytes = secretsStatusS.val?.clusterCaFingerprint;
        if (!bytes) return span({class: mutedClass}, "No CA fingerprint available");
        const pin = Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");
        return div({class: "flex min-w-0 flex-wrap items-center gap-2"},
            span({class: "break-all font-mono text-xs text-gray-400 select-all", title: "SHA-256 of the cluster CA public key"}, pin),
            spinnerButton("Rotate cluster CA", rotateClusterCa, rowButtonTone,
                "button", undefined, {base: rowButtonBase}));
    };
    const recoveryRows = [
        ["GUARD_KEY", "Guard key", guardKeyRow, {}],
        ["CLUSTER_CA", "Cluster CA", caRow, {}],
        ["RESTORE_COMMAND", "Restore command", restoreCommandRow, {top: true}],
    ];
    groups.push({
        section: recoverySection,
        rows: recoveryRows.map(([key, label, content, opts]) => actionRow(recoverySection, key, label, content, opts)),
        shownCount: () => recoveryRows.filter(([, label]) => matchesSearch(recoverySection, label)).length,
    });
    const firstShown = () => groups.findIndex((group) => group.shownCount() > 0);
    const sections = groups.map((group, index) => groupEl(group.section, group.rows, group.shownCount, () => index > firstShown()));

    const searchBox = div({class: "relative"},
        searchIcon({class: "pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-gray-500"}),
        input({
            class: "text-input search-input search-input-iconed toolbar-input",
            type: "search",
            placeholder: "Search settings",
            "aria-label": "Search settings",
            "data-testid": "settings-search",
            value: search,
            oninput: (e) => { search.val = e.target.value; },
        }));

    const saveControls = () => !dirtyCount.val ? "" : div({class: "flex items-center gap-2"},
        span({class: "inline-flex items-center gap-1.5 text-xs text-amber-300 graphite:text-[#d8b36a]"},
            span({class: `h-1.5 w-1.5 rounded-full ${dirtyDotClass}`}),
            "Unsaved changes",
            span({class: "tabular-nums text-amber-200/70 graphite:text-[#d8b36a]/70"}, () => String(dirtyCount.val))),
        button({type: "button", class: "toolbar-button", disabled: () => saving.val, onclick: resetChanges}, "Reset"),
        spinnerButton("Save changes", saveChanges, "border border-transparent bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100", "button",
            () => saving.val, {base: "inline-flex h-[30px] items-center rounded-lg px-3 text-xs font-medium whitespace-nowrap"}));

    const toolbar = div(
        {class: "page-strip gap-2 classic:py-2"},
        searchBox,
        div({class: "flex-1"}),
        saveControls,
    );

    const statusLine = () => settingsChangedElsewhere.val
        ? div({class: "flex flex-none items-center gap-1.5 border-b border-amber-500/30 bg-amber-500/10 px-2 py-1 text-[11px] text-amber-200 slate:px-3 graphite:border-[#d8b36a]/25 graphite:bg-[#d8b36a]/[0.06] graphite:px-3 graphite:text-[#d8b36a]"},
            infoIcon({class: "h-3 w-3 flex-none"}),
            "Settings changed elsewhere while you were editing. Saving overwrites those changes; Reset loads them and drops yours.")
        : div({class: "flex flex-none items-center gap-1.5 border-b border-gray-800 bg-gray-950/40 px-2 py-1 text-[11px] text-gray-500 slate:border-0 slate:bg-transparent slate:px-3 slate:pt-2.5 graphite:border-0 graphite:bg-transparent graphite:px-3 graphite:pt-2"},
            infoIcon({class: "h-3 w-3 flex-none"}),
            "A setting holds a value typed here or follows a plain value from Vault; secrets are always references. Nothing applies until saved.");

    // A cluster-wide custody grant does not require cluster.view.
    const systemCustody = () => canRotateCustody(SYSTEM_SPACE_ID);
    const custody = {key: "custody", title: "Cluster custody"};
    const custodyLabels = {ingress: "Ingress custodial keys", leader: "Cluster credential custodial keys"};
    const custodyRows = Object.entries(custodyLabels).map(([scope, label]) => actionRow(custody, `${scope.toUpperCase()}_CUSTODY`, label,
        spinnerButton("Rotate custodial keys", () => rotateCustodialKeys(scope), rowButtonTone,
            "button", undefined, {base: rowButtonBase})));
    const body = div(
        {class: "app-scroll flex-1 min-h-0 overflow-auto"},
        () => loaded.val || systemCustody() ? "" : p({class: "px-3 py-3 text-xs text-gray-500"}, "Loading…"),
        div({class: () => loaded.val ? "flex flex-col" : "hidden"}, ...sections),
        groupEl(custody, custodyRows, () => Number(systemCustody()) * Object.values(custodyLabels).filter(label => matchesSearch(custody, label)).length,
            () => loaded.val && firstShown() >= 0),
    );

    return div(
        {class: "page overflow-hidden", "data-testid": "settings-page"},
        toolbar,
        div({class: "page-body flex flex-col overflow-hidden"},
            () => error.val ? p(
                {class: "flex-none border-b border-red-500/30 bg-red-500/10 px-3 py-1.5 text-xs text-red-300"},
                `Error: ${error.val}`) : "",
            () => loaded.val ? statusLine() : "",
            body),
        createSecretDialog,
        editSecretDialog,
    );
}

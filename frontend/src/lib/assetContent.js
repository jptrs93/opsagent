import {loginS} from "../state/login.js";
import {assetMetasS} from "../state/deployments.js";
import {PREVIEW_LIMIT_BYTES} from "./assetExplorer.js";
import {handleErr} from "../capi/err.js";
import {decodeStoredAssetContent} from "../capi/model.js";
import {create, held, update, write} from "../state/write.js";
import {ASSET, written} from "../state/tree.js";
import {sha256Of} from "./sha256.js";
import {dirIdForWire} from "./valueExplorer.js";

// fetchAssetContent streams one content version's raw bytes from
// GET /v1/assets/content. All asset metadata travels on the event stream;
// this is the only content path the web API has.
export async function fetchAssetContent(assetId, version) {
    const token = loginS.val?.token;
    const response = await fetch(`/v1/assets/content?asset_id=${Number(assetId)}&version=${Number(version)}`, {
        headers: token ? {Authorization: `Bearer ${token}`} : {},
        credentials: "include",
    });
    if (!response.ok) throw new Error(`Asset content download failed (HTTP ${response.status})`);
    return new Uint8Array(await response.arrayBuffer());
}

// sendContent posts the bytes to the content store and returns its answer:
// {storageKey, sha256, sizeBytes}. onProgress receives the bytes sent so far
// and the total.
function sendContent(body, size, onProgress) {
    const token = loginS.val?.token;
    return new Promise((resolve, reject) => {
        const xhr = new XMLHttpRequest();
        xhr.open("POST", "/v1/assets/content");
        xhr.withCredentials = true;
        xhr.responseType = "arraybuffer";
        xhr.setRequestHeader("Accept", "application/x-protobuf");
        xhr.setRequestHeader("Content-Type", "application/octet-stream");
        if (token) xhr.setRequestHeader("Authorization", `Bearer ${token}`);
        xhr.upload.onprogress = (event) => onProgress(event.loaded, event.lengthComputable ? event.total : size);
        xhr.onload = async () => {
            if (xhr.status >= 200 && xhr.status < 300) {
                onProgress(size, size);
                resolve(decodeStoredAssetContent(xhr.response));
                return;
            }
            try {
                await handleErr({ok: false, status: xhr.status, arrayBuffer: async () => xhr.response || new ArrayBuffer(0)});
            } catch (e) {
                reject(e);
            }
        };
        xhr.onerror = () => reject(new Error("Asset upload failed"));
        xhr.onabort = () => reject(new Error("Asset upload cancelled"));
        xhr.send(body);
    });
}

const sameBytes = (a, b) => a.length === b.length && a.every((byte, i) => byte === b[i]);

// uploadContent stores the bytes of a Blob or a Uint8Array in the content
// store and returns what an asset states to name them: {storageKey, sha256,
// sizeBytes}. It writes no asset. The bytes are hashed on this side while
// they are sent, and an answer with another hash or size is refused: the
// asset a write then states names the bytes the user chose, and not what a
// primary says it received.
export async function uploadContent(body, onProgress = () => {}) {
    const size = body instanceof Uint8Array ? body.length : body.size;
    const [stored, sha256] = await Promise.all([sendContent(body, size, onProgress), sha256Of(body)]);
    if (Number(stored.sizeBytes) !== size || !sameBytes(stored.sha256, sha256)) {
        throw new Error("The primary stored other content than was sent. Try again.");
    }
    return {storageKey: stored.storageKey, sha256, sizeBytes: size};
}

// createAsset uploads the content and creates the asset that names it, in
// a folder of a space (no directoryId = the root of the space). It returns
// the asset as the write left it.
export async function createAsset({key, spaceId, directoryId}, body, onProgress) {
    const content = await uploadContent(body, onProgress);
    return savedAsset(await write(create(ASSET, {id: 0, fs: {key, directoryId: dirIdForWire(directoryId)}, spaceId: Number(spaceId || 0), ...content})));
}

// saveAssetVersion uploads the content and gives it to the asset, which
// makes the next value version of the asset. It returns the asset as the
// write left it. Content the asset already has makes no version.
export async function saveAssetVersion(assetId, body, onProgress) {
    const content = await uploadContent(body, onProgress);
    return savedAsset(await write(update(ASSET, assetId, (asset) => { Object.assign(asset, content); })), assetId);
}

// savedAsset is an asset as a save left it: {id, key, version, sizeBytes,
// createdAt}, with version its newest value version. saved is the receipt
// of the save. A save of the content the asset already has wrote nothing
// and has no receipt, and the asset is then read as it is held.
function savedAsset(saved, assetId) {
    const leaf = saved ? written(saved, ASSET) : undefined;
    if (leaf) {
        return {
            id: Number(leaf.id), key: leaf.entity.fs?.key || "", version: Number(leaf.meta?.valueVersion || 0),
            sizeBytes: Number(leaf.entity.sizeBytes || 0), createdAt: leaf.time ? new Date(leaf.time) : null,
        };
    }
    const current = held(ASSET, assetId);
    return {
        id: Number(assetId || 0), key: current?.entity?.fs?.key || "", version: Number(current?.at || 0),
        sizeBytes: Number(current?.entity?.sizeBytes || 0), createdAt: null,
    };
}

// freeAssetKey is key, or key with the first number after it that makes a
// name no asset and no folder of the same folder has.
export function freeAssetKey(key, taken) {
    if (!taken.has(key)) return key;
    for (let suffix = 1; ; suffix++) {
        if (!taken.has(`${key}${suffix}`)) return `${key}${suffix}`;
    }
}

// loadAssetPreview resolves {assetId, version} (version 0 = latest) against
// the live asset state and returns the editor's hydration shape. Content is
// fetched only for previewable sizes; `large` tells the editor why `blob` is
// absent.
export async function loadAssetPreview({assetId, version}) {
    const asset = (assetMetasS.val || []).find((a) => Number(a.id) === Number(assetId));
    const wanted = Number(version || 0);
    const cv = wanted
        ? (asset?.contentVersions || []).find((v) => Number(v.version) === wanted)
        : asset?.contentVersions?.[0];
    if (!asset || !cv) throw new Error("Asset not found");
    const sizeBytes = Number(cv.sizeBytes || 0);
    const large = sizeBytes > PREVIEW_LIMIT_BYTES;
    return {
        assetId: Number(asset.id),
        key: asset.key,
        version: Number(cv.version || 0),
        createdAt: cv.createdAt instanceof Date ? cv.createdAt : null,
        sizeBytes,
        large,
        blob: large ? null : await fetchAssetContent(asset.id, cv.version),
    };
}

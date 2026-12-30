import {request} from '../browser/index.js';
import {assetMetasS} from "../state/deployments.js";
import {PREVIEW_LIMIT_BYTES} from "./assetExplorer.js";
import {createPlaced, held, update, write} from "../state/write.js";
import {ASSET, ASSET_PLACEMENT, written} from "../state/tree.js";
import {sha256Of} from "./sha256.js";

export function fetchAssetContent(assetId, version) {
    return request('downloadAsset', {assetId, version});
}

async function sendContent(body, size, onProgress) {
    onProgress(0, size);
    const stored = await request('uploadAsset', body instanceof Blob ? body : new Blob([body]));
    onProgress(size, size);
    return stored;
}

const sameBytes = (a, b) => a.length === b.length && a.every((byte, i) => byte === b[i]);

// uploadContent stores the bytes of a Blob or a Uint8Array in the content
// store and returns what an asset states to name them: {contentId, sha256,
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
    return {contentId: stored.contentId, sha256, sizeBytes: size};
}

// createAsset uploads the content and creates the asset that names it, in
// a folder of a space (no directoryId = the root of the space). It returns
// the asset as the write left it.
export async function createAsset({key, spaceId, directoryId}, body, onProgress) {
    const content = await uploadContent(body, onProgress);
    return savedAsset(await write(createPlaced(ASSET, {id: 0, spaceId: Number(spaceId), contentId: content.contentId}, {key, directoryId})));
}

// saveAssetVersion uploads the content and gives it to the asset, which
// makes the next value version of the asset. It returns the asset as the
// write left it. Repeated uploads each create a new content record.
export async function saveAssetVersion(assetId, body, onProgress) {
    const content = await uploadContent(body, onProgress);
    return savedAsset(await write(update(ASSET, assetId, (asset) => { asset.contentId = content.contentId; })));
}

// A content-only update has no placement mutation in its receipt.
function savedAsset(saved) {
    const leaf = written(saved, ASSET);
    // Asset write permission alone allows creation but hides the receipt.
    if (!leaf) throw new Error("Asset saved. You need asset view permission to open it.");
    const id = leaf.id;
    const placement = written(saved, ASSET_PLACEMENT) || held(ASSET_PLACEMENT, id);
    return {
        id, key: placement.entity.key, version: leaf.meta.valueVersion,
        sizeBytes: leaf.entity.sizeBytes, createdAt: new Date(leaf.time),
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

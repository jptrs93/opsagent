import van from 'vanjs-core';
import {capi} from '../capi/index.js';
import {isLocked, loginS} from './login.js';
import {createTree, applyMessage, resetTree, entityOf} from './tree.js';
import {publishDerived, SEEDED_SPACES} from './derive.js';
import {createStreamStats} from '../lib/streamStats.js';
import {bytesReceivedOn} from '../lib/netBytes.js';
export * from './derive.js';

const EVENT_STREAM_PATH = '/v1/global/event-stream';

export const deploymentsStreamS = van.state({
    status: 'offline',
    sentence: 'Offline',
    lastError: '',
});

const STREAM_INACTIVITY_TIMEOUT_MS = 10000;

let activeToken = null;
let sessionGeneration = 0;
let reconnectAttempt = 0;
let streamAbortController = null;
let streamRetryTimer = null;
let streamInactivityTimer = null;
const tree = createTree();

// heldEntity is an entity as the tree holds it, {entity, version, blockSeq},
// or undefined.
export const heldEntity = (type, id) => entityOf(tree, type, id);
const streamStats = createStreamStats(bytesReceivedOn(EVENT_STREAM_PATH));

export const deploymentsStreamStats = streamStats.stats;

// A locked user is refused the stream: it reaches its own account alone.
const hasStateStreamAccess = () => loginS.val != null && !isLocked(loginS.val);

const setStreamState = (status, sentence, lastError = '') => {
    deploymentsStreamS.val = { status, sentence, lastError };
};

const clearInactivityTimer = () => {
    if (streamInactivityTimer) {
        clearTimeout(streamInactivityTimer);
        streamInactivityTimer = null;
    }
};

const armInactivityTimer = (generation) => {
    clearInactivityTimer();
    streamInactivityTimer = setTimeout(() => {
        if (!loginS.val || generation !== sessionGeneration) return;
        if (streamAbortController) {
            streamAbortController.abort();
        }
        scheduleReconnect(generation, 'stream heartbeat timed out');
    }, STREAM_INACTIVITY_TIMEOUT_MS);
};

const clearTree = () => {
    const changed = resetTree(tree, {preserveSidecars: false});
    for (const space of SEEDED_SPACES) tree.spaces.set(space.id, space);
    publishDerived(tree, changed);
};

const stopDeploymentsStream = ({ clearDeployments = false } = {}) => {
    if (streamRetryTimer) {
        clearTimeout(streamRetryTimer);
        streamRetryTimer = null;
    }
    clearInactivityTimer();
    if (streamAbortController) {
        streamAbortController.abort();
        streamAbortController = null;
    }
    reconnectAttempt = 0;
    streamStats.closed();
    if (clearDeployments) clearTree();
    setStreamState('offline', 'Offline');
};

const scheduleReconnect = (generation, lastError) => {
    if (!hasStateStreamAccess() || generation !== sessionGeneration) return;

    if (streamRetryTimer) {
        clearTimeout(streamRetryTimer);
    }

    reconnectAttempt += 1;
    streamStats.closed();
    setStreamState('reconnecting', `Re-connecting (attempt ${reconnectAttempt})`, lastError || '');
    streamRetryTimer = setTimeout(() => {
        streamRetryTimer = null;
        void startDeploymentsStream(generation);
    }, 1000);
};

async function startDeploymentsStream(generation = sessionGeneration) {
    if (!hasStateStreamAccess() || generation !== sessionGeneration) return;

    if (streamRetryTimer) {
        clearTimeout(streamRetryTimer);
        streamRetryTimer = null;
    }

    if (streamAbortController) {
        streamAbortController.abort();
    }

    streamAbortController = new AbortController();
    setStreamState(
        reconnectAttempt > 0 ? 'reconnecting' : 'connecting',
        reconnectAttempt > 0 ? `Re-connecting (attempt ${reconnectAttempt})` : 'Connecting'
    );

    let connected = false;
    let framed = false;
    streamStats.opening();
    try {
        const stream = capi.postV1GlobalEventStream({}, { signal: streamAbortController.signal });
        for await (const message of stream) {
            if (!connected) {
                connected = true;
                reconnectAttempt = 0;
                streamStats.connected();
                setStreamState('connected', 'Connected');
            }
            streamStats.frame(message);
            armInactivityTimer(generation);
            const opening = !framed && !!message.block;
            framed ||= opening;
            publishDerived(tree, applyMessage(tree, message, opening));
        }
        throw new Error('stream closed by server');
    } catch (e) {
        if (e.name === 'AbortError') {
            return;
        }
        console.error('event stream ended:', e.message);
        scheduleReconnect(generation, e.message);
    } finally {
        clearInactivityTimer();
    }
}

van.derive(() => {
    const token = loginS.val?.token || null;

    if (!token || !hasStateStreamAccess()) {
        activeToken = null;
        sessionGeneration += 1;
        stopDeploymentsStream({ clearDeployments: true });
        return;
    }

    if (token === activeToken) {
        return;
    }

    activeToken = token;
    sessionGeneration += 1;
    stopDeploymentsStream();
    // A new session opens from scratch: the retained tree belongs to whichever
    // session filled it, and the first frame of the stream replaces it.
    resetTree(tree);
    void startDeploymentsStream(sessionGeneration);
});

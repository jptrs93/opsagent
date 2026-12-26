import van from 'vanjs-core';
import {api, disconnect, editLeaf, nodeKeys, tunnel} from '../browser/index.js';
import {clearLoginState, loginS, onLogout} from './login.js';
import {presentation, readLeaf} from './tree.js';
import {publishDerived, SEEDED_SPACES} from './derive.js';
import {createStreamStats} from '../lib/streamStats.js';
import {navigate} from '../lib/router.js';
export * from './derive.js';

export const deploymentsStreamS = van.state({status: 'offline', sentence: 'Offline', lastError: ''});
const streamStats = createStreamStats();
export const deploymentsStreamStats = streamStats.stats;

export const heldEntity = (type, id) => {
    const change = editLeaf(type, id);
    if (!change) return;
    const leaf = readLeaf(change);
    if (leaf) return {entity: leaf.entity, version: leaf.written, blockSeq: leaf.meta.blockSeq, at: leaf.version};
};

function render(snapshot) {
    const {tree, changed} = presentation(snapshot);
    if (!snapshot) for (const space of SEEDED_SPACES) tree.spaces.set(space.id, space);
    publishDerived(tree, changed, nodeKeys);
}

let active;
onLogout(() => {
    active = null;
    streamStats.closed();
    render(null);
    deploymentsStreamS.val = {status:'offline', sentence:'Offline', lastError:''};
});

async function follow(session) {
    let resume = false;
    while (active === session) {
        try {
            streamStats.opening();
            if (resume) await api.resumeSession();
            const client = await tunnel();
            if (active !== session) return;
            await client.follow(snapshot => {
                if (active !== session) return;
                // The frames before the snapshot hold no entity: the stream
                // is connected once a frame states a block.
                if (deploymentsStreamS.rawVal.status !== 'connected' && snapshot.blockSeq !== undefined) {
                    streamStats.connected();
                    deploymentsStreamS.val = {status: 'connected', sentence: 'Connected', lastError: ''};
                }
                streamStats.frame(snapshot);
                render(snapshot);
            });
            throw new Error('Subscription ended');
        } catch (error) {
            if (active !== session) return;
            if (error.reason === 2 || error.reason === 5) {
                clearLoginState();
                navigate('/login', {replace: true});
                return;
            }
            console.error('Viewer disconnected', error);
            streamStats.closed();
            disconnect();
            deploymentsStreamS.val = {status:'reconnecting', sentence:'Reconnecting', lastError:error.message};
            resume = true;
            await new Promise(resolve => setTimeout(resolve, 1000));
        }
    }
}

van.derive(() => {
    const session = loginS.val?.sessionId;
    if (!session || active === session) return;
    active = session;
    deploymentsStreamS.val = {status:'connecting', sentence:'Connecting', lastError:''};
    void follow(session);
});

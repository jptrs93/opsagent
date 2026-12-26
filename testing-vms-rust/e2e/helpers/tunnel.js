import {expect} from '@playwright/test';

// Numeric tags from datamodel/protocols/client. Capture only the envelope and
// message tag. Credentials, tickets and entity values stay out of test diagnostics.
export const op = {
  write: 0x1001c,
  resetNixStore: 0x10021,
  validate: 0x10022,
  upload: 0x1002a,
  move: [0x10032, 0x10033, 0x10034, 0x10037],
  secret: 0x10035,
};
const pages = new WeakMap();

function decodeHeader(bytes) {
  let offset = 4;
  const read = () => {
    let n = 0;
    let shift = 0;
    while (offset < bytes.length) {
      const b = bytes[offset++];
      n += (b & 127) * 2 ** shift;
      if (b < 128) return n;
      shift += 7;
    }
    throw new Error('incomplete tunnel header');
  };
  const exchange = read();
  const operation = read();
  const length = read();
  if (length + offset !== bytes.readUInt32BE(0) + 4) throw new Error('inconsistent tunnel message size');
  const tag = read() >>> 3;
  return {exchange, operation, tag};
}

function frames(socket, event, emit) {
  let remaining = 0;
  let header;
  socket.on(event, ({payload}) => {
    if (remaining === 0) {
      header = decodeHeader(payload);
      remaining = payload.readUInt32BE(0) + 4;
    }
    remaining -= payload.length;
    if (remaining < 0 || (remaining && payload.length !== 16384)) throw new Error('invalid tunnel chunk');
    if (remaining === 0) emit(header);
  });
}

export function observeTunnel(page) {
  if (pages.has(page)) return;
  const history = [];
  pages.set(page, history);
  page.on('websocket', socket => {
    if (new URL(socket.url()).pathname !== '/tunnel') return;
    const requests = new Map();
    frames(socket, 'framesent', header => {
      if (header.tag !== 1) return;
      const request = {...header, replies: []};
      history.push(request);
      requests.set(header.exchange, request);
    });
    frames(socket, 'framereceived', header => {
      const request = requests.get(header.exchange);
      if (!request || header.operation !== request.operation) return;
      request.replies.push(header.tag);
      // Keep only the opening response on long-lived state subscriptions.
      if (header.operation !== op.upload || header.tag !== 2) requests.delete(header.exchange);
    });
  });
}

export function sinceNow(page, operations) {
  const history = pages.get(page);
  if (!history) throw new Error('attach the tunnel observer before navigating');
  const start = history.length;
  const ids = [operations].flat();
  return () => history.slice(start).filter(r => ids.includes(r.operation));
}

// Mark the boundary before the click. Wait afterwards so a failed click
// cannot leave a rejected background promise behind.
export function nextReply(page, operation, timeout) {
  const since = sinceNow(page, operation);
  return async (refused = false) => {
    const expected = operation === op.upload ? [2, 3] : [refused ? 3 : 2];
    await expect.poll(() => since()[0]?.replies, {
      timeout, message: 'expected the tunnel reply for operation ' + operation,
    }).toEqual(expected);
  };
}

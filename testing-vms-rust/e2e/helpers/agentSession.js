// The agent's side of a session request, encoded by hand as
// rust/crates/agent-pages/pages/guide/encoding.txt describes it.
import {Buffer} from 'node:buffer';

const REQUEST_AGENT_SESSION = 24;
const COLLECT_AGENT_SESSION = 25;
export const APPROVED = 2;

function varint(value) {
  const out = [];
  let rest = BigInt(value);
  do {
    const low = Number(rest & 0x7fn);
    rest >>= 7n;
    out.push(rest ? low | 0x80 : low);
  } while (rest);
  return Buffer.from(out);
}

const sized = bytes => Buffer.concat([varint(bytes.length), bytes]);
const field = (tag, bytes) => Buffer.concat([varint((tag << 3) | 2), sized(bytes)]);

function reader(bytes) {
  let at = 0;
  const number = () => {
    let value = 0n;
    for (let shift = 0n; ; shift += 7n) {
      const byte = bytes[at++];
      value |= BigInt(byte & 0x7f) << shift;
      if (!(byte & 0x80)) return value;
    }
  };
  const block = () => {
    const length = Number(number());
    at += length;
    return bytes.subarray(at - length, at);
  };
  return {number, block, done: () => at >= bytes.length};
}

function fields(bytes) {
  const out = new Map();
  const read = reader(bytes);
  while (!read.done()) {
    const key = Number(read.number());
    out.set(key >> 3, (key & 7) === 2 ? read.block() : read.number());
  }
  return out;
}

async function exchange(origin, operation, record) {
  const socket = new WebSocket(origin.replace(/^http/, 'ws') + '/tunnel');
  socket.binaryType = 'arraybuffer';
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error('The tunnel refused the connection'));
  });
  const frame = Buffer.concat([varint(1), varint(65536 + operation), sized(field(1, record))]);
  const head = Buffer.alloc(4);
  head.writeUInt32BE(frame.length);
  const reply = new Promise((resolve, reject) => {
    let held = Buffer.alloc(0);
    socket.onmessage = event => {
      held = Buffer.concat([held, Buffer.from(event.data)]);
      if (held.length >= 4 && held.length >= 4 + held.readUInt32BE(0)) resolve(held.subarray(4, 4 + held.readUInt32BE(0)));
    };
    socket.onclose = () => reject(new Error('The tunnel closed before it answered'));
  });
  socket.send(Buffer.concat([head, frame]));
  const read = reader(await reply);
  socket.close();
  if (read.number() !== 1n || read.number() !== BigInt(65536 + operation)) throw new Error('The tunnel answered another exchange');
  const message = fields(read.block());
  if (!message.has(2)) throw new Error(`The primary refused with reason ${fields(message.get(3)).get(1)}`);
  return fields(message.get(2));
}

export async function requestAgentSession(origin, token) {
  const result = await exchange(origin, REQUEST_AGENT_SESSION, field(1, Buffer.from(token)));
  return {pickupSecret: Buffer.from(result.get(1)), approvalCode: result.get(2).toString()};
}

export async function collectAgentSession(origin, pickupSecret) {
  const result = await exchange(origin, COLLECT_AGENT_SESSION, field(1, pickupSecret));
  return {status: Number(result.get(1)), issued: result.has(2)};
}

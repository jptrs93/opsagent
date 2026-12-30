// The agent's side of a session request, encoded by hand as
// rust/crates/agent-pages/pages/guide/encoding.txt describes it.
import {Buffer} from 'node:buffer';
import {createHash, createPrivateKey, generateKeyPairSync, randomBytes, sign} from 'node:crypto';

const REQUEST_AGENT_SESSION = 24;
const COLLECT_AGENT_SESSION = 25;
const APPROVED = 2n;
const AUTHOR_AGENT = 9;
const AGENT_SIGNING_KEY = 46;
const KEY_AWAITING_COLLECTION = 1n;
const KEY_ACTIVE = 2;
const UPDATE = 2;
export const ACTIVE = 5;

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
const number = (tag, value) => Buffer.concat([varint(tag << 3), varint(value)]);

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
  if (!token.startsWith('ai_')) throw new Error('Missing agent invitation');
  const material = Buffer.from(token.slice(3), 'base64url');
  if (material.length !== 80) throw new Error('Invalid agent invitation');
  const invite = material.readBigUInt64BE(32);
  const keyId = material.readBigUInt64BE(40);
  const cluster = material.subarray(0, 32);
  const invitation = createPrivateKey({
    format: 'der', type: 'pkcs8',
    key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), material.subarray(48)]),
  });
  const {publicKey, privateKey} = generateKeyPairSync('ed25519');
  const signingKey = Buffer.from(publicKey.export({format: 'jwk'}).x, 'base64url');
  const intent = Buffer.concat([
    number(1, invite), field(2, signingKey), number(3, Date.now() * 2), field(4, randomBytes(8)), number(5, keyId),
  ]);
  const message = Buffer.concat([Buffer.from('OpenDeploy/agent-request/v1'), cluster, intent]);
  const request = Buffer.concat([field(1, intent), field(2, sign(null, message, invitation))]);
  const result = await exchange(origin, REQUEST_AGENT_SESSION, request);
  if (!result.has(5) || !fields(result.get(5)).get(1)?.length) throw new Error('Missing prepared credential');
  return {pickupSecret: Buffer.from(result.get(1)), approvalCode: result.get(2).toString(), signingKey, privateKey, cluster};
}

export async function collectAgentSession(origin, {pickupSecret, signingKey, privateKey, cluster}) {
  const pickup = field(1, pickupSecret);
  const offer = await exchange(origin, COLLECT_AGENT_SESSION, pickup);
  if (offer.get(1) !== APPROVED || !cluster.equals(offer.get(7))) throw new Error('Expected approval in the invitation cluster');
  const key = fields(offer.get(3));
  const id = key.get(1), owner = key.get(6);
  if (!id || !owner || !key.get(3) || !signingKey.equals(key.get(4)) || key.get(7) !== KEY_AWAITING_COLLECTION) {
    throw new Error('The approval does not match the requested signing key');
  }
  // The lifetime and issuance time are already zigzag-encoded on the wire.
  const active = Buffer.concat([
    number(1, id), number(3, key.get(3)), field(4, signingKey), number(5, key.get(5)), number(6, owner), number(7, KEY_ACTIVE),
  ]);
  const change = Buffer.concat([number(1, AGENT_SIGNING_KEY), number(2, UPDATE), number(3, id), number(4, 2)]);
  const mutation = Buffer.concat([field(1, change), field(2, field(1, active))]);
  const header = Buffer.concat([
    number(1, AUTHOR_AGENT), number(2, owner), number(4, offer.get(4)),
    number(5, 65536 + COLLECT_AGENT_SESSION), field(6, randomBytes(8)),
  ]);
  const hash = (...parts) => createHash('sha256').update(Buffer.concat(parts)).digest();
  const keyId = Buffer.alloc(8);
  keyId.writeBigUInt64BE(id);
  const digest = hash(Buffer.from('OpenDeploy/authored-write/v3'), cluster, keyId,
    hash(header), Buffer.from([0, 0, 0, 0, 0, 1]), hash(hash(change), hash(field(1, active))));
  const proof = Buffer.concat([number(1, id), field(2, field(1, field(1, sign(null, digest, privateKey))))]);
  const activation = Buffer.concat([field(1, header), field(2, sized(mutation)), field(3, proof)]);
  const result = await exchange(origin, COLLECT_AGENT_SESSION, Buffer.concat([pickup, field(2, activation)]));
  return Number(result.get(1));
}

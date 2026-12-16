import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { performance } from 'node:perf_hooks';

const require = createRequire(import.meta.url);
const [variant, fixturePath] = process.argv.slice(2);
const curve = variant.startsWith('p256') ? 'p256' : 'ristretto';
const fx = Object.fromEntries(
  Object.entries(JSON.parse(readFileSync(fixturePath, 'utf8'))[curve]).map(([k, v]) => [k, Uint8Array.from(Buffer.from(v, 'hex'))]),
);
const t0 = performance.now();
const m = require(`../pkg-${variant}/keyshares.js`);
const loaded = performance.now() - t0;

const read = () => m[`${curve}_read`](fx.a, fx.space, fx.enc, fx.wrap_ct, fx.partial, fx.sealed, fx.context);
const write = () => m[`${curve}_write`](fx.space, fx.value, fx.context);
const delta = () => m[`${curve}_apply_delta`](fx.a, fx.delta, fx.commitment);

const c0 = performance.now();
const first = read();
const cold = performance.now() - c0;
if (Buffer.from(first).toString() !== Buffer.from(fx.value).toString()) throw new Error('read did not return the value');

const N = 2000;
const time = (f) => {
  for (let i = 0; i < 50; i++) f();
  const s = performance.now();
  for (let i = 0; i < N; i++) f();
  return ((performance.now() - s) * 1000) / N;
};
const r = time(read), w = time(write), d = time(delta);
console.log(
  `${variant.padEnd(17)} load ${loaded.toFixed(1)} ms  first read ${cold.toFixed(2)} ms  read ${r.toFixed(0)} µs  write ${w.toFixed(0)} µs  apply delta ${d.toFixed(0)} µs`,
);

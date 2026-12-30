// The primary takes ten credential attempts at once from one address block,
// then one a second, and answers Busy beyond that. A sign-in is an attempt.
// A link is one when it opens and two when it is submitted, since the page
// checks it again. The cases sign in faster than a person does, so they
// wait here for a free attempt.
// Reserve capacity for the root and agent exchanges used by the host
// suite. Use elapsed process time like the server, including after sleep.
const BURST = 3;
let level = BURST;
let at = performance.now();

export async function credentialAttempts(count = 1) {
  const now = performance.now();
  level = Math.min(BURST, level + (now - at) / 1000) - count;
  at = now;
  if (level < 0) await new Promise(resolve => setTimeout(resolve, -level * 1000));
}

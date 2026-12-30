// Only test directories and child processes created here are disposable.
import {once} from 'node:events';
import {createHash} from 'node:crypto';
import {execFileSync, spawn} from 'node:child_process';
import {createServer} from 'node:net';
import {access, mkdir, mkdtemp, readdir, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {fileURLToPath} from 'node:url';

const root = fileURLToPath(new URL('.', import.meta.url));
const binaries = resolve(root, process.env.OPD_BIN_DIR || '../rust/target/debug');
const web = resolve(root, '../frontend-rust/dist');
await access(join(web, 'index.html'));
const runner = join(root, 'e2e/node_modules/.bin/playwright');
await access(runner);

const local = createServer().listen(0, '127.0.0.1');
await once(local, 'listening');
const port = local.address().port;
const members = createServer().listen(0, '127.0.0.1');
await once(members, 'listening');
const clusterPort = members.address().port;
await new Promise(resolve => members.close(resolve));
const origin = 'http://localhost:' + port;
await new Promise(resolve => local.close(resolve));
const dir = await mkdtemp(join(tmpdir(), 'opendeploy-browser-'));
// The host suite covers discovery, names and checksums. Only the Linux
// guest executes downloads, where the releases contain real binaries.
const releases = join(dir, 'releases');
await mkdir(releases);
for (const binary of ['node', 'reconciler']) {
  for (const arch of ['amd64', 'arm64']) {
    const name = 'opendeploy-' + binary + '-0.1.1-linux-' + arch;
    const fixture = 'browser discovery fixture ' + name;
    const sha = createHash('sha256').update(fixture).digest('hex');
    await writeFile(join(releases, name), fixture);
    await writeFile(join(releases, name + '.sha256'), sha + '\n');
  }
}
const node = join(binaries, 'opendeploy-node');
const signed = process.argv[2] === '--signed';
// The self-hosted flow makes its first administrator with the root phrase
// alone, which a cluster of verified writes refuses.
const printed = execFileSync(node, ['init', '--custody', process.env.OPD_TEST_CUSTODY || 'standard',
  ...(signed ? [] : ['--write-trust', 'trusted-leader']),
  '--data', join(dir, 'primary'), '--web', web, '--http', '127.0.0.1:' + port,
  '--cluster', '127.0.0.1:' + clusterPort, '--origin', origin, '--releases', releases,
], {encoding: 'utf8'});
// The installer prints the phrase once. The flows read it from a file.
const phrase = /^Root phrase: (.+)$/m.exec(printed)?.[1];
if (!phrase) throw new Error('The installer printed no root phrase');
const phraseFile = join(dir, 'root-phrase');
await writeFile(phraseFile, phrase + '\n', {mode: 0o600});
const env = {...process.env};
if (signed) {
  execFileSync('cargo', ['build', '--locked', '-p', 'worker_store', '--example', 'worker-state'], {
    cwd: resolve(root, '../rust'), stdio: 'inherit',
  });
  // Pin the identity produced by the local init step before starting
  // the serving process. Never learn a pin from the subscription.
  const files = await readdir(join(dir, 'primary'));
  const genesis = files.find(file => /^[0-9a-f]{64}\.mat$/.test(file));
  if (!genesis) throw new Error('Missing genesis database');
  env.OPENDEPLOY_TRUSTED_GENESIS = genesis.slice(0, 64);
}
const primary = spawn(node, ['run', '--observe-only', '--data', join(dir, 'primary')],
  {env, stdio: ['ignore', 'pipe', 'pipe']});
let workerError;
createInterface({input: primary.stderr}).on('line', line => {
  if (signed && line.startsWith('Worker disconnected:')) workerError = line;
  console.error(line);
});
const closed = once(primary, 'close');
const deadline = setTimeout(() => primary.kill(), 30000);
let tests;
function stop() {
  tests?.kill();
  primary.kill();
}
process.on('SIGINT', stop);
process.on('SIGTERM', stop);
try {
  const lines = createInterface({input: primary.stdout});
  let cluster;
  for await (const line of lines) {
    if (line.startsWith('Cluster listening on ')) cluster = line.slice('Cluster listening on '.length);
    if (line.startsWith('Listening on http://')) break;
  }
  if (!cluster) throw new Error('Primary stopped before bootstrap');
  clearTimeout(deadline);
  const spec = signed ? 'signed-authority.spec.js' : 'self-hosted.spec.js';
  tests = spawn(runner, ['test', spec, '--workers=1', ...process.argv.slice(signed ? 3 : 2)], {
    stdio: 'inherit',
    cwd: join(root, 'e2e'),
    env: {
      ...process.env, OPD_BASE_URL: origin, OPD_ROOT_PHRASE_FILE: phraseFile, OPD_BIN_DIR: binaries,
      OPD_WORKER_PROBE: resolve(root, '../rust/target/debug/examples/worker-state'),
      OPD_CLUSTER_ADDR: cluster, OPD_SELF_HOSTED_DIR: dir, OPD_INSTALL_VERSION: '',
    },
  });
  const [code] = await once(tests, 'close');
  process.exitCode = code ?? 1;
  if (workerError) throw new Error(workerError);
} finally {
  clearTimeout(deadline);
  primary.kill();
  await closed;
  await rm(dir, {recursive: true, force: true});
}

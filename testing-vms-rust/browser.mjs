// Only test directories and child processes created here are disposable.
import {once} from 'node:events';
import {createHash} from 'node:crypto';
import {execFileSync, spawn} from 'node:child_process';
import {createServer} from 'node:net';
import {access, mkdir, mkdtemp, rm, writeFile} from 'node:fs/promises';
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
const key = execFileSync(node, ['init',
  '--data', join(dir, 'primary'), '--web', web, '--http', '127.0.0.1:' + port,
  '--cluster', '127.0.0.1:0', '--origin', origin, '--releases', releases,
], {encoding: 'utf8'}).trim().split('Root key: ')[1];
const primary = spawn(node, ['run', '--observe-only', '--data', join(dir, 'primary')],
  {stdio: ['ignore', 'pipe', 'inherit']});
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
  if (!key || !cluster) throw new Error('Primary stopped before bootstrap');
  clearTimeout(deadline);
  tests = spawn(runner, ['test', 'self-hosted.spec.js', '--workers=1', ...process.argv.slice(2)], {
    stdio: 'inherit',
    cwd: join(root, 'e2e'),
    env: {
      ...process.env, OPD_BASE_URL: origin, OPD_ROOT_KEY: key, OPD_BIN_DIR: binaries,
      OPD_CLUSTER_ADDR: cluster, OPD_SELF_HOSTED_DIR: dir, OPD_INSTALL_VERSION: '',
    },
  });
  const [code] = await once(tests, 'close');
  process.exitCode = code ?? 1;
} finally {
  clearTimeout(deadline);
  primary.kill();
  await closed;
  await rm(dir, {recursive: true, force: true});
}

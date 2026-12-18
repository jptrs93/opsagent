// An agent that has only what the primary serves: it fetches the archive of
// the agent pages and runs code against the Python module in it. The session
// files stay in a temporary directory.
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

export async function agentPython(origin) {
  const dir = mkdtempSync(join(tmpdir(), 'opd-agent-'));
  const served = async path => {
    const reply = await fetch(origin + path);
    if (!reply.ok) throw new Error(`the primary does not serve ${path}: ${reply.status}`);
    return Buffer.from(await reply.arrayBuffer());
  };
  writeFileSync(join(dir, 'all.zip'), await served('/agent/all.zip'));
  execFileSync('python3', ['-m', 'zipfile', '-e', 'all.zip', 'pages'], {cwd: dir});
  for (const name of ['agent-instructions.txt', 'agent/guide/write.txt', 'agent/operation/EntityWrites.txt', 'agent/type/Deployment.txt', 'agent/schema.json']) {
    if (!readFileSync(join(dir, 'pages', name)).equals(await served('/' + name))) throw new Error(`the archive and the primary differ on ${name}`);
  }
  return (code, env = {}) => execFileSync('python3', ['-c', 'import os\nimport opendeploy as od\nc = od.Client(os.environ["OPD_ORIGIN"])\n' + code], {
    cwd: join(dir, 'pages', 'agent'), encoding: 'utf8',
    env: {...process.env, ...env, OPD_ORIGIN: origin, OPENDEPLOY_DIR: join(dir, 'session')},
  }).trim();
}

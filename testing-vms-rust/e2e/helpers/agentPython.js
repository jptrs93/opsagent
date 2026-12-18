// An agent that has only what the primary serves: it fetches the Python
// module and runs code against it. The session files stay in a temporary
// directory.
import {execFileSync} from 'node:child_process';
import {mkdtempSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

export async function agentPython(origin) {
  const dir = mkdtempSync(join(tmpdir(), 'opd-agent-'));
  const reply = await fetch(origin + '/agent/opendeploy.py');
  if (!reply.ok) throw new Error('the primary does not serve the agent module: ' + reply.status);
  writeFileSync(join(dir, 'opendeploy.py'), await reply.text());
  return (code, env = {}) => execFileSync('python3', ['-c', 'import os\nimport opendeploy as od\nc = od.Client(os.environ["OPD_ORIGIN"])\n' + code], {
    cwd: dir, encoding: 'utf8',
    env: {...process.env, ...env, OPD_ORIGIN: origin, OPENDEPLOY_DIR: join(dir, 'session')},
  }).trim();
}

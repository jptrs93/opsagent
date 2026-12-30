import {accessEditor, startRule} from '../helpers/access.js';
import {execFileSync, spawn} from 'node:child_process';
import {Buffer} from 'node:buffer';
import {once} from 'node:events';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {expect, test} from '@playwright/test';
import {orderedCases} from '../cases/bootstrap-enroll-nixdocker.js';
import {clusterAccountOption, removeClusterAccount} from '../cases/service-accounts.js';
import {userInviteCases} from '../cases/user-invites.js';
import {runCases} from '../cases/runner.js';
import {ACTIVE, collectAgentSession, requestAgentSession} from '../helpers/agentSession.js';
import {agentPython} from '../helpers/agentPython.js';
import {credentialAttempts} from '../helpers/credentialRate.js';
import {
  selectExplorerRow, createNodeInvite, acceptWaitingWorker, revokeNodeInvite, createContainerImageDeployment, uploadAsset,
  NETWORKING_VIRTUAL, expectDeploymentStopped, expectDeploymentConfigVersion, updateNixDockerDeployment, deleteDeployment,
  openIngressList, deleteIngress,
} from '../helpers/ui.js';

function scenario(id) {
  const found = orderedCases.find(c => c.id === id);
  if (!found) throw new Error('Unknown case ' + id);
  return found;
}

// The VM suite continues into container networking, systemd and rollouts.
// This host suite exercises actual browser and worker tunnels before any
// privileged Linux provisioning is needed.
test('self-hosted primary, browser WASM, durable resources and member tunnel', async ({page}) => {
  const dir = process.env.OPD_SELF_HOSTED_DIR;
  if (!dir) throw new Error('Run node browser.mjs to create an isolated primary');
  const failures = [];
  const legacy = [];
  const wasm = [];
  page.on('pageerror', error => {
    failures.push(error.message);
    console.error(error.message);
  });
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith('/v1/')) legacy.push(path);
  });
  page.on('response', response => {
    if (response.headers()['content-type']?.startsWith('application/wasm') && response.ok()) {
      wasm.push(new URL(response.url()).pathname);
    }
  });
  await runCases({page}, [
    scenario('virtual-authenticator-installed'),
    scenario('bootstrap'),
    scenario('passkey-login'),
    scenario('phrase-login'),
    ...userInviteCases,
    scenario('service-account-created'),
    scenario('plain-value-created'),
    scenario('secret-created'),
    {
      id: 'secret-revealed',
      title: 'decrypt the committed secret in WASM',
      async run() {
        await selectExplorerRow(page, 'e2e.secret.message');
        await page.getByRole('button', {name: 'Reveal value', exact: true}).click();
        await expect(page.getByText('hello-from-secret-page', {exact: true})).toBeVisible();
      },
    },
    scenario('small-asset-created'),
    scenario('vault-directories-explorer-verified'),
    scenario('asset-directories-explorer-verified'),
  ]);
  await test.step('upload a file larger than the original tunnel buffer', async () => {
    await uploadAsset(page, {key: 'e2e-binary.dat', content: Buffer.alloc(17 * 1024 * 1024, 0xab)});
  });
  await test.step('reload the UI and check the resumed session', async () => {
    await page.reload();
    await page.getByTestId('nav-assets').click();
    await expect(page.getByRole('row', {name: /e2e-workload-asset.txt/})).toBeVisible();
  });
  await test.step('invite, approve and connect a Rust worker', async () => {
    const label = 'e2e workers';
    const {link, genesis} = await createNodeInvite(page, {label, handoff: false});
    const worker = spawn(join(process.env.OPD_BIN_DIR, 'opendeploy-node'), [
      'worker', '--observe-only', '--trusted-genesis', genesis, '--data-dir', join(dir, 'worker'), '--cluster-addr', process.env.OPD_CLUSTER_ADDR,
    ], {env: {...process.env, OPENDEPLOY_NODE_INVITE: link, OPENDEPLOY_UNDERLAY_ADDRESS: '127.0.0.1'},
      stdio: ['ignore', 'pipe', 'inherit']});
    const closed = once(worker, 'close');
    const lines = createInterface({input: worker.stdout})[Symbol.asyncIterator]();
    try {
      const {value} = await lines.next();
      expect(value).toMatch(/^Worker identity \S+ signing key [0-9a-f]{64}$/);
      const [machineID, , , signingKey] = value.slice('Worker identity '.length).split(' ');
      await acceptWaitingWorker(page, {machineID, workerName: 'worker-1', expectNoPending: true});
      await revokeNodeInvite(page, {label, expectedUses: 1, members: ['worker-1']});
      // A member holds no custodial key until a decision of the root makes
      // its key a principal with an entitlement. The command reads the
      // inventory and submits the decision, which are two attempts.
      await credentialAttempts(2);
      execFileSync(join(process.env.OPD_BIN_DIR, 'opendeploy-node'), [
        'root', 'propose', 'entitlement', '--url', process.env.OPD_BASE_URL.replace(/^http/, 'ws') + '/tunnel',
        '--trusted-genesis', genesis, '--phrase-file', process.env.OPD_ROOT_PHRASE_FILE,
        '--key', signingKey, '--all-spaces', '--ingress',
      ], {stdio: ['ignore', 'inherit', 'inherit']});
      for (;;) {
        const line = await lines.next();
        expect(line.done, 'the member exited before its custody join').toBeFalsy();
        if (line.value.startsWith('Custody ready on node 2')) break;
      }
      await page.getByTestId('nav-secrets').click();
      await selectExplorerRow(page, 'e2e.secret.message');
      await page.getByRole('button', {name: 'Reveal value', exact: true}).click();
      await expect(page.getByText('hello-from-secret-page', {exact: true})).toBeVisible();
    } finally {
      worker.kill();
      await closed;
    }
  });
  await test.step('create and copy an agent link, approve its request and revoke it', async () => {
    await page.getByTestId('nav-sessions').click();
    await page.getByTestId('sessions-tab-agent').click();
    await page.getByTestId('agent-link-open').click();
    await page.getByTestId('agent-link-label-input').fill('local-agent');
    await page.getByTestId('agent-link-max-uses-input').fill('1');
    await page.getByTestId('agent-link-create').click();
    await expect(page.getByTestId('agent-link-url')).toContainText('/agent-instructions.txt#invite=ai_');
    const link = await page.getByTestId('agent-link-url').textContent();
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await page.getByTestId('agent-link-url-copy').click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(link);
    await page.getByTestId('agent-link-prompt-copy').click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain(link);
    await page.getByTestId('agent-link-done').click();
    await page.getByTestId('agent-link-copy-1').click();
    const another = await page.getByTestId('agent-link-url').textContent();
    expect(another).not.toBe(link);
    await page.getByTestId('agent-link-done').click();
    // A reload drops a signing key an earlier step may have enabled, which
    // would hide a passkey prompt here.
    await page.reload();
    await page.getByTestId('nav-sessions').click();
    await page.getByTestId('sessions-tab-agent').click();
    await expect(page.getByTestId('agent-link-row-1')).toBeVisible();
    await page.evaluate(() => {
      window.passkeyPrompts = 0;
      const get = navigator.credentials.get.bind(navigator.credentials);
      navigator.credentials.get = options => {
        window.passkeyPrompts++;
        return get(options);
      };
    });
    const origin = process.env.OPD_BASE_URL;
    const request = await requestAgentSession(origin, new URLSearchParams(new URL(link).hash.slice(1)).get('invite'));
    await page.locator('tr', {hasText: request.approvalCode}).getByRole('button', {name: 'Approve', exact: true}).click();
    await expect(page.getByText('Approved, not collected', {exact: true})).toBeVisible();
    expect(await page.evaluate(() => window.passkeyPrompts)).toBe(1);
    expect(await collectAgentSession(origin, request)).toBe(ACTIVE);
    await expect(page.getByText(/^Active until /)).toBeVisible();
    await expect(page.getByTestId('agent-session-list').getByText(/^Agent #\d+$/)).toBeVisible();
    await expect(page.getByTestId('agent-link-status-1')).toHaveText('Used up');
    await expect(page.getByTestId('agent-link-copy-1')).toHaveCount(0);
    await page.getByRole('button', {name: 'Revoke the agent link local-agent'}).click();
    const confirm = page.getByTestId('agent-link-revoke-overlay');
    await confirm.getByRole('button', {name: 'Revoke', exact: true}).click();
    await expect(page.getByTestId('agent-link-status-1')).toHaveText('Revoked');
  });
  const python = await agentPython(process.env.OPD_BASE_URL);
  await test.step('an agent with the served Python module asks with a signing key and reads the state', async () => {
    await page.getByTestId('agent-link-open').click();
    await page.getByTestId('agent-link-label-input').fill('python-agent');
    await page.getByTestId('agent-link-max-uses-input').fill('1');
    await page.getByTestId('agent-link-create').click();
    const link = new URLSearchParams(new URL(await page.getByTestId('agent-link-url').textContent()).hash.slice(1)).get('invite');
    await page.getByTestId('agent-link-done').click();
    // The same tab can reuse the temporary signing key it just activated.
    const code = python('print(c.request(os.environ["OPD_LINK"]))', {OPD_LINK: link});
    await page.evaluate(() => { window.passkeyPrompts = 0; });
    await page.locator('tr', {hasText: code}).getByRole('button', {name: 'Approve', exact: true}).click();
    await expect(page.getByText('Approved, not collected', {exact: true})).toBeVisible();
    expect(await page.evaluate(() => window.passkeyPrompts)).toBe(0);
    expect(python(`
c.collect()
exchange = c.open("StateSnapshot")
reader = od.Reader(c.tunnel.receive())
assert reader.varint() == exchange
reader.varint()
body = reader.take(reader.varint())
tag, kind = c.schema["operations"]["StateSnapshot"]["messages"]["Result"]
inner = od.Reader(body)
key = inner.varint()
message = c.codec.scalar(kind, inner, key & 7)
assert c.codec.field(tag, kind, message, True) == body, "the snapshot does not encode back to its bytes"
state = od.State(c.schema)
state.apply(message)
print(c.session["kind"], sorted(e.value["operator"]["name"] for e in state.entities("Node").values()))
`)).toBe("Agent []");
    // The administrator templates do not confer delegated access.
    const delegate = async (space, ...rules) => {
      await page.getByTestId('nav-users').click();
      await page.getByRole('button', {name: 'Grant access to E2E Operator', exact: true}).click();
      const editor = accessEditor(page);
      if (space) await editor.getByLabel('Scope').selectOption({label: space});
      for (const permissions of rules) {
        const rule = await startRule(page, editor, ...permissions);
        await rule.getByLabel(/Allow delegation/).check();
      }
      await editor.getByRole('button', {name: 'Create grant'}).click();
      await expect(editor).toBeHidden();
    };
    await delegate(null, ['node.view'], ['cluster_service_account.run_as']);
    expect(python(`
c.resume()
print(sorted(e.value["operator"]["name"] for e in c.state().entities("Node").values()))
`)).toBe("['primary', 'worker-1']");
    await delegate('global', ['deployment.view', 'deployment.write'], ['secret.view'], ['plain_value.view']);
  });
  await test.step('request a paired worker and reconciler upgrade for the offline member', async () => {
    await page.getByTestId('nav-cluster').click();
    await page.getByTestId('nodes-tab-nodes').click();
    await page.getByTestId('node-software-open').click();
    const dialog = page.getByTestId('node-software-dialog');
    await expect(dialog.getByTestId('node-software-version')).toHaveValue('0.1.1', {timeout: 15000});
    await expect(dialog.getByTestId('node-software-row-primary')).toHaveCount(1);
    await expect(dialog.getByTestId('node-software-select-worker-1')).toBeChecked();
    await dialog.getByTestId('node-software-submit').click();
    await expect(dialog.getByTestId('node-software-status-worker-1')).toHaveText('waiting for node');
    await dialog.getByRole('button', {name: 'Stop and close'}).click();
    const worker = page.locator('[data-testid^="machine-row-"]').filter({hasText: 'worker-1'});
    await expect(worker.getByTestId('node-version')).toContainText('→ 0.1.1');
  });
  await test.step('create, edit and delete a stopped deployment', async () => {
    const deployment = {name: 'e2e-container', machine: 'worker-1'};
    const token = {type: 'secret', name: 'e2e.secret.message'};
    await createContainerImageDeployment(page, {
      ...deployment, image: 'alpine:latest', running: false, networkingMode: NETWORKING_VIRTUAL, connectsTo: ['own_space'],
      serviceAccount: clusterAccountOption,
      env: {TOKEN: token, ALIAS: token, LABEL: {type: 'plainValue', name: 'e2e.config.message'}},
    });
    await expectDeploymentStopped(page, deployment);
    await test.step('a reloaded page never states that no deployment is configured', async () => {
      await page.addInitScript(() => {
        const watch = new MutationObserver(() => {
          if (document.body?.innerText.includes('No deployments configured')) window.statedNoDeployments = true;
        });
        watch.observe(document, {childList: true, subtree: true, characterData: true});
        setTimeout(() => watch.disconnect(), 10000);
      });
      await page.reload();
      await expectDeploymentStopped(page, deployment);
      expect(await page.evaluate(() => Boolean(window.statedNoDeployments))).toBe(false);
    });
    await test.step('publish, replace and withdraw a hostname without changing the deployment version', async () => {
      const host = 'web.ingress.opendeploy.test';
      const panel = await openIngressList(page);
      const editor = page.locator('[data-testid="ingress-editor"]:visible');
      await panel.getByTestId('ingress-add').click();
      await expect(editor.getByTestId('ingress-code')).toContainText(`"${deployment.name}")`);
      await expect(editor.getByTestId('ingress-problem')).toHaveText('Enter the hostname.');
      await expect(editor.getByTestId('ingress-save')).toBeDisabled();
      await editor.getByTestId('ingress-editor-mode-ui').click();
      await editor.getByLabel('Hostname', {exact: true}).fill(host);
      await editor.getByLabel('Container port', {exact: true}).fill('8080');
      await editor.getByTestId('ingress-editor-mode-code').click();
      await expect(editor.getByTestId('ingress-code')).toContainText(`hostname = "${host}"`);
      await expect(editor.getByTestId('ingress-code')).toContainText('container_port = 8080');
      await expect(page.getByTestId('network-tab-dirty')).toBeVisible();
      await editor.getByTestId('ingress-save').click();
      await expect(editor).toHaveCount(0);
      await expect(panel.getByTestId(`ingress-deployment-${host}`)).toHaveText(deployment.name);
      await expect(panel.getByTestId(`ingress-routes-${host}`)).toHaveText('/ → 8080');
      await panel.getByTestId(`ingress-edit-${host}`).click();
      await expect(editor.getByTestId('ingress-code')).toContainText('container_port = 8080');
      await editor.getByTestId('ingress-editor-mode-ui').click();
      await expect(editor.getByLabel('Hostname', {exact: true})).toBeDisabled();
      await editor.getByLabel('Protocol', {exact: true}).selectOption('tls');
      await editor.getByLabel('Container port', {exact: true}).fill('8443');
      await editor.getByTestId('ingress-save').click();
      await expect(editor).toHaveCount(0);
      await expect(panel.getByTestId(`ingress-routes-${host}`)).toHaveText('TLS passthrough · 443 → 8443');
      await page.getByTestId('nav-status').click();
      const inspector = page.getByTestId('deployment-inspector');
      await page.locator('tr').filter({hasText: deployment.name}).filter({hasText: deployment.machine}).first().locator('td').first().click();
      await expect(inspector.getByTestId('deployment-ingress')).toContainText(host);
      await expect(inspector.getByTestId('deployment-ingress')).toContainText('TLS passthrough');
      await expect(inspector.getByRole('button', {name: 'Add hostname'})).toHaveCount(0);
      await inspector.getByLabel('Close inspector').click();
      await deleteIngress(page, host);
      await expectDeploymentConfigVersion(page, {...deployment, version: 1});
    });
    await updateNixDockerDeployment(page, {...deployment, env: {MARK: 'new-version'}});
    await expectDeploymentConfigVersion(page, {...deployment, version: 2});
    await test.step('the agent writes the deployment and reads the name of a law that refuses a write', async () => {
      expect(python(`
c.resume()
find = lambda: next(e for e in c.state().entities("Deployment").values() if e.value["name"] == "${deployment.name}")
d = find()
spec = d.value["spec"]["ContainerSpec"]
assert c.input_digest(spec["container"]["source"]) == spec["input_digest"]
d.value["scheduling"]["restart_generation"] += 1
try:
    c.update(d)
except od.Refused as refusal:
    print(refusal.laws)
d = find()
d.value["spec"]["ContainerSpec"]["container"]["runtime"]["override_command"] = ["true"]
c.update(d)
d = find()
print(d.version, d.value["spec"]["ContainerSpec"]["container"]["runtime"]["override_command"])
`)).toBe("['Deployment.Scheduling.restart_needs_running']\n3 ['true']");
      await expectDeploymentConfigVersion(page, {...deployment, version: 3});
    });
    await deleteDeployment(page, deployment);
    await removeClusterAccount(page);
  });
  await test.step('open metrics and logs', async () => {
    await page.getByTestId('nav-metrics').click();
    await expect(page.getByTestId('metrics-panel-overview')).toBeVisible();
    await page.getByTestId('nav-logs').click();
    await expect(page.getByTestId('logs-space-filter')).toBeVisible();
  });
  expect(wasm, 'the WASM client was loaded').not.toHaveLength(0);
  expect(legacy, 'all application operations used Rust tunnels').toEqual([]);
  expect(failures).toEqual([]);
});

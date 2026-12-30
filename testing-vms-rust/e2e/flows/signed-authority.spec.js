import {expect, test} from '@playwright/test';
import {join} from 'node:path';
import {spawn, spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {
  checkDestinationPolicyAccess, openRootKeyPage, createNodeInvite, acceptWaitingWorker, revokeNodeInvite, createSecret, selectExplorerRow,
  renameExplorerSelection, rotateSecret, moveExplorerSelectionToSpace, expectExplorerPath, deleteExplorerSelection,
} from '../helpers/ui.js';
import {accessEditor, grantSpaceAdmin, startRule} from '../helpers/access.js';
import {installVirtualAuthenticator} from '../helpers/webauthn.js';
import {observeTunnel} from '../helpers/tunnel.js';
import {credentialAttempts} from '../helpers/credentialRate.js';

// A copy can race a root publication. Poll again if no valid snapshot
// was available while the worker was updating its file.
function replay(data, credential) {
  const probe = spawnSync(process.env.OPD_WORKER_PROBE, ['head', data, credential?.toString('hex') || ''], {encoding: 'utf8'});
  if (probe.error) throw probe.error;
  return probe.status === 0 ? JSON.parse(probe.stdout) : {};
}

test('root admission, passkey sign-in, signed write and explicit logout', async ({page}) => {
  test.setTimeout(60000);
  observeTunnel(page);
  const {client, authenticatorId} = await installVirtualAuthenticator(page);
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('dialog', async dialog => {
    if (dialog.type() === 'confirm' && dialog.message().startsWith('Revoke ')) return dialog.accept();
    errors.push(dialog.message());
    await dialog.dismiss();
  });
  await openRootKeyPage(page);
  await page.getByTestId('root-key-choose-create').click();
  await page.getByTestId('root-key-name-input').fill('operator');
  await page.getByTestId('credential-passkey').check();
  await page.getByTestId('root-key-create').click();
  await expect(page.getByTestId('login-passkey-button')).toBeVisible({timeout: 15000});
  await credentialAttempts();
  await page.getByTestId('login-passkey-button').click();
  await page.getByTestId('nav-spaces').click();
  await page.getByText('Add space', {exact: true}).click();
  await page.getByPlaceholder('New space name').fill('signed-space');
  await page.getByPlaceholder('New space name').press('Enter');
  await expect(page.getByRole('row', {name: /signed-space/})).toBeVisible({timeout: 10000});
  await grantSpaceAdmin(page, 'operator', 'signed-space');
  await test.step('review a grant again if its scope changes during the passkey prompt', async () => {
    const other = await page.context().newPage();
    try {
      const second = await installVirtualAuthenticator(other);
      const {credentials: [credential]} = await client.send('WebAuthn.getCredentials', {authenticatorId});
      await second.client.send('WebAuthn.addCredential', {authenticatorId: second.authenticatorId, credential});
      await other.goto('/');
      if (await other.getByTestId('login-passkey-button').isVisible()) {
        await credentialAttempts();
        await other.getByTestId('login-passkey-button').click();
      }
      const propose = async (tab, permission) => {
        await tab.getByTestId('nav-users').click();
        await tab.getByRole('button', {name: 'Grant access to operator', exact: true}).click();
        const editor = accessEditor(tab);
        await editor.getByLabel('Scope').selectOption({label: 'signed-space'});
        await startRule(tab, editor, permission);
        await editor.getByRole('button', {name: 'Create grant'}).click();
        return editor;
      };
      await page.evaluate(() => {
        const sign = navigator.credentials.get.bind(navigator.credentials);
        navigator.credentials.get = async options => {
          navigator.credentials.get = sign;
          await new Promise(resolve => { window.answerGrantPrompt = resolve; });
          return sign(options);
        };
      });
      const pending = await propose(page, 'secret.view');
      await page.waitForFunction(() => !!window.answerGrantPrompt);
      const intervening = await propose(other, 'plain_value.view');
      await expect(intervening).toBeHidden();
      await page.bringToFront();
      await page.evaluate(() => window.answerGrantPrompt());
      await expect(pending.getByRole('alert')).toContainText('Review the current state');
      await pending.getByRole('button', {name: 'Create grant'}).click();
      await expect(pending).toBeHidden();
    } finally {
      await other.close();
    }
  });
  await test.step('distinguish a shared template from a local one with the same name', async () => {
    await page.getByTestId('users-tab-templates').click();
    for (const scope of ['Shared space template', 'signed-space']) {
      await page.getByTestId('new-template-button').click();
      const editor = accessEditor(page, 'New grant template');
      await editor.getByLabel('Scope').selectOption({label: scope});
      await editor.getByLabel('Name', {exact: true}).fill('deployment_reader');
      const rule = await startRule(page, editor, 'deployment.view');
      await expect(rule.getByLabel('Target IDs')).toBeVisible({visible: scope === 'signed-space'});
      await editor.getByRole('button', {name: 'Create template'}).click();
      await expect(editor).toBeHidden();
    }
    await page.getByTestId('users-tab-users').click();
    await page.getByRole('button', {name: 'Grant access to operator', exact: true}).click();
    const editor = accessEditor(page);
    await editor.getByLabel('Scope').selectOption({label: 'signed-space'});
    const permissions = editor.getByLabel('Permissions');
    for (const group of ['Shared', 'Local']) {
      await expect(permissions.locator('optgroup[label="' + group + '"]')).toContainText('deployment_reader');
    }
    await editor.getByRole('button', {name: 'Close'}).click();
  });
  await test.step('sign independent space and cluster account changes and switch between grants', async () => {
    await page.getByTestId('nav-users').click();
    await page.getByTestId('users-tab-accounts').click();
    const space = 'service-account';
    const cluster = 'cluster-service-account';
    for (const [scope, kind] of [['signed-space', space], ['Cluster', cluster]]) {
      await page.getByTestId('service-account-add').click();
      await page.getByTestId('service-account-space').selectOption({label: scope});
      await page.getByTestId('service-account-name').fill('runner');
      await page.getByTestId('service-account-save').click();
      await expect(page.getByTestId(kind + '-row-runner')).toContainText(scope);
    }
    await page.getByTestId(cluster + '-edit-runner').click();
    await page.getByTestId('service-account-name').fill('builder');
    await page.getByTestId('service-account-save').click();
    await expect(page.getByTestId(space + '-row-runner')).toBeVisible();
    await page.getByTestId(cluster + '-grant-builder').click();
    const editor = accessEditor(page);
    const scope = editor.getByLabel('Scope');
    const subjects = editor.getByLabel('Subject type');
    const selected = editor.getByRole('listbox').locator('option:checked');
    const rule = await startRule(page, editor, 'cluster_service_account.run_as');
    await rule.getByLabel('Target IDs').fill('1');
    await rule.getByRole('combobox').first().selectOption({label: 'node'});
    await expect(rule.getByLabel('Target IDs')).toBeHidden();
    await rule.getByRole('combobox').first().selectOption({label: 'cluster service account'});
    await expect(rule.getByLabel('Target IDs')).toHaveValue('');
    await scope.selectOption({label: 'signed-space'});
    await expect(editor.getByTestId('grant-rule')).toHaveCount(0);
    await expect(selected).toHaveText('builder');
    await subjects.selectOption({label: 'Space service accounts'});
    await expect(selected).toHaveCount(0);
    await editor.getByRole('listbox').selectOption({label: 'runner'});
    await scope.selectOption({label: 'Cluster'});
    await expect(subjects).toHaveValue('exactUsers');
    await expect(selected).toHaveCount(0);
    await scope.selectOption({label: 'signed-space'});
    await subjects.selectOption({label: 'Cluster service accounts'});
    await expect(selected).toHaveText('builder');
    await editor.getByLabel('Permissions').selectOption({label: 'space_admin'});
    await editor.getByLabel('service accounts IDs').fill('1');
    await editor.getByRole('button', {name: 'Create grant'}).click();
    await expect(editor.getByRole('alert')).toContainText('Only users');
    await editor.getByLabel('Permissions').selectOption({label: 'Direct rules'});
    await expect(editor.getByLabel('service accounts IDs')).toHaveCount(0);
    await editor.getByLabel('Name', {exact: true}).fill('builder_read');
    await startRule(page, editor, 'secret.view');
    await editor.getByRole('button', {name: 'Create grant'}).click();
    await expect(page.getByTestId(cluster + '-grants-builder')).toHaveText('builder_read');
    await expect(page.getByTestId(space + '-grants-runner')).toHaveText('no grants');
    await page.getByTestId('users-tab-grants').click();
    await page.getByRole('button', {name: 'Delete builder_read', exact: true}).click();
    await page.getByRole('button', {name: 'Delete', exact: true}).click();
    await expect(page.getByRole('button', {name: 'Delete builder_read', exact: true})).toHaveCount(0);
    await page.getByTestId('users-tab-accounts').click();
    for (const [kind, name] of [[space, 'runner'], [cluster, 'builder']]) {
      await page.getByTestId(kind + '-delete-' + name).click();
      await page.getByTestId('service-account-delete-confirm').click();
      await expect(page.getByTestId(kind + '-row-' + name)).toHaveCount(0);
    }
  });
  await test.step('sign a placement edit, a new secret value and a cross-space move', async () => {
    await page.getByTestId('users-tab-users').click();
    await grantSpaceAdmin(page, 'operator', 'global');
    await createSecret(page, {name: 'signed.message', space: 'signed-space', value: 'browser-kept-value'});
    await selectExplorerRow(page, 'signed.message');
    await renameExplorerSelection(page, 'signed.renamed');
    await expectExplorerPath(page, 'signed-space/signed.renamed');
    const row = page.getByRole('row', {name: /signed\.renamed/});
    await expect(row).toContainText('v1');
    await page.getByRole('button', {name: 'Reveal value', exact: true}).click();
    await expect(page.getByText('browser-kept-value', {exact: true})).toBeVisible();
    await rotateSecret(page, {name: 'signed.renamed', value: 'second-version'});
    await expect(row).toContainText('v2');
    await selectExplorerRow(page, 'signed.renamed');
    await moveExplorerSelectionToSpace(page, {space: 'global', referrers: []});
    await expectExplorerPath(page, 'global/signed.renamed');
    await expect(row).toContainText('v1');
    await page.getByRole('button', {name: 'Reveal value', exact: true}).click();
    await expect(page.getByText('second-version', {exact: true})).toBeVisible();
    await deleteExplorerSelection(page);
    await expect(row).toHaveCount(0);
  });
  const data = join(process.env.OPD_SELF_HOSTED_DIR, 'worker');
  await test.step('register a signed node invitation, approve and replay on a new worker', async () => {
    const label = 'signed workers';
    const {link: first, genesis} = await createNodeInvite(page, {label, handoff: false});
    await page.locator('[data-testid^="node-invite-new-link-"]').click();
    const link = await page.getByTestId('node-invite-link').innerText();
    expect(new URL(link).hash !== new URL(first).hash).toBe(true);
    expect(new URL(link).search).toBe(new URL(first).search);
    await page.getByTestId('node-invite-done').click();
    const bad = new URL(link);
    bad.searchParams.set('ca', 'sha256:' + '0'.repeat(64));
    const invalid = spawn(join(process.env.OPD_BIN_DIR, 'opendeploy-node'), [
      'worker', '--enroll-only', '--trusted-genesis', genesis, '--data-dir', data, '--cluster-addr', process.env.OPD_CLUSTER_ADDR,
    ], {env: {...process.env, OPENDEPLOY_NODE_INVITE: bad.href}});
    let error = '';
    invalid.stderr.on('data', chunk => { error += chunk; });
    const [exit] = await once(invalid, 'close');
    await credentialAttempts();
    expect(exit).not.toBe(0);
    expect(error.includes('invalid node invite URL')).toBe(true);
    const worker = spawn(join(process.env.OPD_BIN_DIR, 'opendeploy-node'), [
      'worker', '--observe-only', '--trusted-genesis', genesis, '--verify-history', '--data-dir', data, '--cluster-addr', process.env.OPD_CLUSTER_ADDR,
    ], {env: {...process.env, OPENDEPLOY_NODE_INVITE: link, OPENDEPLOY_UNDERLAY_ADDRESS: '127.0.0.1'},
      stdio: ['ignore', 'pipe', 'inherit']});
    const closed = once(worker, 'close');
    const lines = createInterface({input: worker.stdout})[Symbol.asyncIterator]();
    try {
      const {value} = await lines.next();
      expect(value).toMatch(/^Worker identity /);
      const [machineID] = value.slice('Worker identity '.length).split(' ');
      expect((await lines.next()).value).toBe('Enrollment requested');
      await acceptWaitingWorker(page, {machineID, workerName: 'signed-worker', expectNoPending: true});
      await revokeNodeInvite(page, {label, expectedUses: 1, members: ['signed-worker']});
      await expect.poll(() => replay(data).head).toBeGreaterThan(0);
    } finally {
      worker.kill();
      await closed;
    }
  });
  await page.getByTestId('nav-users').click();
  await page.getByTestId('users-tab-users').click();
  await page.getByTestId('invite-users-button').click();
  await page.getByTestId('link-choice-invite').click();
  await page.getByTestId('invite-label-input').fill('Signed guest');
  await page.getByTestId('invite-create').click();
  const guest = await page.context().browser().newContext();
  const recipient = await guest.newPage();
  const guestDevice = await installVirtualAuthenticator(recipient);
  const guestKeys = (method, args = {}) => guestDevice.client.send('WebAuthn.' + method, {
    authenticatorId: guestDevice.authenticatorId, ...args,
  });
  let previous;
  const row = page.locator('[data-testid^="user-row-"]').filter({hasText: 'signed-guest'});
  for (const kind of ['invite', 'recover']) {
    if (kind === 'recover') {
      await row.locator('[data-testid^="user-recover-"]').click();
      await page.getByTestId('recovery-create').click();
    }
    const link = new URL(await page.getByTestId('user-link').innerText());
    expect(link.pathname).toBe('/' + kind + '/signed');
    expect(link.hash.length).toBeGreaterThan(50);
    await page.getByTestId('user-link-done').click();
    // The link is submitted twice below.
    await credentialAttempts(5);
    await recipient.goto(link.href);
    if (kind === 'invite') await recipient.getByTestId('landing-name-input').fill('signed-guest');
    else await expect(recipient.getByTestId('landing-recovery-intro')).toContainText('signed-guest');
    // Cancelling the first prompt must leave the link usable for another
    // attempt, including a single-use recovery.
    await recipient.evaluate(() => {
      const create = navigator.credentials.create.bind(navigator.credentials);
      navigator.credentials.create = async () => {
        navigator.credentials.create = create;
        throw new DOMException('Cancelled', 'NotAllowedError');
      };
    });
    await recipient.getByTestId('landing-submit').click();
    await expect(recipient.getByTestId('landing-error')).toContainText('Passkey registration');
    await recipient.getByTestId('landing-submit').click();
    await expect(recipient.getByTestId('landing-pending')).toBeVisible();
    await row.locator('[data-testid^="user-approve-"]').click();
    await page.getByTestId('approve-confirm').click();
    await expect(page.getByTestId('approve-overlay')).toBeHidden();
    if (kind === 'invite') {
      [previous] = (await guestKeys('getCredentials')).credentials;
      await credentialAttempts();
      await recipient.goto('/login');
      await recipient.getByTestId('login-passkey-button').click();
      await expect(recipient.getByTestId('nav-sign-out')).toBeVisible();
      // No writes were made in this session. Sign out with just the read bearer.
      await recipient.getByTestId('nav-sign-out').click();
      await expect(recipient.getByTestId('login-passkey-button')).toBeVisible();
      await guestKeys('clearCredentials');
    }
  }
  await credentialAttempts(3);
  await recipient.reload();
  await expect(recipient.getByTestId('landing-error')).toBeVisible();
  const [replacement] = (await guestKeys('getCredentials')).credentials;
  expect(previous.userHandle).toBeTruthy();
  expect(replacement.userHandle).toBe(previous.userHandle);
  expect(replacement.credentialId).not.toBe(previous.credentialId);
  await guestKeys('clearCredentials');
  await guestKeys('addCredential', {credential: previous});
  await recipient.goto('/login');
  await recipient.getByTestId('login-passkey-button').click();
  await expect(recipient.getByTestId('login-error')).toBeVisible();
  await guestKeys('clearCredentials');
  await guestKeys('addCredential', {credential: replacement});
  await recipient.getByTestId('login-passkey-button').click();
  await expect(recipient.getByTestId('nav-sign-out')).toBeVisible();
  await test.step('the destination space controls network policy visibility and deletion', async () => {
    await grantSpaceAdmin(page, 'signed-guest', 'signed-space');
    await checkDestinationPolicyAccess(page, recipient, 'signed-space');
    await page.getByTestId('nav-users').click();
  });
  await guest.close();
  await page.getByTestId('users-tab-you').click();
  const name = page.getByTestId('account-name-input');
  await name.fill('signed-administrator');
  await page.getByRole('button', {name: 'Save username'}).click();
  await expect(page.getByText('Username changed.', {exact: true})).toBeVisible();
  // Use a separate authenticator for the new credential. The first
  // authenticator then endorses it with the existing administrator key.
  const {credentials: [credential]} = await client.send('WebAuthn.getCredentials', {authenticatorId});
  await client.send('WebAuthn.clearCredentials', {authenticatorId});
  let newId;
  await page.exposeFunction('insertOriginalKey', async () => {
    const {credentials: [added]} = await client.send('WebAuthn.getCredentials', {authenticatorId});
    newId = Buffer.from(added.credentialId, 'base64');
    await client.send('WebAuthn.clearCredentials', {authenticatorId});
    await client.send('WebAuthn.addCredential', {authenticatorId, credential});
  });
  await page.evaluate(() => {
    const create = navigator.credentials.create.bind(navigator.credentials);
    navigator.credentials.create = async options => {
      const registration = await create(options);
      await window.insertOriginalKey();
      return registration;
    };
  });
  const credentials = page.locator('[data-testid^="account-key-"]:not(button)');
  await expect(credentials).toHaveCount(1);
  const original = await credentials.getAttribute('data-testid');
  await page.getByTestId('account-passkey-add').click();
  await expect(credentials).toHaveCount(2);
  const added = credentials.and(page.locator(`:not([data-testid="${original}"])`));
  await added.getByRole('button', {name: 'Revoke'}).click();
  await page.getByTestId(original.replace('account-key-', 'signing-passkey-')).click();
  await expect(credentials).toHaveCount(1);
  await expect(added).toHaveCount(0);
  // Resume the enrolled verifier from its accepted prefix. The local worker
  // on the leader consumes projections and does not store credential history.
  const bearer = await page.evaluate(() => localStorage.getItem('opendeploy.session'));
  expect(Boolean(bearer)).toBe(true);
  const verifier = spawn(join(process.env.OPD_BIN_DIR, 'opendeploy-node'), [
    'worker', '--observe-only', '--verify-history', '--data-dir', data, '--cluster-addr', process.env.OPD_CLUSTER_ADDR,
  ], {env: {...process.env, OPENDEPLOY_UNDERLAY_ADDRESS: '127.0.0.1'}, stdio: ['ignore', 'ignore', 'inherit']});
  const done = once(verifier, 'close');
  try {
    let before;
    await expect.poll(() => {
      const state = replay(data, newId);
      before = state.head;
      return state.matches;
    }, {timeout: 10000}).toBe(2);
    await page.getByTestId('nav-sign-out').click();
    await expect(page.getByTestId('login-passkey-button')).toBeVisible();
    await expect.poll(() => replay(data).head).toBeGreaterThan(before);
  } finally {
    verifier.kill();
    await done;
  }
  expect(errors).toEqual([]);
  await page.evaluate(value => localStorage.setItem('opendeploy.session', value), bearer);
  await page.goto('/');
  await expect(page.getByTestId('login-passkey-button')).toBeVisible();
});

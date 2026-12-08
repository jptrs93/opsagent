import {expect, test} from '@playwright/test';
import {Buffer} from 'node:buffer';
import crypto from 'node:crypto';
import fs from 'node:fs';
import https from 'node:https';
import path from 'node:path';
import {expectTLSProbeRejected} from './httpsClient.js';

const LONG_UI_TIMEOUT = 15_000;
const WORKER_REQUEST_TIMEOUT = 120_000;
// A create and an update of a deployment are mutations of the one write.
const DEPLOYMENT_UPDATE_PATHS = new Set(['/v1/write']);
// Commit discovery fetches from the repo remote, and the first fetch against a
// fresh cluster is cold: measured at ~4.5s on the mock mirror, which does not
// support `--filter`, against 0.02s for every fetch after it. A 5s budget sat
// on that cliff and failed the first deployment of a run. The polls here exit
// as soon as the expected count is reached, so headroom costs nothing.
const VALIDATE_REQUEST_TIMEOUT = 30_000;
const LOG_OUTPUT_TIMEOUT = 120_000;
const LOG_OUTPUT_POLL_TIMEOUT = 1_500;
const DEPLOYMENT_RUNNING_TIMEOUT = 180_000;
const PREPARATION_TIMEOUT = 180_000;
const RUNNER_START_TIMEOUT = 60_000;
const RESTART_TIMEOUT = 120_000;
const UPGRADE_TIMEOUT = 180_000;
const RELEASE_OPTIONS_TIMEOUT = 60_000;
const BACKUP_RESTORE_TIMEOUT = 120_000;
const ASSET_UPLOAD_TIMEOUT = 120_000;
const PGBACKREST_TIMEOUT = 300_000;
const ARCHIVE_TIMEOUT = 300_000;
const MINIO_BUCKET_SETUP_DELAY = 8_000;
const STABLE_CHECK_DELAY = 200;

const BACKUP_RESTORE_DEFAULTS = {
  minioDeploymentName: 'minio-backup',
  minioImage: process.env.OPD_MINIO_IMAGE || 'docker.io/bitnamilegacy/minio:latest',
  minioRootUserSecret: 'minio-root-user',
  minioRootPasswordSecret: 'minio-root-password',
  minioRootUser: 'opendeploy',
  minioRootPassword: 'opendeploy-minio-password',
  bucket: 'opendeploy-e2e-backup',
  path: 'opendeploy/e2e-primary',
  largeAssetPath: 'opendeploy/e2e-assets',
  archivePath: 'opendeploy/e2e-archive',
  region: 'us-east-1',
  endpoint: process.env.OPD_BACKEND_S3_ENDPOINT || 'http://opendeploy-secondary:9000',
  statePath: process.env.OPD_BACKUP_RESTORE_STATE || '/e2e/test-results/backup-restore.env',
};

export const NETWORKING_HOST = '2';
export const NETWORKING_VIRTUAL = '1';
export const PORT_FORWARD_TCP = '1';
export const PORT_FORWARD_UDP = '2';
export const UPGRADE_RECREATE = '1';
export const UPGRADE_ROLLOVER = '2';

let e2eObjectStorageReady = false;

async function step(name, fn) {
  return test.step(name, fn);
}

// The root key of the cluster: the one the installer printed until a case
// rotates it, then the one the rotation answered with.
let rootKey = process.env.OPD_ROOT_KEY || '';
export const OPERATOR_PASSWORD = 'e2e-operator-password';

// openRootKeyPage opens the root key page and gets past the key step, leaving
// the page on the choice between creating and recovering a cluster admin.
export async function openRootKeyPage(page) {
  await page.goto('/root-key');
  await page.getByTestId('root-key-input').fill(rootKey);
  await page.getByTestId('root-key-continue').click();
  await expect(page.getByTestId('root-key-choose-create')).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

// saveShownRootKey reads the root key from the dialog that shows it once,
// keeps it for the later cases, and closes the dialog.
async function saveShownRootKey(page) {
  const dialog = page.getByTestId('root-key-dialog');
  await expect(dialog).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const shown = ((await dialog.getByTestId('root-key-value').textContent()) || '').trim();
  expect(shown).not.toBe('');
  expect(shown).not.toBe(rootKey);
  rootKey = shown;
  await dialog.getByTestId('root-key-saved').click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  return shown;
}

// skipPasskeyOffer leaves the passkey step a page shows after it set
// credentials, when the browser offers passkeys at all.
export async function skipPasskeyOffer(page, after) {
  const skip = page.getByTestId('passkey-skip');
  await expect(skip.or(after).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
  if (await skip.isVisible()) await skip.click();
  await expect(after).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

// bootstrapFirstUser creates a cluster administrator from the login screen:
// the root key creates the user and signs it in, and a passkey is then
// registered from the You tab so later cases can sign in without the
// password. The first administrator of a cluster is asked to rotate the root
// key the installer printed, and does: expectRotation says whether this user
// is that one.
export async function bootstrapFirstUser(page, {username = 'E2E Operator', userPassword = OPERATOR_PASSWORD, expectRotation = true} = {}) {
  await openRootKeyPage(page);
  await page.getByTestId('root-key-choose-create').click();
  await page.getByTestId('root-key-name-input').fill(username);
  await page.getByTestId('root-key-password-input').fill(userPassword);
  await page.getByTestId('root-key-create').click();
  const addDeployment = byTestId(page, 'add-deployment-button', page.getByRole('button', {name: 'Add deployment'}));
  await skipPasskeyOffer(page, addDeployment);
  const prompt = page.getByTestId('root-key-prompt');
  if (expectRotation) {
    await expect(prompt).toBeVisible({timeout: LONG_UI_TIMEOUT});
    const installerKey = rootKey;
    await prompt.getByTestId('root-key-prompt-rotate').click();
    await saveShownRootKey(page);
    await expect(prompt).toHaveCount(0);
    await expectRootKeyRefused(page, installerKey);
  } else {
    await expect(prompt).toHaveCount(0);
  }
  await registerPasskeyFromAccount(page);
}

// expectRootKeyRefused checks in a fresh browser context that a root key no
// longer opens the root key page.
async function expectRootKeyRefused(page, key) {
  const context = await page.context().browser().newContext({
    baseURL: process.env.OPD_BASE_URL || 'http://localhost:8080',
    ignoreHTTPSErrors: process.env.OPD_IGNORE_HTTPS_ERRORS === 'true',
  });
  try {
    const fresh = await context.newPage();
    await fresh.goto('/root-key');
    await fresh.getByTestId('root-key-input').fill(key);
    await fresh.getByTestId('root-key-continue').click();
    await expect(fresh.getByTestId('root-key-error')).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await expect(fresh.getByTestId('root-key-choose-create')).toHaveCount(0);
  } finally {
    await context.close();
  }
}

// registerPasskeyFromAccount adds a passkey for the signed-in user from
// Users & access › You and returns to the deployments page.
export async function registerPasskeyFromAccount(page) {
  await byTestId(page, 'nav-users', page.getByText('Users')).click();
  await page.getByTestId('users-tab-you').click();
  const panel = page.getByTestId('account-panel');
  await expect(panel).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await panel.getByTestId('account-passkey-add').click();
  await expect(panel.locator('[data-testid^="account-passkey-"]:not([data-testid="account-passkey-add"])').first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  await expect(byTestId(page, 'add-deployment-button', page.getByRole('button', {name: 'Add deployment'}))).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

export async function signOutAndLoginWithPasskey(page) {
  await byTestId(page, 'nav-sign-out', page.getByText('Sign out')).click();
  const loginButton = byTestId(page, 'login-passkey-button', page.getByRole('button', {name: 'Sign in with passkey'}));
  await expect(loginButton).toBeVisible();
  await loginButton.click();
  await expect(byTestId(page, 'add-deployment-button', page.getByRole('button', {name: 'Add deployment'}))).toBeVisible();
}

export async function signInWithPassword(page, {username, password}) {
  await byTestId(page, 'login-username-input', page.getByPlaceholder('Username')).fill(username);
  await byTestId(page, 'login-password-input', page.getByPlaceholder('Password')).fill(password);
  await byTestId(page, 'login-password-button', page.getByRole('button', {name: 'Sign in', exact: true})).click();
}

// passwordLoginRoundTrip signs out, fails a password login on purpose, signs
// in with the operator's own password, then signs out and returns through
// the passkey so later cases keep running as the original user.
export async function passwordLoginRoundTrip(page, {username = 'E2E Operator', password = OPERATOR_PASSWORD} = {}) {
  await byTestId(page, 'nav-sign-out', page.getByText('Sign out')).click();
  await signInWithPassword(page, {username, password: 'not the password'});
  await expect(page.getByText('Invalid username or password')).toBeVisible();
  await signInWithPassword(page, {username, password});
  await expect(byTestId(page, 'add-deployment-button', page.getByRole('button', {name: 'Add deployment'}))).toBeVisible();

  await signOutAndLoginWithPasskey(page);
}

export async function configureGithubToken(page, token) {
  if (!token) return;
  await byTestId(page, 'nav-settings', page.getByText('Settings')).click();
  const row = page.getByRole('row', {name: /GitHub token/});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByRole('button', {name: 'Create secret'}).click();

  const dialog = page.getByTestId('create-secret-overlay').getByRole('dialog');
  await expect(dialog).toBeVisible();
  await dialog.getByLabel('Secret name').fill('opendeploy.config.github_token');
  await fillCodeEditor(dialog, 'Value for new secret', token);
  await dialog.getByRole('button', {name: 'Add secret'}).click();

  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByText('Unsaved changes')).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await page.getByRole('button', {name: 'Save changes'}).click();
  await expect(page.getByText('Unsaved changes')).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function expectOpenDeployLogs(page) {
  await byTestId(page, 'nav-logs', page.getByText('Logs')).click();
  // The multi-select space filter defaults to every space visible; make sure
  // the system space is checked so the agent and the proxy of each node are
  // listed.
  const spaceFilter = page.getByTestId('logs-space-filter');
  await expect(spaceFilter).toBeVisible();
  await spaceFilter.click();
  const systemRow = page.getByTestId('logs-space-filter-row-0');
  await expect(systemRow).toBeVisible({timeout: LONG_UI_TIMEOUT});
  if (await systemRow.getAttribute('aria-checked') !== 'true') await systemRow.click();
  await page.mouse.click(2, 2);
  await expect(systemRow).toBeHidden();

  await selectPrimaryNodeLogsDeployment(page, 'opendeploy-agent');
  await expectOutputText(page, 'opendeploy starting primary');

  // Filtered search: every matching record must carry the search phrase.
  await expectFilteredLogSearch(page, 'starting primary');
  // Same filter through an explicit quick range.
  await page.getByTestId('logs-time-button').click();
  await page.getByRole('button', {name: 'Last hour'}).click();
  await expectFilteredLogSearch(page, 'starting primary');
  await resetLogSearchFilters(page);

  await selectPrimaryNodeLogsDeployment(page, 'opendeploy-proxy');
  await expectOutputText(page, 'starting opendeploy-net');
}

// Every node has its own agent and proxy, listed as opendeploy-agent and
// opendeploy-proxy, and the menu names the node beside each. Searching by
// node name narrows to the primary's.
async function selectPrimaryNodeLogsDeployment(page, name) {
  const select = page.getByTestId('logs-deployment-select');
  await select.click();
  await page.getByTestId('logs-deployment-select-search').fill(`${name} primary`);
  const option = page.getByTestId('logs-deployment-select-menu')
    .getByRole('menuitemradio')
    .filter({has: page.getByText(name, {exact: true})});
  await expect(option, `expected the primary node's ${name} deployment option`).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
  const before = await select.getAttribute('data-value');
  await option.click();
  await expect(select).not.toHaveAttribute('data-value', before || '');
}

// The results table is virtualised, so full-result assertions read the page's
// __logsResult test hook rather than the DOM.
async function logsResultText(page) {
  return await page.evaluate(() =>
    (window.__logsResult?.records || []).map(r => r.msg).join('\n'));
}

// Clicking search only issues the request. The hook is cleared first so a
// later read cannot observe the previous search's records: the page drops
// stale responses by generation, so whatever repopulates it belongs to this
// search.
async function setLogsQuery(page, query) {
  const input = page.getByTestId('logs-query-input');
  await input.fill(query);
  await page.evaluate(() => { window.__logsResult = null; });
  await page.getByTestId('logs-search-button').click();
}

const quoteLogsPhrase = (text) => `"${text}"`;

async function expectFilteredLogSearch(page, searchStr) {
  await setLogsQuery(page, quoteLogsPhrase(searchStr));
  // Not expectOutputText: the pre-search view usually already contains the
  // phrase, so visible text is no evidence that this search has landed. Wait
  // on the hook itself. -1 means the response is still in flight; 0 means it
  // landed empty, so re-issue the search the way expectOutputText does in
  // case the records have not been ingested yet.
  await expect.poll(async () => {
    const count = await page.evaluate(() => window.__logsResult?.records?.length ?? -1);
    if (count === 0) {
      await page.evaluate(() => { window.__logsResult = null; });
      await page.getByTestId('logs-search-button').click();
    }
    return count;
  }, {
    message: `expected filtered log search for ${searchStr} to return records`,
    timeout: LOG_OUTPUT_TIMEOUT,
  }).toBeGreaterThan(0);
  const lines = (await logsResultText(page)).split('\n').filter(line => line.trim() !== '');
  expect(lines.length, 'expected filtered log search to return records').toBeGreaterThan(0);
  for (const line of lines) {
    expect(line.toLowerCase(), `expected every matching record to contain ${searchStr}`).toContain(searchStr.toLowerCase());
  }
}

async function resetLogSearchFilters(page) {
  await setLogsQuery(page, '');
}

async function openEnrollments(page) {
  await byTestId(page, 'nav-cluster', page.getByText('Machines')).click();
  await page.getByTestId('nodes-tab-enrollments').click();
  await expect(page.getByRole('heading', {name: 'Pending requests'})).toBeVisible();
}

// copiedText clicks a copy button and returns the text it copied. The page
// is given a stand-in for the clipboard, so the read needs no permission
// and no secure context.
export async function copiedText(page, button) {
  await page.evaluate(() => {
    window.__opdCopied = '';
    Object.defineProperty(navigator, 'clipboard', {configurable: true, value: {writeText: async (text) => { window.__opdCopied = text; }}});
  });
  await button.click();
  await expect.poll(() => page.evaluate(() => window.__opdCopied), {timeout: LONG_UI_TIMEOUT}).not.toBe('');
  return page.evaluate(() => window.__opdCopied);
}

function nodeInviteRow(page, label) {
  return page.locator('[data-testid^="node-invite-row-"]').filter({hasText: label});
}

// createNodeInvite makes a node invite in the UI and hands its link to the
// orchestrator, which sets it on the workers. The workers were installed
// before a user existed, with an invite the primary does not hold.
export async function createNodeInvite(page, {label} = {}) {
  await openEnrollments(page);
  await page.getByTestId('node-invite-open').click();
  const dialog = page.getByTestId('node-invite-overlay');
  await expect(dialog).toBeVisible();
  await dialog.getByTestId('node-invite-label-input').fill(label);
  await dialog.getByTestId('node-invite-create').click();
  const link = (await dialog.getByTestId('node-invite-link').innerText({timeout: LONG_UI_TIMEOUT})).trim();
  expect(link, 'the link names the invite path, a node invite token and the fingerprint of the cluster CA')
    .toMatch(/^https?:\/\/[^/]+\/node-invite\/n_\d+\.[^?]+\?ca=sha256:[0-9a-f]{64}$/);
  const command = await dialog.getByTestId('node-invite-command').innerText();
  expect(command).toContain('install_secondary.sh');
  expect(command).toContain(`--invite "${link}"`);
  expect(command).toContain('--cluster-addr');
  await dialog.getByTestId('node-invite-done').click();
  await expect(dialog).toBeHidden();
  const row = nodeInviteRow(page, label);
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await expect(row.locator('[data-testid^="node-invite-status-"]')).toHaveText('Open');
  await expect(row.locator('[data-testid^="node-invite-uses-"]')).toHaveText('0 of 1000');
  expect(await copiedText(page, row.locator('[data-testid^="node-invite-copy-link-"]')), 'the row of the invite copies its link again').toBe(link);
  const words = (text) => text.replace(/\s+/g, ' ').trim();
  expect(words(await copiedText(page, row.locator('[data-testid^="node-invite-copy-command-"]'))), 'the row of the invite copies its install command again').toBe(words(command));
  const statePath = process.env.OPD_NODE_INVITE_STATE || '/e2e/test-results/node-invite.env';
  fs.writeFileSync(statePath, `# Generated by the node invite E2E case for the orchestrator.\nOPD_NODE_INVITE_LINK=${shellQuote(link)}\n`);
  console.log('[opendeploy-e2e] node invite link handed to the orchestrator');
}

// revokeNodeInvite revokes the invite and checks what it counted: the nodes
// that requested enrolment with it.
export async function revokeNodeInvite(page, {label, expectedUses, members = []} = {}) {
  await openEnrollments(page);
  const row = nodeInviteRow(page, label);
  await expect(row.locator('[data-testid^="node-invite-uses-"]')).toHaveText(`${expectedUses} of 1000`, {timeout: LONG_UI_TIMEOUT});
  await row.locator('[data-testid^="node-invite-revoke-"]').click();
  const dialog = page.getByTestId('node-invite-revoke-overlay');
  await expect(dialog).toBeVisible();
  await dialog.getByTestId('node-invite-revoke-overlay-confirm').click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(row.locator('[data-testid^="node-invite-status-"]')).toHaveText('Revoked', {timeout: LONG_UI_TIMEOUT});
  await expect(row.locator('[data-testid^="node-invite-revoke-"]')).toHaveCount(0);
  await expect(row.locator('[data-testid^="node-invite-copy-link-"]')).toHaveCount(0);
  for (const member of members) {
    await expect(await clusterMachineRow(page, member), `${member} stays a member after the revoke`).toContainText('connected', {timeout: LONG_UI_TIMEOUT});
  }
}

export async function acceptWaitingWorker(page, {machineID, workerName, expectNoPending = false} = {}) {
  if (!machineID) throw new Error('worker machine ID is required');
  if (!workerName) throw new Error('worker name is required');
  await byTestId(page, 'nav-cluster', page.getByText('Machines')).click();
  await page.getByTestId('nodes-tab-enrollments').click();
  await expect(page.getByRole('heading', {name: 'Pending requests'})).toBeVisible();

  const requestRow = page.locator('tr').filter({hasText: machineID}).filter({hasText: 'Accept'});
  // The request arrives once the orchestrator has set the link on the
  // worker and restarted it.
  await expect(requestRow).toBeVisible({timeout: WORKER_REQUEST_TIMEOUT});
  await byTestId(requestRow, 'enrollment-node-name-input', requestRow.getByRole('textbox')).fill(workerName);
  await byTestId(requestRow, 'enrollment-accept-button', requestRow.getByRole('button', {name: 'Accept'})).click();

  await expect(requestRow).toBeHidden({timeout: LONG_UI_TIMEOUT});
  if (expectNoPending) await expect(page.getByText('No pending requests', {exact: true})).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const workerRow = await clusterMachineRow(page, workerName);
  await expect(workerRow).toContainText('connected', {timeout: LONG_UI_TIMEOUT});
  // The accept states the release the worker runs as its proxy too; the
  // node states the proxy once its instance runs.
  if (process.env.OPD_INSTALL_VERSION) {
    await expectNodeSoftware(page, {machine: workerName, net: process.env.OPD_INSTALL_VERSION});
  }
}

export async function createNixDockerDeployment(page, {
  name = 'nixdockerbuild1',
  machine = 'worker-1',
  space,
  repo = 'github.com/jptrs93/opsagent',
  flake = 'testexamples/nixdockerbuild1/flake.nix',
  target = '',
  env = {
    OPENDEPLOY_E2E_MESSAGE: 'hello-from-playwright',
    OPENDEPLOY_E2E_COLOR: 'blue',
  },
  expectedEnv = env,
  assetMount,
  portForwarding = [],
  ingress,
  upgradeStrategy = UPGRADE_RECREATE,
  readinessTimeoutSeconds = 600,
  expectDefaultDockerImage = false,
  verifyLogs = true,
  networkingMode = NETWORKING_HOST,
  serviceAccount,
  resources,
} = {}) {
  await step(`open deployment dialog ${name}`, async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    await byTestId(page, 'add-deployment-button', page.getByRole('button', {name: 'Add deployment'})).click();
  });

  const dialog = editorPanel(page, 'create-deployment-dialog');
  await expect(dialog).toBeVisible();
  await step(`open editor tab in UI mode ${name}`, async () => {
    await expect(page.locator('[data-testid^="deployments-tab-create-"]').last()).toHaveAttribute('aria-selected', 'true');
    await selectEditorMode(dialog, 'ui');
  });

  await step(`fill deployment identity ${name}`, async () => {
    await byTestId(dialog, 'deployment-name-input', textField(dialog, 'Name')).fill(name);
    if (space) {
      const spaceSelect = byTestId(dialog, 'deployment-space-select', selectField(dialog, 'Space'));
      const spaceOption = spaceSelect.locator('option').filter({hasText: space});
      await expect(spaceOption).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
      await spaceSelect.selectOption(await spaceOption.getAttribute('value'));
    }
    await selectDeploymentNode(dialog, machine);
  });
  const sourceTypeSelect = byTestId(dialog, 'deployment-source-type-select', selectField(dialog, 'Source type'));
  if (expectDefaultDockerImage) {
    await expect(sourceTypeSelect).toHaveValue('containerImage');
  }
  await step(`select nix docker source ${name}`, () => sourceTypeSelect.selectOption('nixImageBuild'));
  const validateRequests = trackRepoValidateRequests(page);
  const repoInput = byTestId(dialog, 'deployment-repo-input', textField(dialog, 'Repository'));
  const flakeInput = byTestId(dialog, 'deployment-flake-input', textField(dialog, 'Path to flake.nix'));

  try {
    // Validation is human-triggered: typing the source issues nothing, the
    // footer's Validate lists the repository's branches and the commits of
    // main (two requests), and picking a commit checks the flake file at it.
    await step(`validate source ${name}`, async () => {
      await repoInput.fill(repo);
      await flakeInput.fill(flake);
      await flakeInput.blur();
      if (target) await byTestId(dialog, 'deployment-nix-target-input', textField(dialog, 'Flake target (optional)')).fill(target);
      await expectSourceStatus(dialog, 'Source not validated');
      await validateRequests.expectStableCount(0, 'expected no validate requests before Validate is clicked');
      await expect(dialog.getByTestId('version-select-button')).toBeDisabled();
      await dialog.getByTestId('source-validate-button').click();
      await validateRequests.expectCount(2, 'expected repository and commit listing after Validate');
      await validateRequests.expectResponseCount(2, 'expected repository and commit listing responses');
      await expectSourceStatus(dialog, 'Source valid');
    });

    await step(`select version ${name}`, async () => {
      await selectDeploymentVersion(dialog, 0);
      await validateRequests.expectCount(3, 'expected the flake check at the selected commit');
      await validateRequests.expectResponseCount(3, 'expected the flake check response');
      await expectSourceStatus(dialog, 'Source valid');
      await expect(dialog.getByTestId('version-selection')).toBeVisible();
    });

    await step(`refresh source versions ${name}`, async () => {
      const refreshButton = dialog.getByTestId('version-refresh-button');
      await expect(refreshButton).toBeEnabled();
      await refreshButton.click();
      await validateRequests.expectCount(4, 'expected one listing request for refresh');
      await validateRequests.expectResponseCount(4, 'expected the refreshed listing response');
      await expect(refreshButton).toBeEnabled({timeout: LONG_UI_TIMEOUT});
      await expect(dialog.getByTestId('version-selection')).toBeVisible();
      await expectSourceStatus(dialog, 'Source valid');
      await expect(dialog.getByText('d is not a function')).toHaveCount(0);
    });

    await step(`verify source validation settled ${name}`, () => validateRequests.expectStableCount(4, 'expected listing and flake check requests to settle'));
  } finally {
    validateRequests.stop();
  }

  await step(`configure deployment inputs ${name}`, async () => {
    await setDeploymentNetworkingMode(dialog, networkingMode);
    await setDeploymentUpgradeStrategy(dialog, {strategy: upgradeStrategy, readinessTimeoutSeconds});
    await setDeploymentPortForwarding(dialog, portForwarding);
    if (ingress !== undefined) await setDeploymentIngress(dialog, ingress);
    await setDeploymentEnvVars(dialog, env);
    if (assetMount) await setDeploymentAssetMount(dialog, assetMount);
    if (serviceAccount) await dialog.getByTestId('deployment-service-account-select').selectOption({label: serviceAccount});
    if (resources) await setDeploymentResources(dialog, resources);
  });
  await step(`submit deployment ${name}`, async () => {
    const submit = byTestId(dialog, 'create-deployment-submit', dialog.getByRole('button', {name: 'Create'}));
    await expect(dialog.getByTestId('create-validation-reason')).toHaveCount(0);
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const createResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/write';
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await createResponse).ok()).toBe(true);
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });

  let row = byTestId(page, `deployment-row-${name}`, page.locator('tr').filter({hasText: name}).filter({hasText: machine}));
  await step(`wait for deployment row ${name}`, () => expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT}));
  if (!verifyLogs) return;
  await step(`wait for deployment running ${name}`, () => expectDeploymentRunning(page, name));
  row = byTestId(page, `deployment-row-${name}`, page.locator('tr').filter({hasText: name}).filter({hasText: machine}));
  await step(`open deployment logs ${name}`, () => openDeploymentLogsSearch(page, row));
  for (const [key, value] of Object.entries(expectedEnv || {})) {
    await step(`wait for output ${name} ${key}`, () => expectOutputText(page, `nixdockerbuild1 env ${key}=${value}`));
  }
}

export async function updateNixDockerDeployment(page, {
  name,
  machine = 'worker-1',
  env = {},
  portForwarding = [],
  ingress,
  upgradeStrategy = UPGRADE_RECREATE,
  readinessTimeoutSeconds = 600,
  assetMount,
  desiredRunning,
} = {}) {
  await step(`open update dialog ${name}`, async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    await showStoppedDeployments(page);
    const row = deploymentRow(page, {name, machine});
    await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await row.getByRole('button', {name: 'Update'}).click();
  });

  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();
  await selectEditorMode(dialog, 'ui');

  await step(`configure update ${name}`, async () => {
    await setDeploymentUpgradeStrategy(dialog, {strategy: upgradeStrategy, readinessTimeoutSeconds});
    await setDeploymentPortForwarding(dialog, portForwarding);
    if (ingress !== undefined) await setDeploymentIngress(dialog, ingress);
    await setDeploymentEnvVars(dialog, env);
    if (assetMount) await setDeploymentAssetMount(dialog, assetMount);
    if (desiredRunning !== undefined) await setDeploymentDesiredRunning(dialog, desiredRunning);
  });

  await step(`submit update ${name}`, async () => {
    const submit = dialog.getByRole('button', {name: 'Update deployment'});
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const updateResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await updateResponse).ok()).toBe(true);
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

// expectDeploymentStopRefused submits an update that stops the deployment and
// asserts the primary refuses it with expectError. inspect, when given, reads
// the open editor before the submit.
export async function expectDeploymentStopRefused(page, {name, machine = 'worker-1', expectError, inspect} = {}) {
  await step(`open update dialog ${name}`, async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    await showStoppedDeployments(page);
    const row = deploymentRow(page, {name, machine});
    await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await row.getByRole('button', {name: 'Update'}).click();
  });
  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();
  await selectEditorMode(dialog, 'ui');
  if (inspect) await inspect(dialog);
  await step(`expect refused stop ${name}`, async () => {
    await setDeploymentDesiredRunning(dialog, false);
    const submit = dialog.getByRole('button', {name: 'Update deployment'});
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const updateResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await updateResponse).status(), 'a refused write is answered with 200 and a refusal').toBe(200);
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText(expectError)).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await dialog.getByRole('button', {name: 'Cancel'}).click();
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

// The sentence the browser makes of a write refused for a law. A refusal
// states the identity of each law and no text of the server, so a case
// expects the name of the law in this sentence.
export const REFUSED_BY_A_LAW = /The write breaks (a rule|these rules):/;
export const ACCESS_DENIED = /Access denied: you do not have permission for this/;

// expectDeploymentNetworkingModeDenied submits an update that switches the
// networking mode and asserts the primary rejects it with expectError, which
// is how a caller without use_host_network sees a move to host networking.
export async function expectDeploymentNetworkingModeDenied(page, {name, machine = 'worker-1', networkingMode, expectError} = {}) {
  await step(`open update dialog ${name}`, async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    await showStoppedDeployments(page);
    const row = deploymentRow(page, {name, machine});
    await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await row.getByRole('button', {name: 'Update'}).click();
  });
  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();
  await selectEditorMode(dialog, 'ui');
  await step(`set networking mode ${name}`, () => setDeploymentNetworkingMode(dialog, networkingMode));
  await step(`expect rejected update ${name}`, async () => {
    const submit = dialog.getByRole('button', {name: 'Update deployment'});
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const updateResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await updateResponse).status(), 'a refused write is answered with 200 and a refusal').toBe(200);
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText(expectError)).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await dialog.getByRole('button', {name: 'Cancel'}).click();
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

// expectWarning is a problem the editor finds before it writes: the update is
// not sent, and the dialog shows the problem.
export async function setDeploymentHttpsRoutes(page, {name, machine = 'worker-2', routes = [], expectError, expectWarning} = {}) {
  await step(`open update dialog ${name}`, async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    await showStoppedDeployments(page);
    const row = deploymentRow(page, {name, machine});
    await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await row.getByRole('button', {name: 'Update'}).click();
  });

  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();

  const editor = dialog.getByTestId('deployment-hcl-editor').locator('.cm-content');
  await step(`open code editor ${name}`, async () => {
    await selectEditorMode(dialog, 'code');
    await expect(editor).toBeVisible({timeout: LONG_UI_TIMEOUT});
  });

  await step(`set HTTPS routes ${name}`, async () => {
    // Read/write through the CodeMirror view: innerText is layout-dependent
    // (soft-wrapped lines gain newlines) and long attribute lines wrap.
    const text = await editor.evaluate(el => {
      const view = el.cmTile?.root?.view || el.cmView?.view;
      return view.state.doc.toString();
    });
    await editor.evaluate((el, next) => {
      const view = el.cmTile?.root?.view || el.cmView?.view;
      view.dispatch({changes: {from: 0, to: view.state.doc.length, insert: next}});
    }, withHttpsRoutes(text, routes));
    // The code widget reports no syntax or schema diagnostics once the
    // written text is accepted.
    await expect(dialog.getByText('0 diagnostics', {exact: true})).toBeVisible({timeout: LONG_UI_TIMEOUT});
  });

  const submit = dialog.getByRole('button', {name: 'Update deployment'});
  if (expectWarning) {
    await step(`expect a warning before the update ${name}`, async () => {
      await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
      await submit.click();
      await expect(dialog.getByText(expectWarning)).toBeVisible({timeout: LONG_UI_TIMEOUT});
      await dialog.getByRole('button', {name: 'Cancel'}).click();
      await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
    });
    return;
  }
  if (expectError) {
    await step(`expect rejected update ${name}`, async () => {
      await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
      const updateResponse = page.waitForResponse(response => {
        const request = response.request();
        return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
      }, {timeout: LONG_UI_TIMEOUT});
      await submit.click();
      expect((await updateResponse).status(), 'a refused write is answered with 200 and a refusal').toBe(200);
      await expect(dialog).toBeVisible();
      await expect(dialog.getByText(expectError)).toBeVisible({timeout: LONG_UI_TIMEOUT});
      await dialog.getByRole('button', {name: 'Cancel'}).click();
      await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
    });
    return;
  }

  await step(`submit HTTPS routes ${name}`, async () => {
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const updateResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await updateResponse).ok()).toBe(true);
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

// httpsRouteBlock renders one https block for the HCL editor. listen entries
// are {node, address} HCL expressions, e.g. {node: 'node("worker-1")',
// address: '"203.0.113.10"'}.
export function httpsRouteBlock({hostname, containerPort, pathPrefix, stripPrefix, backend, maxRequestBodyBytes, flushIntervalMs, cert, listen = []}) {
  const lines = [`hostname = ${JSON.stringify(hostname)}`, `container_port = ${containerPort}`];
  if (pathPrefix) lines.push(`path_prefix = ${JSON.stringify(pathPrefix)}`);
  if (stripPrefix) lines.push('strip_prefix = true');
  if (backend) lines.push(`backend = ${JSON.stringify(backend)}`);
  if (maxRequestBodyBytes) lines.push(`max_request_body_bytes = ${maxRequestBodyBytes}`);
  if (flushIntervalMs) lines.push(`flush_interval_ms = ${flushIntervalMs}`);
  if (cert) lines.push(`cert = ${cert}`);
  for (const entry of listen) {
    lines.push('listen {');
    if (entry.node) lines.push(`  node = ${entry.node}`);
    if (entry.address) lines.push(`  address = ${entry.address}`);
    lines.push('}');
  }
  return ['https {', ...lines.map(line => `  ${line}`), '}'].join('\n');
}

// hclBlockRanges returns [start, end] line indexes (inclusive) of every block
// opened by a line reading `<name> {` at any indent, matched by brace count.
function hclBlockRanges(lines, name) {
  const ranges = [];
  for (let i = 0; i < lines.length; i++) {
    if (!new RegExp(`^\\s*${name} \\{\\s*$`).test(lines[i])) continue;
    let depth = 0;
    for (let j = i; j < lines.length; j++) {
      depth += (lines[j].match(/\{/g) || []).length - (lines[j].match(/\}/g) || []).length;
      if (depth === 0) {
        ranges.push([i, j]);
        i = j;
        break;
      }
    }
  }
  return ranges;
}

function removeHclBlocks(lines, name) {
  for (const [start, end] of hclBlockRanges(lines, name).reverse()) {
    let from = start;
    if (lines[from - 1]?.trim() === '' && (lines[end + 1]?.trim() === '' || lines[end + 1]?.trim() === '}')) from--;
    lines.splice(from, end - from + 1);
  }
  return lines;
}

// withHttpsRoutes replaces every https block in the deployment HCL with the
// given block texts, creating or removing the ingress block as needed.
export function withHttpsRoutes(text, routes) {
  const lines = removeHclBlocks(text.split('\n'), 'https');
  const routeLines = [];
  routes.forEach((route, index) => {
    if (index) routeLines.push('');
    routeLines.push(...route.split('\n').map(line => (line ? `      ${line}` : line)));
  });
  const ingress = hclBlockRanges(lines, 'ingress')[0];
  if (ingress) {
    const [start, end] = ingress;
    const body = lines.slice(start + 1, end);
    if (!routes.length && body.every(line => line.trim() === '')) {
      const from = lines[start - 1]?.trim() === '' ? start - 1 : start;
      lines.splice(from, end - from + 1);
      return lines.join('\n');
    }
    if (routes.length) {
      const insertAt = body.some(line => line.trim() !== '') ? end : start + 1;
      const separator = insertAt === end && lines[end - 1].trim() !== '' ? [''] : [];
      lines.splice(insertAt, 0, ...separator, ...routeLines);
    }
    return lines.join('\n');
  }
  if (!routes.length) return lines.join('\n');
  const ingressLines = ['    ingress {', ...routeLines, '    }'];
  // Virtual mode is the default, so a deployment with no routes renders no
  // network block at all; create one ahead of the scheduling block when it is
  // absent, otherwise append the ingress block inside the existing one.
  const network = hclBlockRanges(lines, 'network')[0];
  if (network) {
    const [, end] = network;
    const separator = lines[end - 1].trim() !== '' ? [''] : [];
    lines.splice(end, 0, ...separator, ...ingressLines);
    return lines.join('\n');
  }
  const schedulingIndex = lines.findIndex(line => /^\s*scheduling \{/.test(line));
  if (schedulingIndex < 0) throw new Error('scheduling block not found in deployment HCL');
  lines.splice(schedulingIndex, 0, '  network {', ...ingressLines, '  }', '');
  return lines.join('\n');
}

export function issuedTLSMountLine({containerPath, extraNames = [], caOnly = false} = {}) {
  const options = [];
  if (extraNames.length) options.push(`extra_names = [${extraNames.map(name => JSON.stringify(name)).join(', ')}]`);
  if (caOnly) options.push('ca_only = true');
  const source = options.length ? `issued_tls({ ${options.join(', ')} })` : 'issued_tls()';
  return `mount(${source}, ${JSON.stringify(containerPath)})`;
}

export function withIssuedTLSMounts(text, mountLines) {
  const lines = text.split('\n').filter(line => !/^\s*mount\(issued_tls/.test(line));
  if (!mountLines.length) return lines.join('\n');
  const openIndex = lines.findIndex(line => line.trim() === 'mounts = [');
  if (openIndex < 0) throw new Error('mounts block not found in deployment HCL');
  lines.splice(openIndex + 1, 0, ...mountLines.map(line => `      ${line},`));
  return lines.join('\n');
}

async function openDeploymentHclEditor(page, {name, machine}) {
  await step(`open update dialog ${name}`, async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    await showStoppedDeployments(page);
    const row = deploymentRow(page, {name, machine});
    await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await row.getByRole('button', {name: 'Update'}).click();
  });

  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();

  const editor = dialog.getByTestId('deployment-hcl-editor').locator('.cm-content');
  await step(`open code editor ${name}`, async () => {
    await selectEditorMode(dialog, 'code');
    await expect(editor).toBeVisible({timeout: LONG_UI_TIMEOUT});
  });
  return {dialog, editor};
}

async function readDeploymentHcl(editor) {
  // Read/write through the CodeMirror view: innerText is layout-dependent
  // (soft-wrapped lines gain newlines) and long mount(...) lines wrap.
  return editor.evaluate(el => {
    const view = el.cmTile?.root?.view || el.cmView?.view;
    return view.state.doc.toString();
  });
}

async function writeDeploymentHcl(editor, next) {
  await editor.evaluate((el, text) => {
    const view = el.cmTile?.root?.view || el.cmView?.view;
    view.dispatch({changes: {from: 0, to: view.state.doc.length, insert: text}});
  }, next);
}

export function withProcessUser(text, user) {
  const lines = text.split('\n');
  const processIndex = lines.findIndex(line => line === '    process {');
  if (processIndex >= 0) {
    const close = lines.findIndex((line, i) => i > processIndex && line === '    }');
    if (close < 0) throw new Error('process block is not closed in deployment HCL');
    const existing = lines.findIndex((line, i) => i > processIndex && i < close && /^\s*user = /.test(line));
    if (existing >= 0) lines.splice(existing, 1);
    lines.splice(processIndex + 1, 0, `      user = ${JSON.stringify(user)}`);
    return lines.join('\n');
  }
  const sourceIndex = lines.findIndex(line => line === '    source {');
  const sourceClose = lines.findIndex((line, i) => i > sourceIndex && line === '    }');
  if (sourceIndex < 0 || sourceClose < 0) throw new Error('source block not found in deployment HCL');
  lines.splice(sourceClose + 1, 0, '', '    process {', `      user = ${JSON.stringify(user)}`, '    }');
  return lines.join('\n');
}

export async function setDeploymentProcessUser(page, {name, machine = 'worker-1', user} = {}) {
  const {dialog, editor} = await openDeploymentHclEditor(page, {name, machine});

  await step(`set process user ${name} ${user}`, async () => {
    const text = await readDeploymentHcl(editor);
    await writeDeploymentHcl(editor, withProcessUser(text, user));
    await expect(dialog.getByText('0 diagnostics', {exact: true})).toBeVisible({timeout: LONG_UI_TIMEOUT});
  });

  await step(`submit process user ${name} ${user}`, async () => {
    const submit = dialog.getByRole('button', {name: 'Update deployment'});
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const updateResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await updateResponse).ok()).toBe(true);
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

export async function expectDeploymentStartFailed(page, {name, machine = 'worker-1'} = {}) {
  await expectDeploymentCrashReason(page, {name, machine, text: 'The agent could not start this container'});
}

export async function expectDeploymentCrashReason(page, {name, machine = 'worker-1', text} = {}) {
  await expectInspectorNote(page, {name, machine, label: 'Crashed', note: `deployment-crash-reason-${name}`, text, timeout: RESTART_TIMEOUT});
}

export async function expectDeploymentWaiting(page, {name, machine = 'worker-1', label, text} = {}) {
  await expectInspectorNote(page, {name, machine, label, note: `deployment-pending-${name}`, text, timeout: LONG_UI_TIMEOUT});
}

async function expectInspectorNote(page, {name, machine, label, note, text, timeout}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row.getByTestId(`deployment-runner-status-${name}`)).toHaveText(label, {timeout});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible();
  await expect(inspector.locator(`[data-testid^="${note}"]`).first()).toContainText(text, {timeout: LONG_UI_TIMEOUT});
  await inspector.getByLabel('Close inspector').click();
  await expect(inspector).toBeHidden();
}

async function setDeploymentResources(dialog, {memoryMiB, memoryGiB, cpu, cpuLimit} = {}) {
  await dialog.getByTestId('deployment-resources-configure').click();
  if (memoryMiB || memoryGiB) {
    await dialog.getByTestId('deployment-memory-override').check();
    await dialog.getByTestId('deployment-memory-unit').selectOption(memoryGiB ? 'GiB' : 'MiB');
    await dialog.getByTestId('deployment-memory-value').fill(String(memoryGiB || memoryMiB));
  }
  if (cpu) {
    await dialog.getByTestId('deployment-cpu-override').check();
    await dialog.getByTestId('deployment-cpu-value').fill(String(cpu));
  }
  if (cpuLimit) {
    await dialog.getByTestId('deployment-cpu-limit-override').check();
    await dialog.getByTestId('deployment-cpu-limit-value').fill(String(cpuLimit));
  }
  await dialog.getByTestId('deployment-resources-configure').click();
}

// applyNodeProfile writes a node profile as code: an SSH section that accepts
// no password and, in Exact mode, the keys of its groups alone, and a sudo
// section. It sets the profile on a machine from the inspector of the node,
// and waits until the node states it applied it, with the accounts the
// machine does not have. A delete of the profile is refused while the node
// references it. The orchestrator then signs in to the machine with a key of
// the profile.
export async function applyNodeProfile(page, {name, machine, groups, sudo = [], missing = []}) {
  if (!groups?.length || groups.some((g) => !g.users?.length || !g.keys?.length)) throw new Error('each group of the profile needs users and keys');
  await byTestId(page, 'nav-cluster', page.getByText('Machines')).click();
  await page.getByTestId('nodes-tab-profiles').click();
  await page.getByTestId('node-profile-add').click();
  const editor = page.getByTestId('node-profile-editor');
  await expect(editor).toBeVisible();
  await expect(editor.getByTestId('node-profile-problem')).toHaveText('Name the profile.');
  await expect(editor.getByTestId('node-profile-save')).toBeDisabled();
  const code = [
    'node_profile {',
    `  name = ${JSON.stringify(name)}`,
    '  ssh {',
    '    password_authentication = false',
    '    mode = "Exact"',
    ...groups.flatMap((g) => ['    access {', `      users = ${JSON.stringify(g.users)}`, `      authorized_keys = ${JSON.stringify(g.keys)}`, '    }']),
    '  }',
    ...(sudo.length ? ['  sudo {', `    passwordless_users = ${JSON.stringify(sudo)}`, '  }'] : []),
    '}',
    '',
  ].join('\n');
  await fillCodeEditor(editor, 'The code of the node profile', code);
  await expect(editor.getByTestId('node-profile-problem')).toHaveText('');
  await editor.getByTestId('node-profile-save').click();
  await expect(editor).toBeHidden({timeout: LONG_UI_TIMEOUT});
  const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;
  const accounts = new Set(groups.flatMap((g) => g.users)).size;
  const keys = new Set(groups.flatMap((g) => g.keys.map((k) => k.trim().split(/\s+/).slice(0, 2).join(' ')))).size;
  await expect(page.getByTestId(`node-profile-summary-${name}`)).toHaveText(
    `${plural(accounts, 'account')} · ${plural(keys, 'key')} · only these keys · passwords off${sudo.length ? ` · passwordless sudo for ${plural(sudo.length, 'account')}` : ''}`,
    {timeout: LONG_UI_TIMEOUT});

  await page.getByTestId(`node-profile-edit-${name}`).click();
  await expect(editor.locator('.cm-content')).toContainText(JSON.stringify(groups[0].users).replaceAll(',', ', '), {timeout: LONG_UI_TIMEOUT});
  await expect(editor.getByTestId('node-profile-problem')).toHaveText('');
  await editor.getByTestId('node-profile-cancel').click();
  await expect(editor).toBeHidden();

  await page.getByTestId('nodes-tab-nodes').click();
  const row = await clusterMachineRow(page, machine, LONG_UI_TIMEOUT);
  await row.click();
  const inspector = page.getByTestId('node-inspector');
  await inspector.getByTestId('node-inspector-profile').selectOption({label: name});
  const applied = missing.length ? `${name} v1: the machine has no account ${[...missing].sort().join(', ')}` : `${name} v1`;
  await step(`wait for ${machine} to apply node profile ${name}`, () =>
    expect(inspector.getByTestId('node-inspector-profile-state')).toHaveText(applied, {timeout: RUNNER_START_TIMEOUT}));
  await inspector.getByLabel('Close details').click();

  await page.getByTestId('nodes-tab-profiles').click();
  await page.getByTestId(`node-profile-delete-${name}`).click();
  const dialog = page.getByTestId('node-profile-delete-dialog');
  await dialog.getByTestId('node-profile-delete-confirm').click();
  await expect(dialog).toContainText(`A node references ${name}.`, {timeout: LONG_UI_TIMEOUT});
  await dialog.getByRole('button', {name: 'Cancel'}).click();
  await expect(page.getByTestId(`node-profile-row-${name}`)).toBeVisible();

  const statePath = process.env.OPD_NODE_PROFILE_STATE || '/e2e/test-results/node-profile.env';
  fs.mkdirSync(path.dirname(statePath), {recursive: true});
  fs.writeFileSync(statePath, [
    '# Generated by the node profile E2E case for the orchestrator SSH check.',
    `NODE_PROFILE_MACHINE=${shellQuote(machine)}`,
    '',
  ].join('\n'));
}

function writeVolumeOwnerState({processPattern, owner}) {
  const statePath = process.env.OPD_VOLUME_OWNER_STATE || '/e2e/test-results/volume-owner.env';
  fs.mkdirSync(path.dirname(statePath), {recursive: true});
  fs.writeFileSync(statePath, [
    '# Generated by the non-root container E2E case for the orchestrator volume check.',
    `VOLUME_OWNER_PROCESS=${shellQuote(processPattern)}`,
    `VOLUME_OWNER=${shellQuote(owner)}`,
    '',
  ].join('\n'));
}

export async function runContainerAsNonRootUser(page, {name = 'nixdockercrasher', machine = 'worker-1', owner = '1000:1000'} = {}) {
  await setDeploymentProcessUser(page, {name, machine, user: 'nosuchuser'});
  await step(`a user the image does not have is a failed start ${name}`, () => expectDeploymentStartFailed(page, {name, machine}));
  await setDeploymentProcessUser(page, {name, machine, user: owner});
  await step(`wait for deployment running as ${owner} ${name}`, () => expectDeploymentRunning(page, {name, machine}));
  writeVolumeOwnerState({processPattern: 'nixdockercrasher', owner});
}

export async function setDeploymentIssuedTLSMount(page, {name, machine = 'worker-1', mount, expectError} = {}) {
  const {dialog, editor} = await openDeploymentHclEditor(page, {name, machine});

  await step(`set issued TLS mount ${name}`, async () => {
    const text = await readDeploymentHcl(editor);
    await writeDeploymentHcl(editor, withIssuedTLSMounts(text, mount ? [issuedTLSMountLine(mount)] : []));
    // The code widget reports no syntax or schema diagnostics once the
    // written text is accepted.
    await expect(dialog.getByText('0 diagnostics', {exact: true})).toBeVisible({timeout: LONG_UI_TIMEOUT});
  });

  const submit = dialog.getByRole('button', {name: 'Update deployment'});
  if (expectError) {
    await step(`expect rejected update ${name}`, async () => {
      await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
      const updateResponse = page.waitForResponse(response => {
        const request = response.request();
        return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
      }, {timeout: LONG_UI_TIMEOUT});
      await submit.click();
      expect((await updateResponse).status(), 'a refused write is answered with 200 and a refusal').toBe(200);
      await expect(dialog).toBeVisible();
      await expect(dialog.getByText(expectError).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
      await dialog.getByRole('button', {name: 'Cancel'}).click();
      await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
    });
    return;
  }

  await step(`submit issued TLS mount ${name}`, async () => {
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const updateResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await updateResponse).ok()).toBe(true);
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

export async function expectIssuedTLSHclDiagnostics(page, {name, machine = 'worker-1', checks = []} = {}) {
  const {dialog, editor} = await openDeploymentHclEditor(page, {name, machine});
  const original = await readDeploymentHcl(editor);

  for (const {mounts, diagnostic} of checks) {
    await step(`expect diagnostic: ${diagnostic}`, async () => {
      await writeDeploymentHcl(editor, withIssuedTLSMounts(original, mounts));
      // The message renders both in the diagnostics list and as the submit
      // blocker paragraph, so assert on the first match.
      await expect(dialog.getByText(diagnostic).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
      await writeDeploymentHcl(editor, original);
      await expect(dialog.getByText(diagnostic)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
    });
  }

  await step(`cancel update dialog ${name}`, async () => {
    await dialog.getByRole('button', {name: 'Cancel'}).click();
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

export function withPortForwardAllow(text, allow) {
  const lines = text.split('\n');
  const range = hclBlockRanges(lines, 'port_forward')[0];
  if (!range) throw new Error('port_forward block not found in deployment HCL');
  const [start, end] = range;
  const allowIndex = lines.findIndex((line, index) => index > start && index < end && /^\s*allow = /.test(line));
  if (allowIndex >= 0) lines.splice(allowIndex, 1);
  if (allow.length) {
    const closing = hclBlockRanges(lines, 'port_forward')[0][1];
    const indent = (lines[start].match(/^(\s*)/) || ['', ''])[1] + '  ';
    lines.splice(closing, 0, `${indent}allow = [${allow.map(entry => JSON.stringify(entry)).join(', ')}]`);
  }
  return lines.join('\n');
}

export async function setPortForwardAllowList(page, {name, machine = 'worker-1', allow = [], expectRendered = []} = {}) {
  const {dialog, editor} = await openDeploymentHclEditor(page, {name, machine});

  await step(`set port forward allow list ${name}`, async () => {
    const text = await readDeploymentHcl(editor);
    for (const entry of expectRendered) {
      expect(text, `expected rendered HCL to contain allow entry ${entry}`).toContain(JSON.stringify(entry));
    }
    await writeDeploymentHcl(editor, withPortForwardAllow(text, allow));
    // The code widget reports no syntax or schema diagnostics once the
    // written text is accepted.
    await expect(dialog.getByText('0 diagnostics', {exact: true})).toBeVisible({timeout: LONG_UI_TIMEOUT});
  });

  await step(`submit port forward allow list ${name}`, async () => {
    const submit = dialog.getByRole('button', {name: 'Update deployment'});
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const updateResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await updateResponse).ok()).toBe(true);
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

export async function expectPortForwardAllowDiagnostics(page, {name, machine = 'worker-1', checks = []} = {}) {
  const {dialog, editor} = await openDeploymentHclEditor(page, {name, machine});
  const original = await readDeploymentHcl(editor);

  for (const {allow, diagnostic} of checks) {
    await step(`expect diagnostic: ${diagnostic}`, async () => {
      await writeDeploymentHcl(editor, withPortForwardAllow(original, allow));
      await expect(dialog.getByText(diagnostic).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
      await writeDeploymentHcl(editor, original);
      await expect(dialog.getByText(diagnostic)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
    });
  }

  await step(`cancel update dialog ${name}`, async () => {
    await dialog.getByRole('button', {name: 'Cancel'}).click();
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

// readDeploymentHclText opens the update dialog in code mode, returns the
// rendered HCL, and cancels.
export async function readDeploymentHclText(page, {name, machine}) {
  const {dialog, editor} = await openDeploymentHclEditor(page, {name, machine});
  const text = await readDeploymentHcl(editor);
  await dialog.getByRole('button', {name: 'Cancel'}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  return text;
}

// expectHttpsRoutesDiagnostic writes routes into the code editor and asserts
// the editor reports the diagnostic (so the save is blocked client-side),
// then restores the original text and cancels.
export async function expectHttpsRoutesDiagnostic(page, {name, machine, routes, diagnostic}) {
  const {dialog, editor} = await openDeploymentHclEditor(page, {name, machine});
  const original = await readDeploymentHcl(editor);
  await step(`expect diagnostic: ${diagnostic}`, async () => {
    await writeDeploymentHcl(editor, withHttpsRoutes(original, routes));
    await expect(dialog.getByText(diagnostic).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await writeDeploymentHcl(editor, original);
    await expect(dialog.getByText(diagnostic)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
  });
  await step(`cancel update dialog ${name}`, async () => {
    await dialog.getByRole('button', {name: 'Cancel'}).click();
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
}

export async function expectNodeHostAddresses(page, {machine, contains = []}) {
  await byTestId(page, 'nav-cluster', page.getByText('Machines')).click();
  const row = await clusterMachineRow(page, machine);
  // The table cell collapses several addresses to a count; the full list is
  // in the inspector the row opens.
  await row.click();
  const list = page.getByTestId('node-inspector').getByTestId('node-inspector-host-addresses');
  await expect(list).toBeVisible({timeout: LONG_UI_TIMEOUT});
  for (const address of contains) {
    await expect(list).toContainText(address, {timeout: LONG_UI_TIMEOUT});
  }
  await page.getByTestId('node-inspector').getByLabel('Close details').click();
}

// expectDeploymentIngressWarnings opens the networking pane of the update
// dialog and asserts each pattern appears among the ingress warnings (or that
// none are shown when patterns is empty), then cancels.
export async function expectDeploymentIngressWarnings(page, {name, machine, patterns = []}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByRole('button', {name: 'Update'}).click();
  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();
  await selectEditorMode(dialog, 'ui');
  const pane = await openDeploymentNetworkingPane(dialog);
  const warnings = pane.getByTestId('deployment-ingress-warning');
  if (!patterns.length) {
    await expect(warnings).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
  }
  for (const pattern of patterns) {
    await expect(warnings.filter({hasText: pattern}).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
  }
  await pane.getByTitle('Close').click();
  await dialog.getByRole('button', {name: 'Cancel'}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function expectDeploymentHttpsIngressRows(page, {name, machine = 'worker-2', count} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByRole('button', {name: 'Update'}).click();
  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();
  await selectEditorMode(dialog, 'ui');
  const pane = await openDeploymentNetworkingPane(dialog);
  await expect(pane.getByTestId('deployment-https-ingress-row')).toHaveCount(count, {timeout: LONG_UI_TIMEOUT});
  await pane.getByTitle('Close').click();
  await dialog.getByRole('button', {name: 'Cancel'}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// Opens the deployment's networking pane and waits until the certificate
// status line of each hostname contains the given text.
export async function expectDeploymentAcmeStatus(page, {name, machine = 'worker-2', hostnames = [], text, timeout = LONG_UI_TIMEOUT} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByRole('button', {name: 'Update'}).click();
  const dialog = editorPanel(page, 'update-deployment-dialog');
  await expect(dialog).toBeVisible();
  await selectEditorMode(dialog, 'ui');
  const pane = await openDeploymentNetworkingPane(dialog);
  for (const hostname of hostnames) {
    await expect(pane.getByTestId('deployment-acme-status-row').filter({hasText: hostname})).toContainText(text, {timeout});
  }
  await pane.getByTitle('Close').click();
  await dialog.getByRole('button', {name: 'Cancel'}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function createNixDockerCrasherDeployment(page, {
  name = 'nixdockercrasher',
  machine = 'worker-1',
  space,
  networkingMode,
} = {}) {
  await step(`create crasher deployment ${name}`, () => createNixDockerDeployment(page, {
    name,
    machine,
    space,
    flake: 'testexamples/nixdockercrasher/flake.nix',
    env: {},
    expectedEnv: {},
    ...(networkingMode ? {networkingMode} : {}),
  }));
  await step(`wait for crasher restarts ${name}`, () => expectDeploymentRestartCount(page, name, 3));
  await step(`verify crasher output ${name}`, () => expectDeploymentOutput(page, name, [
    'nixdockercrasher wrote crash number=1',
    'panic: nixdockercrasher panic crash count=1',
    'nixdockercrasher wrote crash number=2',
    'panic: nixdockercrasher panic crash count=2',
    'nixdockercrasher wrote crash number=3',
    'panic: nixdockercrasher panic crash count=3',
    'nixdockercrasher crash count=3; staying alive',
  ]));
}

// upgradeOpenDeployAgents moves the agent of each worker to version, one
// worker at a time and the primary last, through the software overlay of the
// Nodes page, and leaves the proxies as they are.
export async function upgradeOpenDeployAgents(page, {
  version,
  workerNames = ['worker-1', 'worker-2'],
  afterWorkerUpgrade,
  afterUpgrade,
} = {}) {
  if (!version) throw new Error('upgrade version is required');
  for (const workerName of workerNames) {
    await upgradeNodeSoftware(page, {version, machines: [workerName], net: false});
    await expectNodeSoftware(page, {machine: workerName, agent: version});
    await expectMachineConnected(page, workerName);
    if (afterWorkerUpgrade) await afterWorkerUpgrade(workerName);
  }
  await upgradeNodeSoftware(page, {version, machines: ['primary'], net: false});
  await waitForHealthyApp(page);
  await waitForLoadableApp(page);
  await expectAuthenticatedDeploymentsPage(page);
  await expectNodeSoftware(page, {machine: 'primary', agent: version});
  for (const workerName of workerNames) await expectNodeSoftware(page, {machine: workerName, agent: version});
  if (afterUpgrade) await afterUpgrade();
}

// upgradeNodeSoftware moves the agent, the proxy or both of the machines
// named to a release through the software overlay of the Nodes page. The
// overlay walks the nodes chosen, workers first and the primary last, and
// waits until each states it runs the release.
export async function upgradeNodeSoftware(page, {version, machines, agent = true, net = true} = {}) {
  if (!version) throw new Error('upgrade version is required');
  if (!machines?.length) throw new Error('machines are required');
  await byTestId(page, 'nav-cluster', page.getByText('Machines')).click();
  await page.getByTestId('nodes-tab-nodes').click();
  await page.getByTestId('node-software-open').click();
  const dialog = page.getByTestId('node-software-dialog');
  await expect(dialog).toBeVisible();
  const select = () => dialog.getByTestId('node-software-version');
  await expect.poll(async () => {
    return await select().locator('option').evaluateAll(options => options.map(o => o.value));
  }, {message: `expected ${version} release option`, timeout: RELEASE_OPTIONS_TIMEOUT}).toContain(version);
  await select().selectOption(version);
  await expect(select()).toHaveValue(version);
  await dialog.getByTestId('node-software-agent').setChecked(agent);
  await dialog.getByTestId('node-software-net').setChecked(net);
  const rows = dialog.locator('[data-testid^="node-software-row-"]');
  for (const testid of await rows.evaluateAll(els => els.map(el => el.dataset.testid))) {
    const name = testid.slice('node-software-row-'.length);
    await dialog.getByTestId(`node-software-select-${name}`).setChecked(machines.includes(name));
  }
  await dialog.getByRole('button', {name: 'Upgrade'}).click();
  for (const machine of machines) {
    await expect(dialog.getByTestId(`node-software-status-${machine}`)).toHaveText(/^(done|runs this release)$/, {timeout: UPGRADE_TIMEOUT});
  }
  // Wait for the whole rollout to finish before closing: a bare 'Close' name
  // would also match the mid-run 'Stop and close' button and abort it.
  await expect(dialog.getByTestId('node-software-complete')).toBeVisible({timeout: UPGRADE_TIMEOUT});
  await dialog.getByRole('button', {name: 'Close', exact: true}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// expectNodeSoftware checks the inspector of a node on the Nodes page: the
// release of the agent and of the proxy the node runs, each with no other
// release wanted.
export async function expectNodeSoftware(page, {machine, agent, net}) {
  await byTestId(page, 'nav-cluster', page.getByText('Machines')).click();
  const row = await clusterMachineRow(page, machine, UPGRADE_TIMEOUT);
  await row.click();
  const inspector = page.getByTestId('node-inspector');
  if (agent) await expect(inspector.getByTestId('node-inspector-agent')).toHaveText(agent, {timeout: UPGRADE_TIMEOUT});
  if (net) await expect(inspector.getByTestId('node-inspector-proxy')).toHaveText(net, {timeout: UPGRADE_TIMEOUT});
  await inspector.getByLabel('Close details').click();
}

async function waitForLoadableApp(page) {
  const appReady = byTestId(page, 'nav-status', page.getByText('Deployments'))
    .or(byTestId(page, 'login-passkey-button', page.getByRole('button', {name: 'Sign in with passkey'})))
    .first();
  await expect.poll(async () => {
    try {
      const response = await page.goto('/', {waitUntil: 'domcontentloaded', timeout: 5_000});
      return Boolean(response?.ok() && await appReady.isVisible());
    } catch {
      return false;
    }
  }, {message: 'expected OpenDeploy web UI to become loadable', timeout: UPGRADE_TIMEOUT}).toBe(true);
}

async function expectAuthenticatedDeploymentsPage(page) {
  const addButton = byTestId(page, 'add-deployment-button', page.getByRole('button', {name: 'Add deployment'}));
  try {
    await expect(addButton).toBeVisible({timeout: LONG_UI_TIMEOUT});
    return;
  } catch (err) {
    const loginButton = byTestId(page, 'login-passkey-button', page.getByRole('button', {name: 'Sign in with passkey'}));
    if (!(await loginButton.isVisible().catch(() => false))) throw err;
    await loginButton.click();
    await expect(addButton).toBeVisible({timeout: LONG_UI_TIMEOUT});
  }
}

export async function createPostgresDeployment(page, {
  name = 'postgres18',
  machine = 'worker-1',
} = {}) {
  await createContainerImageDeployment(page, {
    name,
    machine,
    image: process.env.OPD_POSTGRES_IMAGE || 'docker.io/library/postgres:18',
    env: {
      POSTGRES_USER: {type: 'secret', name: 'postgres'},
      POSTGRES_PASSWORD: {type: 'secret', name: 'postgrespass'},
      POSTGRES_DB: 'postgres',
    },
    dataMountPath: '/var/lib/postgresql',
    networkingMode: NETWORKING_VIRTUAL,
  });
  await expectDeploymentRunning(page, name);
  await expectDeploymentOutput(page, name, ['database system is ready to accept connections']);
}

export async function createPostgresClientDeployment(page, {
  name = 'postgresclient',
  machine = 'worker-1',
  postgresHost = 'postgres18.space-1.internal',
} = {}) {
  await createNixDockerDeployment(page, {
    name,
    machine,
    flake: 'testexamples/postgresclient/flake.nix',
    networkingMode: NETWORKING_VIRTUAL,
    env: {
      PGHOST: postgresHost,
      PGPORT: '5432',
      PGUSER: {type: 'secret', name: 'postgres'},
      PGPASSWORD: {type: 'secret', name: 'postgrespass'},
      PGDATABASE: 'postgres',
    },
    expectedEnv: {},
  });
  // An address-typed host resolves to a ULA the test cannot predict, so only
  // its fd prefix is asserted.
  const expectedHost = postgresHost?.type === 'address' ? /^fd/ : postgresHost;
  await expectDeploymentOutputRecords(page, name, [
    ['postgresclient starting', {host: expectedHost}],
    ['postgresclient row', {id: '1', name: 'alpha'}],
    ['postgresclient row', {id: '2', name: 'bravo'}],
    ['postgresclient row', {id: '3', name: 'charlie'}],
    ['postgresclient verified rows', {count: '3'}],
  ]);
}

// resetNixBuildStore asks every node to reseed the Nix build store of the
// repository behind a deployment, through the deployment inspector.
export async function resetNixBuildStore(page, {name, machine = 'worker-1'} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible();
  await inspector.getByRole('button', {name: 'Reset build store', exact: true}).click();
  const overlay = page.getByTestId('nix-store-reset-overlay');
  await expect(overlay).toBeVisible();
  const response = page.waitForResponse(res => {
    const request = res.request();
    return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/nix-store/reset';
  }, {timeout: LONG_UI_TIMEOUT});
  await overlay.getByTestId('nix-store-reset-confirm').click();
  expect((await response).ok()).toBe(true);
  await expect(overlay.getByTestId('nix-store-reset-done')).toBeVisible();
  await overlay.getByRole('button', {name: 'Close'}).click();
  await expect(overlay).toBeHidden();
  await inspector.getByLabel('Close inspector').click();
}

export async function restartDeployment(page, {name, machine = 'worker-1'} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible();
  await inspector.getByRole('button', {name: 'Restart', exact: true}).click();
  const overlay = page.getByTestId('deployment-restart-overlay');
  await expect(overlay).toBeVisible();
  const response = page.waitForResponse(res => {
    const request = res.request();
    return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
  }, {timeout: LONG_UI_TIMEOUT});
  await overlay.getByTestId('deployment-restart-confirm').click();
  expect((await response).ok()).toBe(true);
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await inspector.getByLabel('Close inspector').click();
}

// restartDeploymentFromEditor opens the update editor for a running
// deployment and restarts it from the footer. With edit set, it first makes
// that env var change, checks the Restart button is disabled while the editor
// is dirty, and discards the change before restarting.
export async function restartDeploymentFromEditor(page, {name, machine = 'worker-1', edit = null} = {}) {
  const openEditor = async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    const row = deploymentRow(page, {name, machine});
    await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await row.getByRole('button', {name: 'Update'}).click();
    const dialog = editorPanel(page, 'update-deployment-dialog');
    await expect(dialog).toBeVisible();
    return dialog;
  };
  if (edit) {
    const dialog = await openEditor();
    await expect(dialog.getByTestId('update-deployment-restart')).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    await selectEditorMode(dialog, 'ui');
    await setDeploymentEnvVars(dialog, edit);
    await expect(dialog.getByTestId('update-deployment-restart')).toBeDisabled({timeout: LONG_UI_TIMEOUT});
    await dialog.getByRole('button', {name: 'Cancel', exact: true}).click();
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  }
  const dialog = await openEditor();
  const restart = dialog.getByTestId('update-deployment-restart');
  await expect(restart).toBeEnabled({timeout: LONG_UI_TIMEOUT});
  await restart.click();
  const overlay = page.getByTestId('deployment-restart-overlay');
  await expect(overlay).toBeVisible();
  const response = page.waitForResponse(res => {
    const request = res.request();
    return request.method() === 'POST' && DEPLOYMENT_UPDATE_PATHS.has(new URL(request.url()).pathname);
  }, {timeout: LONG_UI_TIMEOUT});
  await overlay.getByTestId('deployment-restart-confirm').click();
  expect((await response).ok()).toBe(true);
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function expectDeploymentHistoryText(page, {name, machine = 'worker-1', text} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible();
  await inspector.getByRole('button', {name: 'History', exact: true}).click();
  await expect(inspector).toContainText(text, {timeout: LONG_UI_TIMEOUT});
  await inspector.getByLabel('Close inspector').click();
}

// deploymentConfigVersion reads the newest config version from the History
// tab of a deployment's inspector, which lists config entries newest first
// with a `v<n>` cell each.
export async function deploymentConfigVersion(page, {name, machine = 'worker-1'} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible();
  await inspector.getByRole('button', {name: 'History', exact: true}).click();
  const cells = inspector.getByTestId('deployment-history-table').locator('td[data-col="version"]');
  await expect(cells.first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const versions = (await cells.allTextContents()).map(text => Number(/v(\d+)/.exec(text)?.[1] || 0));
  await inspector.getByLabel('Close inspector').click();
  await expect(inspector).toBeHidden();
  return Math.max(0, ...versions);
}

// expectDeploymentConfigVersion waits until the deployment's newest config
// version is the given one. A space move that rewrites a reference of the
// deployment writes one new version of it.
export async function expectDeploymentConfigVersion(page, {name, machine = 'worker-1', version} = {}) {
  await expect.poll(() => deploymentConfigVersion(page, {name, machine}),
    {message: `expected ${name} to be at config version ${version}`, timeout: LONG_UI_TIMEOUT}).toBe(version);
}

export async function stopDeployment(page, {name, machine = 'worker-1'} = {}) {
  await updateNixDockerDeployment(page, {name, machine, desiredRunning: false});
  await expectDeploymentStopped(page, {name, machine});
}

// startDeployment turns a stopped deployment on at its current version, which
// is how the clone of a space move is brought up: a clone starts stopped.
export async function startDeployment(page, {name, machine = 'worker-1'} = {}) {
  await updateNixDockerDeployment(page, {name, machine, desiredRunning: true});
  await expectDeploymentRunning(page, {name, machine});
}

// deleteDeployment deletes a stopped deployment. With expectError the write is
// expected to be refused with that text in the dialog, and the deployment
// stays.
export async function deleteDeployment(page, {name, machine = 'worker-1', expectError} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  await showStoppedDeployments(page);
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible();
  await inspector.getByRole('button', {name: 'Delete', exact: true}).click();
  const overlay = page.getByTestId('deployment-delete-overlay');
  await expect(overlay).toBeVisible();
  const response = page.waitForResponse(res => {
    const request = res.request();
    return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/write';
  }, {timeout: LONG_UI_TIMEOUT});
  await overlay.getByRole('button', {name: 'Delete', exact: true}).click();
  expect((await response).ok()).toBe(true);
  if (expectError) {
    await expect(overlay.getByText(expectError)).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await overlay.getByRole('button', {name: 'Cancel', exact: true}).click();
    await expect(overlay).toBeHidden();
    await expect(row).toBeVisible();
    return;
  }
  await expect(row).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function runBackupRestoreSetup(page, opts = {}) {
  const cfg = {...BACKUP_RESTORE_DEFAULTS, ...opts};

  await ensureE2EObjectStorage(page, cfg);

  await configureBackupSettings(page, cfg);
  writeBackupRestoreState(cfg, await rotateRootKey(page));
  await waitForBackupReplicationInSync(page);
}

async function waitForBackupReplicationInSync(page) {
  await step('wait for backup replication in sync', async () => {
    await page.getByTestId('nav-state').click();
    await page.getByTestId('state-tab-replication').click();
    // No text fallback here: the Metrics page stays in the document while
    // hidden, and a "not running" row there comes first in document order.
    const status = page.getByTestId('backup-replication-status');
    await expect(status).toContainText('in sync', {timeout: BACKUP_RESTORE_TIMEOUT});
  });
}

export async function configureLargeAssetStorage(page, opts = {}) {
  const cfg = {...BACKUP_RESTORE_DEFAULTS, ...opts};

  await step('ensure object storage deployment', () => ensureE2EObjectStorage(page, cfg));
  await step('open settings for large assets', async () => {
    await byTestId(page, 'nav-settings', page.getByText('Settings')).click();
    await expect(settingRow(page, 'Backup enabled')).toBeVisible({timeout: LONG_UI_TIMEOUT});
  });
  await step('enable backup storage', async () => {
    await setSettingBool(page, 'Backup enabled', true);
    await expect(settingRow(page, 'Large asset S3 path')).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await expect(settingRow(page, 'Use separate large assets S3')).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await expect(settingRow(page, 'Large asset S3 access key ID')).toBeHidden();
  });
  await step('fill shared backup and large asset S3 settings', async () => {
    await setSettingText(page, 'Backup S3 access key ID', cfg.minioRootUser);
    await setSettingSecret(page, 'Backup S3 secret access key', cfg.minioRootPasswordSecret);
    await setSettingText(page, 'Backup S3 bucket', cfg.bucket);
    await setSettingText(page, 'Backup S3 path', cfg.path);
    await setSettingText(page, 'Backup S3 region', cfg.region);
    await setSettingText(page, 'Backup S3 endpoint', cfg.endpoint);
    await setSettingText(page, 'Large asset S3 path', cfg.largeAssetPath);
  });
  await step('save large asset S3 settings', async () => {
    await page.getByRole('button', {name: 'Save changes'}).click();
    await expect(page.getByText('Unsaved changes')).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
  await waitForBackupReplicationInSync(page);
}

export async function enableLogMetricsArchive(page, opts = {}) {
  const cfg = {...BACKUP_RESTORE_DEFAULTS, ...opts};

  await step('turn on the log and metrics archive', async () => {
    await byTestId(page, 'nav-settings', page.getByText('Settings')).click();
    await expect(settingRow(page, 'Archive logs and metrics')).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await expect(settingRow(page, 'Archive S3 path')).toBeHidden();
    await setSettingBool(page, 'Archive logs and metrics', true);
    await expect(settingRow(page, 'Archive S3 path')).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await setSettingText(page, 'Archive S3 path', cfg.archivePath);
    await page.getByRole('button', {name: 'Save changes'}).click();
    await expect(page.getByText('Unsaved changes')).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });
  await step('verify the archive reads as on', async () => {
    await openArchiveStatus(page);
    await expect(page.getByTestId('archive-status')).toHaveText(/^(on|archived|\d+ waiting)$/, {timeout: LONG_UI_TIMEOUT});
  });
  writeArchiveState(cfg);
}

// A node sends its sealed files two minutes after its agent starts and hourly
// from then on, so this wait only ends in time when an agent restart came
// after the archive was turned on.
export async function expectNodeMetricsArchived(page, {nodes, timeout = ARCHIVE_TIMEOUT} = {}) {
  await step(`wait for archived node metrics on ${nodes.join(', ')}`, async () => {
    await openArchiveStatus(page);
    await expect.poll(async () => {
      await page.getByTestId('archive-refresh').click();
      const archived = {};
      for (const name of nodes) {
        const row = page.getByTestId('archive-table').getByRole('row').filter({has: page.getByText(name, {exact: true})});
        const text = await row.locator('[data-testid^="archive-nodeMetrics-"]').textContent({timeout: 2_000}).catch(() => '');
        archived[name] = Number((/^(\d+) \/ \d+$/.exec((text || '').trim()) || [])[1] || 0) > 0;
      }
      return archived;
    }, {
      message: `expected archived node metrics for ${nodes.join(', ')}`,
      timeout,
      intervals: [5_000],
    }).toEqual(Object.fromEntries(nodes.map(name => [name, true])));
    await expect(page.getByTestId('archive-status')).toHaveText(/archived|waiting/);
  });
}

async function openArchiveStatus(page) {
  await page.getByTestId('nav-state').click();
  await page.getByTestId('state-tab-replication').click();
  await expect(page.getByTestId('archive-card')).toHaveAttribute('data-state', 'loaded', {timeout: LONG_UI_TIMEOUT});
}

function writeArchiveState(cfg) {
  const statePath = process.env.OPD_ARCHIVE_STATE || '/e2e/test-results/archive.env';
  const values = {
    ARCHIVE_S3_ENDPOINT: cfg.endpoint,
    ARCHIVE_S3_BUCKET: cfg.bucket,
    ARCHIVE_S3_PREFIX: cfg.archivePath,
    ARCHIVE_S3_REGION: cfg.region,
    ARCHIVE_S3_ACCESS_KEY_ID: cfg.minioRootUser,
    ARCHIVE_S3_SECRET_ACCESS_KEY: cfg.minioRootPassword,
  };
  fs.mkdirSync(path.dirname(statePath), {recursive: true});
  fs.writeFileSync(statePath, [
    '# Generated by the archive E2E case for the orchestrator bucket check.',
    ...Object.entries(values).map(([key, value]) => `${key}=${shellQuote(value)}`),
    '',
  ].join('\n'));
}

export async function expectBackupStorageDisabled(page) {
  await step('verify backup storage is disabled', async () => {
    await page.getByTestId('nav-state').click();
    await page.getByTestId('state-tab-replication').click();
    await expect(page.getByTestId('backup-replication-unconfigured')).toContainText('not configured', {timeout: LONG_UI_TIMEOUT});
  });
}

async function ensureE2EObjectStorage(page, cfg) {
  if (e2eObjectStorageReady) return;

  await step('create minio root user secret', () => createSecret(page, {
    name: cfg.minioRootUserSecret,
    value: cfg.minioRootUser,
  }));
  await step('create minio root password secret', () => createSecret(page, {
    name: cfg.minioRootPasswordSecret,
    value: cfg.minioRootPassword,
  }));
  await step('create minio deployment', () => createContainerImageDeployment(page, {
    name: cfg.minioDeploymentName,
    machine: 'worker-1',
    image: cfg.minioImage,
    env: {
      MINIO_ROOT_USER: {type: 'secret', name: cfg.minioRootUserSecret},
      MINIO_ROOT_PASSWORD: {type: 'secret', name: cfg.minioRootPasswordSecret},
      MINIO_DEFAULT_BUCKETS: cfg.bucket,
    },
  }));
  await step('wait for minio deployment running', () => expectDeploymentRunning(page, cfg.minioDeploymentName));
  // The Docker Playwright runner only needs primary UI access. We can enhance
  // this later with a primary-side readiness API if deployment-running + grace
  // delay is not enough.
  await step('wait for minio bucket setup grace period', () => page.waitForTimeout(MINIO_BUCKET_SETUP_DELAY));
  e2eObjectStorageReady = true;
}

const valueTypeLabel = type => type === 'plainValue' ? 'plain value' : type;
const valueTypeSlug = type => type === 'plainValue' ? 'plain-value' : type;

export async function createPlainValue(page, {name, value} = {}) {
  await createSecretOrPlainValue(page, {type: 'plainValue', name, value});
}

export async function createSecret(page, {name, value} = {}) {
  await createSecretOrPlainValue(page, {type: 'secret', name, value});
}

export async function rotateSecret(page, {name, value, referencingDeployments} = {}) {
  await byTestId(page, 'nav-secrets', page.getByText('Vault', {exact: true})).click();
  const row = page.getByRole('row', {name: new RegExp(escapeRegExp(name))});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByRole('button', {name: `Edit ${name}`, exact: true}).click();

  const dialog = page.getByTestId('resource-value-overlay').getByRole('dialog');
  await expect(dialog).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await fillCodeEditor(dialog, `Value for ${name}`, value);
  if (referencingDeployments !== undefined) {
    const toggle = dialog.getByRole('switch', {name: `Update ${referencingDeployments} referencing deployments`});
    await expect(toggle).toBeVisible();
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
  }
  const response = page.waitForResponse(res => {
    const request = res.request();
    return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/write';
  }, {timeout: LONG_UI_TIMEOUT});
  await dialog.getByRole('button', {name: /Save version \d+/}).click();
  expect((await response).ok()).toBe(true);
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function createSecretOrPlainValue(page, {type, name, value}) {
  await byTestId(page, 'nav-secrets', page.getByText('Vault', {exact: true})).click();
  await page.getByRole('button', {name: `New ${valueTypeLabel(type)}`, exact: true}).click();

  const dialog = page.getByTestId(`create-${valueTypeSlug(type)}-overlay`).getByRole('dialog');
  await dialog.getByPlaceholder(`${valueTypeLabel(type)} name`).fill(name);
  await fillCodeEditor(dialog, `Value for new ${valueTypeLabel(type)}`, value);
  await dialog.getByRole('button', {name: `Add ${valueTypeLabel(type)}`}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByRole('row', {name: new RegExp(escapeRegExp(name))})).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

export async function expectReferenceUsage(page, {
  resourceType,
  resourceName,
  deploymentName,
  space = 'global',
  machine = 'worker-1',
} = {}) {
  const navKey = resourceType === 'asset' ? 'assets' : 'secrets';
  const navLabel = resourceType === 'asset' ? 'Assets' : 'Vault';
  await byTestId(page, `nav-${navKey}`, page.getByText(navLabel, {exact: true})).click();

  const usageButton = page.getByRole('button', {name: `Show usage for ${valueTypeLabel(resourceType)} ${resourceName}`, exact: true});
  await expect(usageButton).toHaveText('1', {timeout: LONG_UI_TIMEOUT});
  await usageButton.click();

  const overlay = byTestId(page, 'reference-usage-overlay', page.locator('.fixed.inset-0.z-50').filter({hasText: 'In use by'}));
  await expect(overlay).toBeVisible();
  const deploymentRow = overlay.locator('[data-testid^="reference-usage-deployment-"]').filter({hasText: deploymentName});
  await expect(deploymentRow).toContainText(space);
  await expect(deploymentRow).toContainText(deploymentName);
  await expect(deploymentRow).toContainText(machine);
  await overlay.getByRole('button', {name: 'Close'}).click();
  await expect(overlay).toBeHidden();
}

async function configureBackupSettings(page, cfg) {
  await byTestId(page, 'nav-settings', page.getByText('Settings')).click();
  await expect(settingRow(page, 'Backup enabled')).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await setSettingBool(page, 'Backup enabled', true);
  await expect(settingRow(page, 'Backup S3 access key ID')).toBeVisible({timeout: LONG_UI_TIMEOUT});

  await setSettingText(page, 'Backup S3 access key ID', cfg.minioRootUser);
  await setSettingSecret(page, 'Backup S3 secret access key', cfg.minioRootPasswordSecret);
  await setSettingText(page, 'Backup S3 bucket', cfg.bucket);
  await setSettingText(page, 'Backup S3 path', cfg.path);
  await setSettingText(page, 'Backup S3 region', cfg.region);
  await setSettingText(page, 'Backup S3 endpoint', cfg.endpoint);

  const saveButton = page.getByRole('button', {name: 'Save changes'});
  if (await saveButton.isVisible()) {
    await saveButton.click();
    await expect(page.getByText('Unsaved changes')).toBeHidden({timeout: LONG_UI_TIMEOUT});
  }
}

// rotateRootKey rotates the root key from Settings and returns the new one.
async function rotateRootKey(page) {
  await byTestId(page, 'nav-settings', page.getByText('Settings')).click();
  const button = page.getByTestId('root-key-rotate');
  await expect(button).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByTestId('root-key-rotation-due')).toHaveCount(0);
  await button.click();
  return saveShownRootKey(page);
}

async function setSettingText(page, label, value) {
  const row = settingRow(page, label);
  await row.getByRole('textbox').fill(value);
}

async function setSettingSecret(page, label, secretName) {
  const row = settingRow(page, label);
  const picker = row.getByRole('textbox');
  await picker.fill(secretName);
  await expect(row.locator('li').filter({hasText: secretName}).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await picker.press('Enter');
  await expect(picker).toHaveValue(versionedReferenceValue(secretName), {timeout: LONG_UI_TIMEOUT});
}

async function setSettingBool(page, label, enabled) {
  const row = settingRow(page, label);
  const checkbox = row.locator('input[type="checkbox"]');
  if (await checkbox.isChecked() !== enabled) {
    await checkbox.setChecked(enabled, {force: true});
  }
  if (enabled) await expect(checkbox).toBeChecked({timeout: LONG_UI_TIMEOUT});
  else await expect(checkbox).not.toBeChecked({timeout: LONG_UI_TIMEOUT});
}

// Settings rows are table rows whose first cell is the exact label; the
// controls (textbox, checkbox, secret picker) live in the same row.
function settingRow(page, label) {
  return page.getByRole('row').filter({has: page.getByText(label, {exact: true})});
}

function versionedReferenceValue(name) {
  const escapedName = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  // Deployment env pickers label references as "<space> / <name> vN"; settings
  // pickers keep the bare "<name> vN" form.
  return new RegExp(`^(.+ / )?${escapedName}( v\\d+)?$`);
}

async function waitForHTTPReady(url, label) {
  await expect.poll(async () => {
    try {
      const res = await fetch(url);
      return res.ok;
    } catch {
      return false;
    }
  }, {message: `expected ${label} to become ready`, timeout: BACKUP_RESTORE_TIMEOUT}).toBe(true);
}

function writeBackupRestoreState(cfg, restoreRootKey) {
  fs.mkdirSync(path.dirname(cfg.statePath), {recursive: true});
  const values = {
    OPD_RESTORE_S3_ACCESS_KEY_ID: cfg.minioRootUser,
    OPD_RESTORE_S3_SECRET_ACCESS_KEY: cfg.minioRootPassword,
    OPD_RESTORE_S3_BUCKET: cfg.bucket,
    OPD_RESTORE_S3_PATH: cfg.path,
    OPD_RESTORE_S3_REGION: cfg.region,
    OPD_RESTORE_S3_ENDPOINT: cfg.endpoint,
    OPD_RESTORE_ROOT_KEY: restoreRootKey,
  };
  const lines = [
    '# Generated by the optional OPD_BACKUP_RESTORE E2E extension: where the',
    '# harness copies the block files from, and the root key of the cluster.',
    ...Object.entries(values).map(([key, value]) => `${key}=${shellQuote(value)}`),
    '',
  ];
  fs.writeFileSync(cfg.statePath, lines.join('\n'));
  console.log(`[opendeploy-e2e] backup restore state written to ${cfg.statePath}`);
}

function shellQuote(value) {
  return `'${String(value).replaceAll("'", `'\\''`)}'`;
}

export async function createContainerImageDeployment(page, {
  name,
  machine,
  image,
  env = {},
  dataMountPath = '',
  networkingMode = NETWORKING_HOST,
  portForwarding = [],
  assetMount,
} = {}) {
  await step(`open container deployment dialog ${name}`, async () => {
    await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
    await byTestId(page, 'add-deployment-button', page.getByRole('button', {name: 'Add deployment'})).click();
  });

  const dialog = editorPanel(page, 'create-deployment-dialog');
  await expect(dialog).toBeVisible();
  await selectEditorMode(dialog, 'ui');

  await step(`fill container deployment ${name}`, async () => {
    await byTestId(dialog, 'deployment-name-input', textField(dialog, 'Name')).fill(name);
    await selectDeploymentNode(dialog, machine);
    await setDeploymentNetworkingMode(dialog, networkingMode);
    await setDeploymentPortForwarding(dialog, portForwarding);
    await byTestId(dialog, 'deployment-source-type-select', selectField(dialog, 'Source type')).selectOption('containerImage');
    await byTestId(dialog, 'deployment-container-image-input', textField(dialog, 'Image')).fill(image);
    // A running deployment needs a validated source even when the image
    // reference pins its own tag.
    await dialog.getByTestId('source-validate-button').click();
    await expectSourceStatus(dialog, 'Source valid');
    await setDeploymentEnvVars(dialog, env);
    if (dataMountPath) await setDeploymentDataMountPath(dialog, dataMountPath);
    if (assetMount) await setDeploymentAssetMount(dialog, assetMount);
  });
  const submit = byTestId(dialog, 'create-deployment-submit', dialog.getByRole('button', {name: 'Create'}));
  await step(`submit container deployment ${name}`, async () => {
    await expect(submit).toBeEnabled({timeout: LONG_UI_TIMEOUT});
    const createResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/write';
    }, {timeout: LONG_UI_TIMEOUT});
    await submit.click();
    expect((await createResponse).ok()).toBe(true);
    await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });

  const row = deploymentRow(page, {name, machine});
  await step(`wait for container deployment row ${name}`, () => expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT}));
}

export async function createAsset(page, {key, content} = {}) {
  await byTestId(page, 'nav-assets', page.getByText('Assets')).click();
  await expect(page.getByPlaceholder('Search assets')).toBeVisible();
  await page.getByRole('button', {name: 'New asset', exact: true}).click();

  await page.getByLabel('New asset name').fill(key);
  await fillCodeEditor(page, `Content for asset ${key}`, content);
  const createResponse = page.waitForResponse(response => {
    const request = response.request();
    return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/assets/content';
  }, {timeout: LONG_UI_TIMEOUT});
  await page.getByRole('button', {name: 'Create asset'}).click();
  expect((await createResponse).ok()).toBe(true);
  // The modal editor closes itself after a successful create.
  await expect(page.getByRole('button', {name: 'Create asset'})).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByRole('row', {name: new RegExp(escapeRegExp(key))})).toBeVisible();
}

export async function updateAsset(page, {key, content} = {}) {
  await byTestId(page, 'nav-assets', page.getByText('Assets')).click();
  const row = page.getByRole('row', {name: new RegExp(escapeRegExp(key))});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByRole('button', {name: `Edit asset ${key}`}).click();
  await fillCodeEditor(page, `Content for asset ${key}`, content);
  const response = page.waitForResponse(res => {
    const request = res.request();
    return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/assets/content';
  }, {timeout: LONG_UI_TIMEOUT});
  await page.getByRole('button', {name: /Save version \d+/}).click();
  expect((await response).ok()).toBe(true);
  // The modal editor closes itself after a successful save.
  await expect(page.getByRole('button', {name: 'Close editor'})).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function uploadAsset(page, {key, content, fileName = key} = {}) {
  await byTestId(page, 'nav-assets', page.getByText('Assets')).click();
  await expect(page.getByPlaceholder('Search assets')).toBeVisible();
  const fileChooserPromise = page.waitForEvent('filechooser');
  await page.getByRole('button', {name: 'Upload asset'}).click();

  const fileChooser = await fileChooserPromise;
  await fileChooser.setFiles({
    name: fileName,
    mimeType: 'application/octet-stream',
    buffer: Buffer.from(content),
  }, {timeout: ASSET_UPLOAD_TIMEOUT});
  const overlay = page.locator('.fixed.inset-0.z-50').filter({hasText: 'Upload asset'}).last();
  await expect(overlay).toBeVisible();
  const uploadResponse = page.waitForResponse(response => {
    const request = response.request();
    return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/assets/content';
  }, {timeout: ASSET_UPLOAD_TIMEOUT});
  await overlay.getByRole('button', {name: 'Upload'}).click();
  expect((await uploadResponse).ok()).toBe(true);
  const assetRow = page.getByRole('row', {name: new RegExp(escapeRegExp(fileName))});
  await expect(assetRow).toBeVisible({timeout: ASSET_UPLOAD_TIMEOUT});
  const closeButton = overlay.getByRole('button', {name: 'Close'});
  if (await closeButton.isVisible().catch(() => false)) {
    await closeButton.click();
    await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
  }
  await assetRow.getByRole('button', {name: `Edit asset ${fileName}`}).click();
  await expect(page.getByText(/[0-9.]+ (B|KB|MB|GB|TB) large asset/)).toBeVisible({timeout: LONG_UI_TIMEOUT});
  // The editor is a modal now; leave the page clear for the next case.
  await page.getByRole('button', {name: 'Close editor'}).click();
  await expect(page.getByRole('button', {name: 'Close editor'})).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// ---- Explorer directory helpers ----
//
// The secrets/plain values and assets pages share one Finder-style explorer: rows
// select, the inspector on the right carries Move/Rename/Delete, and the
// pathbar (`explorer-pathbar`) echoes the selection's full location. These
// helpers drive that shared surface; the caller has already navigated to the
// right page.

export function explorerPathbar(page) {
  return page.getByTestId('explorer-pathbar');
}

export async function expectExplorerPath(page, pathText) {
  await expect(explorerPathbar(page)).toContainText(pathText, {timeout: LONG_UI_TIMEOUT});
}

export async function selectExplorerRow(page, name) {
  const row = page.getByRole('row', {name: new RegExp(escapeRegExp(name))}).first();
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.click();
  return row;
}

// Creates a folder under the current selection (a selected space's root, or a
// selected folder), which is how the toolbar button targets a parent.
export async function createExplorerFolder(page, name) {
  await page.getByRole('button', {name: 'New folder', exact: true}).click();
  const dialog = page.getByRole('dialog').filter({hasText: 'New folder'});
  await dialog.getByLabel('Folder name', {exact: true}).fill(name);
  await dialog.getByRole('button', {name: 'Create', exact: true}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// The Move dialog of the selected row. The move-to-another-space dialog it
// hands over to is a dialog titled "Move ..." as well, so it is excluded.
function explorerMoveDialog(page) {
  return page.getByRole('dialog').filter({hasText: /Move /}).filter({hasNot: page.getByTestId('space-move-confirm')});
}

// Moves the selected row via the inspector's Move dialog. destination is the
// option label: '/' for the space root, otherwise the folder's full path.
export async function moveExplorerSelection(page, destination) {
  await page.getByRole('button', {name: 'Move', exact: true}).click();
  const dialog = explorerMoveDialog(page);
  await expect(dialog).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await dialog.getByRole('button', {name: destination, exact: true}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// ---- Moves to another space ----
//
// A move to another space is a clone: the object is deleted and a new one is
// created in the destination under a new id, in one write. Every such move
// goes through one dialog (`space-move-overlay`), which asks the server for a
// preview first and enables its Move button only when nothing refuses.

// A move is a write of its operation group.
const SPACE_MOVE_ENDPOINTS = new Set(['/v1/write']);

function spaceMoveOverlay(page) {
  return page.getByTestId('space-move-overlay');
}

// Waits for the preview of the open move dialog. referrers lists deployment
// names the dialog must name as rewritten ([] asserts it names none);
// referrerPolicies lists network policy ids.
async function expectSpaceMovePreview(page, {state = 'ready', referrers, referrerPolicies = []} = {}) {
  const overlay = spaceMoveOverlay(page);
  await expect(overlay).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await expect(overlay).toHaveAttribute('data-state', state, {timeout: LONG_UI_TIMEOUT});
  if (referrers !== undefined && referrers.length === 0 && referrerPolicies.length === 0) {
    await expect(overlay.getByTestId('space-move-no-referrers')).toBeVisible();
  }
  for (const name of referrers || []) {
    await expect(overlay.getByTestId('space-move-referrers')).toContainText(name);
  }
  for (const policyId of referrerPolicies) {
    await expect(overlay.getByTestId(`space-move-referrer-policy-${policyId}`)).toBeVisible();
  }
  return overlay;
}

async function confirmSpaceMove(page) {
  const overlay = spaceMoveOverlay(page);
  const confirm = overlay.getByTestId('space-move-confirm');
  await expect(confirm).toBeEnabled({timeout: LONG_UI_TIMEOUT});
  const response = page.waitForResponse(res => {
    const request = res.request();
    return request.method() === 'POST' && SPACE_MOVE_ENDPOINTS.has(new URL(request.url()).pathname);
  }, {timeout: LONG_UI_TIMEOUT});
  await confirm.click();
  expect((await response).ok()).toBe(true);
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// Asserts the open move dialog refuses the move with every code in codes,
// names every entry of entities in its refusals, keeps Move disabled, and
// closes it.
async function expectSpaceMoveRefused(page, {codes = [], entities = []} = {}) {
  const overlay = await expectSpaceMovePreview(page, {state: 'refused'});
  const refusals = overlay.getByTestId('space-move-refusals');
  await expect(refusals).toBeVisible();
  for (const code of codes) {
    await expect(refusals.locator(`[data-testid="space-move-refusal"][data-code="${code}"]`)).toBeVisible();
  }
  for (const entity of entities) {
    await expect(refusals).toContainText(entity);
  }
  await expect(overlay.getByTestId('space-move-confirm')).toBeDisabled();
  await overlay.getByTestId('space-move-cancel').click();
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// The explorer key of the selected row, `<kind>:<id>` for an item (`secret:12`,
// `plainValue:3`, `asset:7`), or '' while nothing is selected.
export async function explorerSelectionKey(page) {
  return (await page.locator('[data-testid="explorer-inspector"]:visible').getAttribute('data-selection')) || '';
}

async function openExplorerSpaceMove(page, {space, destination}) {
  await page.getByRole('button', {name: 'Move', exact: true}).click();
  const dialog = explorerMoveDialog(page);
  await expect(dialog).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await dialog.getByLabel('Destination space', {exact: true}).selectOption({label: space});
  await dialog.getByRole('button', {name: destination, exact: true}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// Moves the selected item into another space: the Move dialog's destination
// space picker, then the move-to-another-space dialog. destination names the
// folder option inside that space ('/' for the space root — a fresh space
// pick always resets to it). Only item dialogs offer the picker; folder moves
// stay within their space. Returns the explorer keys {before, after}: the
// selection follows the move to the clone, whose id is new.
export async function moveExplorerSelectionToSpace(page, {space, destination = '/', referrers} = {}) {
  const before = await explorerSelectionKey(page);
  expect(before, 'an item must be selected before it is moved').toMatch(/^(secret|plainValue|asset):\d+$/);
  await openExplorerSpaceMove(page, {space, destination});
  await expectSpaceMovePreview(page, {referrers});
  await confirmSpaceMove(page);
  let after = '';
  await expect.poll(async () => {
    after = await explorerSelectionKey(page);
    return after !== '' && after !== before;
  }, {message: 'expected the selection to follow the move to the clone', timeout: LONG_UI_TIMEOUT}).toBe(true);
  expect(after.split(':')[0], 'the clone is of the same kind').toBe(before.split(':')[0]);
  return {before, after};
}

// Attempts a cross-space move the server must refuse. The preview reports the
// refusal, so the move is never sent: the dialog shows the reason under its
// code and keeps Move disabled.
export async function expectMoveToSpaceBlocked(page, {space, destination = '/', code, entities = []}) {
  const before = await explorerSelectionKey(page);
  await openExplorerSpaceMove(page, {space, destination});
  await expectSpaceMoveRefused(page, {codes: [code], entities});
  expect(await explorerSelectionKey(page), 'a refused move leaves the selection alone').toBe(before);
}

// Deletes the selection expecting the server to refuse (e.g. a mounted
// asset): the confirm dialog closes itself, the error line reports, and the
// caller asserts the row survived.
export async function expectDeleteSelectionBlocked(page, {message}) {
  await page.getByRole('button', {name: 'Delete', exact: true}).click();
  const dialog = page.getByRole('dialog').filter({hasText: 'Confirm delete'});
  await dialog.getByRole('button', {name: 'Confirm', exact: true}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByText(message)).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await page.getByRole('button', {name: 'Dismiss error'}).click();
}

// Filters the explorer to name and selects its row. An active query
// force-expands whatever matches, so this reaches rows whose space or folder
// is collapsed in the caller's persisted view.
export async function searchExplorerAndSelect(page, placeholder, name) {
  await page.getByPlaceholder(placeholder).fill(name);
  await selectExplorerRow(page, name);
}

export async function clearExplorerSearch(page, placeholder) {
  await page.getByPlaceholder(placeholder).fill('');
}

export async function renameExplorerSelection(page, newName) {
  await page.getByRole('button', {name: 'Rename', exact: true}).click();
  const nameInput = page.getByLabel('New name', {exact: true});
  await nameInput.fill(newName);
  await nameInput.press('Enter');
  await expect(nameInput).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function deleteExplorerSelection(page) {
  await page.getByRole('button', {name: 'Delete', exact: true}).click();
  const dialog = page.getByRole('dialog').filter({hasText: 'Confirm delete'});
  await dialog.getByRole('button', {name: 'Confirm', exact: true}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// The inspector closes on its own when the page is left and entered again, so
// there may be nothing to close.
export async function closeExplorerInspector(page) {
  const close = page.getByRole('button', {name: 'Close details', exact: true});
  if (await close.isVisible()) await close.click();
}

// Creates a secret/plain value through the toolbar against the current selection's
// folder, asserting the create dialog names that location.
export async function createValueInSelection(page, {type, name, value, location}) {
  await page.getByRole('button', {name: `New ${valueTypeLabel(type)}`, exact: true}).click();
  const dialog = page.getByTestId(`create-${valueTypeSlug(type)}-overlay`).getByRole('dialog');
  if (location) {
    // location reads `<space>/<folders...>/`. The dialog renders the space as
    // a select whose text contains every visible space, so assert the chosen
    // option and the folder-path label separately.
    const [space, ...folders] = location.split('/').filter(Boolean);
    await expect(dialog.getByLabel('Destination space', {exact: true}).locator('option:checked'))
      .toHaveText(space, {timeout: LONG_UI_TIMEOUT});
    if (folders.length) await expect(dialog).toContainText(`/${folders.join('/')}/`);
  }
  await dialog.getByPlaceholder(`${valueTypeLabel(type)} name`).fill(name);
  await fillCodeEditor(dialog, `Value for new ${valueTypeLabel(type)}`, value);
  await dialog.getByRole('button', {name: `Add ${valueTypeLabel(type)}`}).click();
  await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// Walks the secrets/plain values explorer through the full folder lifecycle:
// nested folders, creating items inside them, moving items in and out, moving
// and renaming a folder, and both the empty-delete and non-empty-rejection
// paths.
export async function verifyVaultDirectoryExplorer(page) {
  await byTestId(page, 'nav-secrets', page.getByText('Vault', {exact: true})).click();
  await expect(page.getByPlaceholder('Search secrets / plain values')).toBeVisible();

  await test.step('create nested folders', async () => {
    await selectExplorerRow(page, 'global');
    await createExplorerFolder(page, 'e2e-folder-a');
    await expectExplorerPath(page, 'global/e2e-folder-a');
    await createExplorerFolder(page, 'e2e-folder-b');
    await expectExplorerPath(page, 'global/e2e-folder-a/e2e-folder-b');
  });

  await test.step('create plain value and secret inside folders', async () => {
    await createValueInSelection(page, {
      type: 'plainValue', name: 'e2e.dir.config', value: 'dir-config-value',
      location: 'global/e2e-folder-a/e2e-folder-b/',
    });
    await expectExplorerPath(page, 'global/e2e-folder-a/e2e-folder-b/e2e.dir.config');
    await selectExplorerRow(page, 'e2e-folder-a');
    await createValueInSelection(page, {
      type: 'secret', name: 'e2e.dir.secret', value: 'dir-secret-value',
      location: 'global/e2e-folder-a/',
    });
    await expectExplorerPath(page, 'global/e2e-folder-a/e2e.dir.secret');
  });

  await test.step('move plain value out to the root and back into a folder', async () => {
    await selectExplorerRow(page, 'e2e.dir.config');
    await moveExplorerSelection(page, '/');
    await expectExplorerPath(page, 'global/e2e.dir.config');
    await expect(explorerPathbar(page)).not.toContainText('e2e-folder-b');
    await moveExplorerSelection(page, 'e2e-folder-a');
    await expectExplorerPath(page, 'global/e2e-folder-a/e2e.dir.config');
  });

  await test.step('move, rename, and delete a folder', async () => {
    await selectExplorerRow(page, 'e2e-folder-b');
    await moveExplorerSelection(page, '/');
    await expectExplorerPath(page, 'global/e2e-folder-b');
    await moveExplorerSelection(page, 'e2e-folder-a');
    await expectExplorerPath(page, 'global/e2e-folder-a/e2e-folder-b');
    await renameExplorerSelection(page, 'e2e-folder-c');
    await expectExplorerPath(page, 'global/e2e-folder-a/e2e-folder-c');
    await deleteExplorerSelection(page);
    await expect(page.getByRole('row', {name: /e2e-folder-c/})).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });

  await test.step('non-empty folder delete is rejected', async () => {
    await selectExplorerRow(page, 'e2e-folder-a');
    await deleteExplorerSelection(page);
    await expect(page.getByText(REFUSED_BY_A_LAW)).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await page.getByRole('button', {name: 'Dismiss error'}).click();
    await expect(page.getByRole('row', {name: /e2e\.dir\.config/})).toBeVisible();
    await expect(page.getByRole('row', {name: /e2e\.dir\.secret/})).toBeVisible();
    await closeExplorerInspector(page);
  });
}

// Walks the assets explorer through the same folder lifecycle, plus moving a
// non-empty folder to prove the subtree travels with it.
export async function verifyAssetDirectoryExplorer(page) {
  await byTestId(page, 'nav-assets', page.getByText('Assets')).click();
  await expect(page.getByPlaceholder('Search assets')).toBeVisible();

  await test.step('create nested folders', async () => {
    await selectExplorerRow(page, 'global');
    await createExplorerFolder(page, 'e2e-asset-folder-a');
    await expectExplorerPath(page, 'global/e2e-asset-folder-a');
    await createExplorerFolder(page, 'e2e-asset-folder-b');
    await expectExplorerPath(page, 'global/e2e-asset-folder-a/e2e-asset-folder-b');
  });

  await test.step('create an asset inside a nested folder', async () => {
    await page.getByRole('button', {name: 'New asset', exact: true}).click();
    await page.getByLabel('New asset name').fill('e2e-dir-asset.txt');
    await fillCodeEditor(page, 'Content for asset e2e-dir-asset.txt', 'dir-asset-content');
    const createResponse = page.waitForResponse(response => {
      const request = response.request();
      return request.method() === 'POST' && new URL(request.url()).pathname === '/v1/assets/content';
    }, {timeout: LONG_UI_TIMEOUT});
    await page.getByRole('button', {name: 'Create asset'}).click();
    expect((await createResponse).ok()).toBe(true);
    // The modal editor closes itself after a successful create.
    await expect(page.getByRole('button', {name: 'Create asset'})).toBeHidden({timeout: LONG_UI_TIMEOUT});
    await expectExplorerPath(page, 'global/e2e-asset-folder-a/e2e-asset-folder-b/e2e-dir-asset.txt');
  });

  await test.step('move the asset out to the root and back in by path', async () => {
    await moveExplorerSelection(page, '/');
    await expectExplorerPath(page, 'global/e2e-dir-asset.txt');
    await expect(explorerPathbar(page)).not.toContainText('e2e-asset-folder-b');
    await moveExplorerSelection(page, 'e2e-asset-folder-a/e2e-asset-folder-b');
    await expectExplorerPath(page, 'global/e2e-asset-folder-a/e2e-asset-folder-b/e2e-dir-asset.txt');
  });

  await test.step('a moved folder takes its contents with it', async () => {
    await selectExplorerRow(page, 'e2e-asset-folder-b');
    await moveExplorerSelection(page, '/');
    await expectExplorerPath(page, 'global/e2e-asset-folder-b');
    await renameExplorerSelection(page, 'e2e-asset-folder-c');
    await expectExplorerPath(page, 'global/e2e-asset-folder-c');
    await selectExplorerRow(page, 'e2e-dir-asset.txt');
    await expectExplorerPath(page, 'global/e2e-asset-folder-c/e2e-dir-asset.txt');
  });

  await test.step('delete an empty folder; a non-empty delete is rejected', async () => {
    await selectExplorerRow(page, 'e2e-asset-folder-a');
    await deleteExplorerSelection(page);
    await expect(page.getByRole('row', {name: /e2e-asset-folder-a/})).toBeHidden({timeout: LONG_UI_TIMEOUT});
    await selectExplorerRow(page, 'e2e-asset-folder-c');
    await deleteExplorerSelection(page);
    await expect(page.getByText(REFUSED_BY_A_LAW)).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await page.getByRole('button', {name: 'Dismiss error'}).click();
    await expect(page.getByRole('row', {name: /e2e-dir-asset\.txt/})).toBeVisible();
    await closeExplorerInspector(page);
  });
}

export async function expectDeploymentOutput(page, name, expectedLines) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = byTestId(page, `deployment-row-${name}`, page.locator('tr').filter({hasText: name}));
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await openDeploymentLogsSearch(page, row);
  for (const line of expectedLines) {
    await expectOutputText(page, line);
  }
}

// deploymentOutputMatches searches the output of a deployment again and gives
// the groups of every match of pattern, a global regular expression.
export async function deploymentOutputMatches(page, name, pattern) {
  await openDeploymentOutput(page, name);
  const output = await logsResultText(page);
  return [...output.matchAll(pattern)].map(match => match.slice(1));
}

export async function expectDeploymentOutputOccurrences(page, name, text, count) {
  await openDeploymentOutput(page, name);
  await expect.poll(async () => {
    const occurrences = await outputOccurrenceCount(page, text);
    if (occurrences < count) await page.getByTestId('logs-search-button').click();
    return occurrences;
  }, {message: `expected ${name} output to contain ${count} occurrences of ${text}`, timeout: PGBACKREST_TIMEOUT}).toBeGreaterThanOrEqual(count);
}

export async function expectDeploymentOutputDistinctMatches(page, name, pattern, count) {
  await openDeploymentOutput(page, name);
  await expect.poll(async () => {
    const output = await logsResultText(page);
    const distinct = new Set([...output.matchAll(pattern)].map(match => match[1] ?? match[0]));
    if (distinct.size < count) await page.getByTestId('logs-search-button').click();
    return distinct.size;
  }, {message: `expected ${name} output to contain ${count} distinct matches of ${pattern}`, timeout: LOG_OUTPUT_TIMEOUT}).toBeGreaterThanOrEqual(count);
}

// readDeploymentOutputMatch pulls a value out of a deployment's own output —
// used to learn a workload's stable inbound address from the workload itself,
// which is the only cross-space, cross-node way to address it (DNS is
// node-local and address env refs cannot cross a space boundary).
export async function readDeploymentOutputMatch(page, name, pattern) {
  await openDeploymentOutput(page, name);
  let value = null;
  await expect.poll(async () => {
    const output = await logsResultText(page);
    const match = output.match(pattern);
    value = match ? (match[1] ?? match[0]) : null;
    if (!value) await page.getByTestId('logs-search-button').click();
    return value;
  }, {message: `expected ${name} output to match ${pattern}`, timeout: LOG_OUTPUT_TIMEOUT}).not.toBeNull();
  return value;
}

export async function deploymentOutputOccurrenceCount(page, name, text) {
  await openDeploymentOutput(page, name);
  return outputOccurrenceCount(page, text);
}

async function openDeploymentOutput(page, name) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = byTestId(page, `deployment-row-${name}`, page.locator('tr').filter({hasText: name}));
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await openDeploymentLogsSearch(page, row);
}

async function outputOccurrenceCount(page, text) {
  const output = await logsResultText(page);
  return output.split(text).length - 1;
}

export async function expectHTTPText(url, expectedText, {timeout = DEPLOYMENT_RUNNING_TIMEOUT} = {}) {
  await expect.poll(async () => {
    try {
      const response = await fetch(url, {cache: 'no-store'});
      if (!response.ok) return '';
      return await response.text();
    } catch {
      return '';
    }
  }, {message: `expected ${url} to contain ${expectedText}`, timeout}).toContain(expectedText);
}

// expectHTTPBlocked waits for the URL to stop answering, then requires it to
// stay unreachable for holdMs so a transient recreate gap cannot pass as an
// applied source filter.
export async function expectHTTPBlocked(url, {timeout = DEPLOYMENT_RUNNING_TIMEOUT, holdMs = 4000} = {}) {
  const probe = async () => {
    try {
      await fetch(url, {cache: 'no-store', signal: AbortSignal.timeout(2000)});
      return 'reachable';
    } catch {
      return 'blocked';
    }
  };
  await expect.poll(probe, {message: `expected ${url} to become unreachable`, timeout}).toBe('blocked');
  const deadline = Date.now() + holdMs;
  while (Date.now() < deadline) {
    expect(await probe(), `expected ${url} to stay unreachable`).toBe('blocked');
    await new Promise(resolve => setTimeout(resolve, 500));
  }
}

export async function expectTLSIngress(hostname, {backend, certificateBundle, timeout = DEPLOYMENT_RUNNING_TIMEOUT} = {}) {
  if (!backend || !certificateBundle) throw new Error('TLS ingress backend and certificate bundle are required');
  const expectedBody = `backend=${backend}\nsni=${hostname}\n`;
  const expectedFingerprint = new crypto.X509Certificate(Buffer.from(certificateBundle, 'base64')).fingerprint256;
  await expect.poll(async () => {
    try {
      return await requestTLSIngress(hostname);
    } catch {
      return null;
    }
  }, {message: `expected TLS ingress for ${hostname}`, timeout}).toEqual({
    body: expectedBody,
    fingerprint: expectedFingerprint,
  });
}

export async function expectTLSIngressUnavailable(hostname, {timeout = DEPLOYMENT_RUNNING_TIMEOUT} = {}) {
  await expectTLSProbeRejected(hostname, `expected TLS ingress for ${hostname} to fail closed`, timeout);
}

function requestTLSIngress(hostname) {
  const tunnelHost = process.env.OPD_TLS_INGRESS_HOST || 'host.docker.internal';
  const tunnelPort = Number(process.env.OPD_TLS_INGRESS_PORT || '18443');
  const ca = Buffer.from(process.env.OPD_TLS_INGRESS_CA_B64 || '', 'base64');
  if (ca.length === 0) return Promise.reject(new Error('OPD_TLS_INGRESS_CA_B64 is required'));
  return new Promise((resolve, reject) => {
    let fingerprint;
    const req = https.request({
      host: tunnelHost,
      port: tunnelPort,
      path: '/',
      method: 'GET',
      servername: hostname,
      headers: {host: hostname},
      ca,
      rejectUnauthorized: true,
      agent: false,
    }, response => {
      let body = '';
      response.setEncoding('utf8');
      response.on('data', chunk => { body += chunk; });
      response.on('end', () => {
        if (response.statusCode !== 200) {
          reject(new Error(`TLS ingress ${hostname} returned HTTP ${response.statusCode}`));
          return;
        }
        resolve({body, fingerprint});
      });
    });
    req.on('socket', socket => socket.on('secureConnect', () => {
      fingerprint = socket.getPeerCertificate().fingerprint256;
    }));
    req.setTimeout(10_000, () => req.destroy(new Error(`TLS ingress ${hostname} timed out`)));
    req.on('error', reject);
    req.end();
  });
}

// buildStep is for text a build prints after work of its own, which the
// timeout of a UI reaction does not cover.
export async function expectPrepareOutput(page, name, expectedText, {buildStep = false} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = byTestId(page, `deployment-row-${name}`, page.locator('tr').filter({hasText: name}));
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByTitle('View prepare output').click();
  await expect(page.getByTestId('prepare-output-overlay')).toBeVisible();
  await expect(page.getByTestId('prepare-output-text')).toContainText(expectedText, {timeout: buildStep ? PREPARATION_TIMEOUT : LONG_UI_TIMEOUT});
  await page.getByRole('button', {name: 'Close'}).click();
  await expect(page.getByTestId('prepare-output-overlay')).toBeHidden();
}

export async function deploymentRestartCount(page, {name, machine} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = byTestId(page, `deployment-row-${name}`, deploymentRow(page, {name, machine}));
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const text = await row.getByTestId(`deployment-restarts-${name}`).textContent();
  return Number.parseInt(text || '0', 10) || 0;
}

export async function expectDeploymentRestartCount(page, nameOrOpts, count) {
  const {name, machine, expectedCount} = typeof nameOrOpts === 'string'
    ? {name: nameOrOpts, expectedCount: count}
    : {name: nameOrOpts.name, machine: nameOrOpts.machine, expectedCount: nameOrOpts.count};
  await expect.poll(async () => {
    return await deploymentRestartCount(page, {name, machine});
  }, {message: `expected ${name} to restart ${expectedCount} times`, timeout: RESTART_TIMEOUT}).toBe(expectedCount);
  const row = byTestId(page, `deployment-row-${name}`, deploymentRow(page, {name, machine}));
  await expect(row.getByTitle('View run output').last()).toContainText('Running', {timeout: LONG_UI_TIMEOUT});
}

async function expectMachineConnected(page, machine) {
  await byTestId(page, 'nav-cluster', page.getByText('Machines')).click();
  const row = await clusterMachineRow(page, machine, UPGRADE_TIMEOUT);
  await expect(row).toContainText('connected', {timeout: UPGRADE_TIMEOUT});
}

async function selectDeploymentNode(dialog, nodeName) {
  const select = byTestId(dialog, 'deployment-node-select', selectField(dialog, 'Node'));
  const option = select.locator('option').filter({hasText: nodeName});
  await expect(option).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
  await select.selectOption(await option.getAttribute('value'));
}

// A row of the Nodes tab, found by its exact name. The name is a plain cell
// now; renaming happens in the inspector the row opens.
async function clusterMachineRow(page, machine, timeout = LONG_UI_TIMEOUT) {
  await page.getByTestId('nodes-tab-nodes').click();
  const escaped = machine.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const row = page.locator('[data-testid^="machine-row-"]')
    .filter({has: page.locator('[data-testid="node-name"]', {hasText: new RegExp(`^${escaped}$`)})});
  await expect(row, `expected machine row for ${machine}`).toBeVisible({timeout});
  return row;
}

export async function expectDeploymentRunning(page, opts = {}) {
  const {name, machine} = typeof opts === 'string' ? {name: opts} : opts;
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  const prepareStatus = row.getByTestId(`deployment-prepare-status-${name}`);
  await expect(prepareStatus).toContainText(/\b(ready|failed)\b/, {timeout: PREPARATION_TIMEOUT});

  const prepareText = ((await prepareStatus.textContent()) || '').trim();
  if (/\bfailed\b/.test(prepareText)) {
    await prepareStatus.click();
    const output = page.getByTestId('prepare-output-text');
    await expect(output).toBeVisible({timeout: LONG_UI_TIMEOUT});
    const details = ((await output.textContent()) || '').trim();
    throw new Error(`deployment ${name} preparation failed${details ? `:\n${details}` : ''}`);
  }

  const runnerStatus = row.getByTestId(`deployment-runner-status-${name}`);
  await expect(runnerStatus).toHaveText('Running', {timeout: RUNNER_START_TIMEOUT});
}

export async function expectDeploymentStopped(page, opts = {}) {
  const {name, machine} = typeof opts === 'string' ? {name: opts} : opts;
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  await showStoppedDeployments(page);
  const row = deploymentRow(page, {name, machine});
  await expect(row.getByTestId(`deployment-runner-status-${name}`)).toHaveText('Stopped', {timeout: RESTART_TIMEOUT});
}

async function openDeploymentLogsSearch(page, row) {
  // During a rollover the row shows one status badge per instance;
  // all of them open the same deployment's run output, so take the newest.
  await row.getByTitle('View run output').last().click();
  await expect(byTestId(page, 'nav-logs', page.getByText('Logs'))).toBeVisible();
  await expect(page.getByTestId('logs-space-filter')).toBeVisible();
  await expect(page.getByTestId('logs-deployment-select')).not.toHaveAttribute('data-value', '');
  await expect(page.getByTestId('logs-results')).toBeVisible();
  // Opening the pane does not replace the hook, so a read taken straight after
  // switching deployments can still observe the previous deployment's records —
  // counts and matches would then belong to a workload nobody asked about.
  // Clear and re-issue: the page drops stale responses by generation, so
  // whatever repopulates the hook belongs to the deployment now selected. -1
  // means the response is still in flight; 0 is a legitimate empty result.
  await page.evaluate(() => { window.__logsResult = null; });
  await page.getByTestId('logs-search-button').click();
  await expect.poll(
    async () => page.evaluate(() => window.__logsResult?.records?.length ?? -1),
    {message: 'expected the run output search to land for the deployment just opened', timeout: LOG_OUTPUT_TIMEOUT},
  ).toBeGreaterThanOrEqual(0);
}

async function openDeletedDeploymentsList(page) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  await page.getByTestId('deleted-deployments-button').click();
  const overlay = page.getByTestId('deleted-deployments-overlay');
  await expect(overlay).toBeVisible({timeout: LONG_UI_TIMEOUT});
  return overlay;
}

function deletedDeploymentRow(overlay, name) {
  return overlay.locator(`[data-testid^="deleted-deployments-row-"][data-deployment-name="${name}"]`);
}

export async function expectDeletedDeploymentListed(page, {name} = {}) {
  const overlay = await openDeletedDeploymentsList(page);
  await expect(deletedDeploymentRow(overlay, name).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await overlay.getByRole('button', {name: 'Close', exact: true}).click();
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

export async function expectDeletedDeploymentReadable(page, {name, historyText = [], outputLines = []} = {}) {
  await step(`open deleted deployment ${name} from the deleted list`, async () => {
    const overlay = await openDeletedDeploymentsList(page);
    const row = deletedDeploymentRow(overlay, name).first();
    await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await row.locator('[data-testid^="deleted-deployments-open-"]').click();
    await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
  });

  const inspector = page.getByTestId('deleted-deployment-inspector');
  await step('the view is read-only and labelled as deleted', async () => {
    await expect(inspector).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await expect(inspector.getByTestId('deleted-tag')).toBeVisible();
    await expect(inspector.getByTestId('deleted-deployment-line')).toContainText('This deployment was deleted');
    for (const control of ['Update', 'Restart', 'Stop', 'Delete']) {
      await expect(inspector.getByRole('button', {name: control, exact: true})).toHaveCount(0);
    }
  });

  await step('history of the deleted deployment', async () => {
    await inspector.getByRole('button', {name: 'History', exact: true}).click();
    const table = inspector.getByTestId('deployment-history-table');
    for (const text of ['created', 'deleted', ...historyText]) {
      await expect(table).toContainText(text, {timeout: LONG_UI_TIMEOUT});
    }
    await expect(table.getByText('revert', {exact: true})).toHaveCount(0);
    await inspector.getByRole('button', {name: 'Details', exact: true}).click();
  });

  await step('logs of the deleted deployment', async () => {
    await inspector.getByTestId('deleted-deployment-logs').click();
    await expect(page.getByTestId('logs-deleted-note')).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await expect(page.getByTestId('logs-deployment-select')).not.toHaveAttribute('data-value', '');
    await expect(page.getByTestId('logs-results')).toBeVisible();
    await page.evaluate(() => { window.__logsResult = null; });
    await page.getByTestId('logs-search-button').click();
    await expect.poll(
      async () => page.evaluate(() => window.__logsResult?.records?.length ?? -1),
      {message: 'expected the log search to land for the deleted deployment', timeout: LOG_OUTPUT_TIMEOUT},
    ).toBeGreaterThanOrEqual(0);
    for (const line of outputLines) {
      await expectOutputText(page, line);
    }
  });

  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  await expect(inspector).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await inspector.getByLabel('Close inspector').click();
  await expect(inspector).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// The deployments table hides stopped deployments by default; a flow that
// needs to find one turns the Stopped state back on in the state filter.
export async function showStoppedDeployments(page) {
  const filter = page.getByTestId('state-filter');
  if (await filter.count() === 0) return;
  await filter.click();
  const item = page.getByTestId('state-filter-row-stopped');
  await expect(item).toBeVisible();
  if (await item.getAttribute('aria-checked') !== 'true') {
    await item.click();
  }
  await page.mouse.click(2, 2);
  await expect(item).toBeHidden();
}

function deploymentRow(page, {name, machine, space} = {}) {
  let row = page.locator('tr').filter({hasText: name});
  if (machine) row = row.filter({hasText: machine});
  if (space) row = row.filter({hasText: space});
  return row.first();
}

async function waitForHealthyApp(page) {
  await expect.poll(async () => {
    try {
      return await page.evaluate(async () => {
        try {
          const response = await fetch('/v1/healthz', {cache: 'no-store'});
          return response.ok;
        } catch {
          return false;
        }
      });
    } catch {
      return false;
    }
  }, {message: 'expected OpenDeploy web API to recover', timeout: UPGRADE_TIMEOUT}).toBe(true);
}

// Deployment editors open as tabs on the Deployments page. Hidden tabs stay
// mounted, so an editor is always looked up as the visible panel; the system
// group overlay carries the same test id and resolves the same way.
function editorPanel(page, testID) {
  return page.locator(`[data-testid="${testID}"]:visible`).last();
}

// The editor remembers the last UI/Code choice per browser and opens in Code
// by default, so form-driven helpers switch explicitly.
async function selectEditorMode(dialog, mode) {
  const tab = dialog.getByTestId(`deployment-editor-mode-${mode}`);
  await expect(tab).toBeVisible({timeout: LONG_UI_TIMEOUT});
  if (await tab.getAttribute('aria-selected') !== 'true') await tab.click();
  await expect(tab).toHaveAttribute('aria-selected', 'true', {timeout: LONG_UI_TIMEOUT});
}

// The footer's source status pill reads Source not validated, Validating...,
// Source valid, Source unchanged, or Source invalid.
async function expectSourceStatus(dialog, text) {
  await expect(dialog.getByTestId('source-status-button')).toContainText(text, {timeout: VALIDATE_REQUEST_TIMEOUT});
}

// Picks the index-th row of the footer version dropdown (newest first).
async function selectDeploymentVersion(dialog, index = 0) {
  await dialog.getByTestId('version-select-button').click();
  const options = dialog.getByTestId('version-option');
  await expect(options.first()).toBeVisible({timeout: VALIDATE_REQUEST_TIMEOUT});
  await options.nth(index).click();
  await expect(dialog.getByTestId('version-select-panel')).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

function byTestId(root, testID, fallback) {
  return root.getByTestId(testID).or(fallback).first();
}

async function fillCodeEditor(root, ariaLabel, value) {
  const host = root.getByLabel(ariaLabel, {exact: true});
  await expect(host).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const editor = host.locator('.cm-content');
  await expect(editor).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await editor.fill(String(value ?? ''));
}

async function setDeploymentEnvVars(dialog, env) {
  const entries = Object.entries(env || {}).filter(([key]) => key);
  if (entries.length === 0) return;

  await byTestId(dialog, 'deployment-env-vars-toggle', dialog.getByRole('button', {name: 'View / edit'})).click();
  const pane = dialog.getByRole('heading', {name: 'Environment variables'})
    .locator('xpath=ancestor::div[contains(@class, "border-l")][1]');

  for (const [key, value] of entries) {
    let row = await existingEnvRow(pane, key);
    if (value === null) {
      if (row) await row.getByRole('button', {name: 'Remove'}).click();
      continue;
    }
    if (!row) {
      await pane.getByRole('button', {name: '+ Add environment variable'}).click();
      row = pane.locator('tbody tr').last();
      await row.locator('input').first().fill(key);
    }

    const ref = envVarRef(value);
    if (ref.type !== 'value') {
      await row.locator('select').selectOption(ref.type);
      await selectEnvReference(row, ref);
    } else {
      await row.locator('input').nth(1).fill(ref.value);
    }
  }

  await pane.getByRole('button', {name: 'Close'}).click();
  await expect(pane).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function existingEnvRow(pane, key) {
  const rows = pane.locator('tbody tr');
  const count = await rows.count();
  for (let i = 0; i < count; i += 1) {
    const row = rows.nth(i);
    if (await row.locator('input').first().inputValue() === key) return row;
  }
  return null;
}

async function setDeploymentUpgradeStrategy(dialog, {strategy = UPGRADE_RECREATE, readinessTimeoutSeconds = 600} = {}) {
  if (String(strategy) === UPGRADE_RECREATE) return;
  await dialog.getByText(/^Upgrade strategy:/).locator('xpath=ancestor::div[contains(@class, "justify-between")][1]').getByRole('button').click();
  const pane = dialog.getByRole('heading', {name: 'Upgrade strategy'}).locator('xpath=ancestor::div[contains(@class, "border-l")][1]');
  await field(pane, 'Strategy').locator('select').selectOption(String(strategy));
  if (String(strategy) === UPGRADE_ROLLOVER) {
    await field(pane, 'Readiness timeout').getByRole('spinbutton').fill(String(readinessTimeoutSeconds));
  }
  await pane.getByTitle('Close').click();
  await expect(pane).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function setDeploymentPortForwarding(dialog, portForwarding) {
  const rows = portForwarding || [];
  if (rows.length === 0) return;
  const pane = await openDeploymentNetworkingPane(dialog);
  const section = pane.getByText('Port forwarding', {exact: true}).locator('xpath=ancestor::div[contains(@class, "border")][1]');
  await expect(section).toBeVisible({timeout: LONG_UI_TIMEOUT});
  for (const rule of rows) {
    await section.getByRole('button', {name: 'Add port'}).click();
    const row = section.locator('tbody tr').last();
    await row.locator('select').selectOption(String(rule.protocol || PORT_FORWARD_TCP));
    const hostPortInput = row.locator('input').nth(0);
    await hostPortInput.pressSequentially(String(rule.hostPort));
    await expect(hostPortInput).toBeFocused();
    await expect(hostPortInput).toHaveValue(String(rule.hostPort));
    const containerPortInput = row.locator('input').nth(1);
    await containerPortInput.pressSequentially(String(rule.containerPort));
    await expect(containerPortInput).toBeFocused();
    await expect(containerPortInput).toHaveValue(String(rule.containerPort));
    if (rule.allow !== undefined) {
      const allowInput = row.locator('input').nth(2);
      await allowInput.fill(rule.allow);
      await expect(allowInput).toHaveValue(rule.allow);
    }
  }
  await pane.getByTitle('Close').click();
  await expect(pane).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function setDeploymentIngress(dialog, ingress) {
  const routes = ingress || [];
  const pane = await openDeploymentNetworkingPane(dialog);
  const section = byTestId(pane, 'deployment-ingress-section', pane.getByText('Ingress', {exact: true}).locator('xpath=ancestor::div[contains(@class, "border")][1]'));
  await expect(section).toBeVisible({timeout: LONG_UI_TIMEOUT});
  while (await byTestId(section, 'deployment-ingress-row', section.locator('tbody tr')).count() > 0) {
    await byTestId(section, 'deployment-remove-ingress-route', section.getByTitle('Remove ingress route')).first().click();
  }
  for (const route of routes) {
    await byTestId(section, 'deployment-add-ingress-route', section.getByRole('button', {name: 'Add route'})).click();
    const row = byTestId(section, 'deployment-ingress-row', section.locator('tbody tr')).last();
    const hostnameInput = byTestId(row, 'deployment-ingress-hostname-input', row.locator('input').nth(0));
    await hostnameInput.pressSequentially(route.hostname);
    await expect(hostnameInput).toBeFocused();
    await expect(hostnameInput).toHaveValue(route.hostname);
    if (route.hostPort) {
      const hostPortInput = byTestId(row, 'deployment-ingress-host-port-input', row.locator('input').nth(1));
      await hostPortInput.pressSequentially(String(route.hostPort));
      await expect(hostPortInput).toBeFocused();
      await expect(hostPortInput).toHaveValue(String(route.hostPort));
    }
    const containerPortInput = byTestId(row, 'deployment-ingress-container-port-input', row.locator('input').nth(2));
    await containerPortInput.pressSequentially(String(route.containerPort));
    await expect(containerPortInput).toBeFocused();
    await expect(containerPortInput).toHaveValue(String(route.containerPort));
  }
  await pane.getByTitle('Close').click();
  await expect(pane).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function setDeploymentNetworkingMode(dialog, networkingMode) {
  const pane = await openDeploymentNetworkingPane(dialog);
  await byTestId(pane, 'deployment-networking-mode-select', selectField(pane, 'Mode')).selectOption(String(networkingMode));
  if (String(networkingMode) === NETWORKING_VIRTUAL) {
    await expect(pane.getByText('Port forwarding', {exact: true})).toBeVisible({timeout: LONG_UI_TIMEOUT});
  }
  await pane.getByTitle('Close').click();
  await expect(pane).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function setDeploymentDesiredRunning(dialog, running) {
  const toggle = dialog.getByTestId('deployment-desired-state-toggle');
  await expect(toggle).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const checked = await toggle.getAttribute('aria-checked') === 'true';
  if (checked !== running) await toggle.click();
  await expect(toggle).toHaveAttribute('aria-checked', String(running));
}

async function openDeploymentNetworkingPane(dialog) {
  const pane = dialog.getByRole('heading', {name: 'Networking'}).locator('xpath=ancestor::div[contains(@class, "border-l")][1]');
  if (await pane.isVisible().catch(() => false)) return pane;
  await dialog.getByText(/^Networking:/).locator('xpath=ancestor::div[contains(@class, "justify-between")][1]').getByRole('button').click();
  await expect(pane).toBeVisible({timeout: LONG_UI_TIMEOUT});
  return pane;
}

function envVarRef(value) {
  if (value && typeof value === 'object' && (value.type === 'secret' || value.type === 'plainValue' || value.type === 'address')) {
    return {type: value.type, name: value.name || ''};
  }
  return {type: 'value', value: String(value ?? '')};
}

async function selectEnvReference(row, {type, name}) {
  const picker = row.locator('input').nth(1);
  await picker.fill(name);
  await expect(row.locator('li').filter({hasText: name}).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await picker.press('Enter');
  // Address pickers label as "<space> / <name> (#id)".
  const selectedValue = type === 'address'
    ? new RegExp(`^.+ / ${escapeRegExp(name)} \\(#\\d+\\)$`)
    : versionedReferenceValue(name);
  await expect(picker).toHaveValue(selectedValue, {timeout: LONG_UI_TIMEOUT});
}

async function setDeploymentDataMountPath(dialog, mountPath) {
  await dialog.getByRole('button', {name: 'Click to manage'}).click();
  await expect(dialog.getByRole('heading', {name: 'Mounted volumes'})).toBeVisible();
  const pane = dialog.getByRole('heading', {name: 'Mounted volumes'}).locator('xpath=ancestor::div[contains(@class, "border-l")][1]');
  await field(pane, 'Container mount path').getByRole('textbox').fill(mountPath);
}

async function setDeploymentAssetMount(dialog, {asset, path: mountPath}) {
  const summary = dialog.getByText(/^(No mounted assets|\d+ mounted assets?)$/)
    .locator('xpath=ancestor::div[contains(@class, "justify-between")][1]');
  await summary.getByRole('button').click();
  await expect(dialog.getByRole('heading', {name: 'Mounted assets'})).toBeVisible();
  const pane = dialog.getByRole('heading', {name: 'Mounted assets'}).locator('xpath=ancestor::div[contains(@class, "border-l")][1]');
  // Opening the pane from the summary auto-adds an empty row; only add one
  // explicitly when none exists (e.g. reopening a pane that had its row removed).
  // exact: the preview button's aria-label "Preview mounted asset" would
  // otherwise substring-match "Mounted asset" too.
  if (await pane.getByLabel('Mounted asset', {exact: true}).count() === 0) {
    await pane.getByRole('button', {name: 'Add mount'}).click();
  }
  const assetSelect = pane.getByLabel('Mounted asset', {exact: true}).last();
  const assetOption = assetSelect.locator('option').filter({hasText: asset}).last();
  await expect(assetOption).toBeAttached({timeout: LONG_UI_TIMEOUT});
  const assetValue = await assetOption.getAttribute('value');
  await assetSelect.selectOption(assetValue);
  await expect(assetSelect).toHaveValue(assetValue);
  const pathInput = pane.getByLabel('Container path', {exact: true}).last();
  await pathInput.fill(mountPath);
  await expect(pathInput).toHaveValue(mountPath);
  await pathInput.blur();
  await expect(dialog.getByText('1 mounted asset')).toBeVisible();
  await pane.getByTitle('Close').click();
  await expect(pane).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

// JSON log lines are shredded server side into a message and a field map, so
// the raw line is never on the wire — assertions on structured output address
// msg and fields rather than matching the JSON text.
async function logsResultRecords(page) {
  return await page.evaluate(() =>
    (window.__logsResult?.records || []).map(r => ({msg: r.msg || '', fields: r.fields || {}})));
}

// matchesRecord takes an exact string, or a RegExp where a looser match is
// wanted. Every field value arrives as a string, numbers included: the app's
// {"count":3} reads back as fields.count === '3'.
function matchesRecord(record, msg, fields) {
  if (record.msg !== msg) return false;
  return Object.entries(fields).every(([key, want]) => {
    const got = record.fields[key];
    if (got === undefined) return false;
    return want instanceof RegExp ? want.test(got) : got === want;
  });
}

function describeRecord(msg, fields) {
  const parts = Object.entries(fields).map(([k, v]) => `${k}=${v instanceof RegExp ? v.source : v}`);
  return parts.length ? `${msg} (${parts.join(' ')})` : msg;
}

async function expectOutputRecord(page, msg, fields) {
  const deadline = Date.now() + LOG_OUTPUT_TIMEOUT;
  while (Date.now() < deadline) {
    const records = await logsResultRecords(page);
    if (records.some(record => matchesRecord(record, msg, fields))) return;
    await page.getByTestId('logs-search-button').click();
    await page.waitForTimeout(LOG_OUTPUT_POLL_TIMEOUT);
  }
  const records = await logsResultRecords(page);
  expect(
    records.some(record => matchesRecord(record, msg, fields)),
    `expected log output to contain record ${describeRecord(msg, fields)}, got ${JSON.stringify(records)}`,
  ).toBe(true);
}

// expectDeploymentOutputRecords is the structured-log counterpart of
// expectDeploymentOutput: each entry is [msg, fields].
export async function expectDeploymentOutputRecords(page, name, expectedRecords) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = byTestId(page, `deployment-row-${name}`, page.locator('tr').filter({hasText: name}));
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await openDeploymentLogsSearch(page, row);
  for (const [msg, fields = {}] of expectedRecords) {
    await expectOutputRecord(page, msg, fields);
  }
}

async function expectOutputText(page, text) {
  const deadline = Date.now() + LOG_OUTPUT_TIMEOUT;
  while (Date.now() < deadline) {
    if ((await logsResultText(page)).includes(text)) return;
    await page.getByTestId('logs-search-button').click();
    await page.waitForTimeout(LOG_OUTPUT_POLL_TIMEOUT);
  }
  expect(await logsResultText(page), `expected log output to contain ${text}`).toContain(text);
}

function trackRepoValidateRequests(page) {
  const requests = [];
  const responses = [];
  const isValidateRequest = request => {
    const url = new URL(request.url());
    return request.method() === 'POST' && url.pathname === '/v1/repos/validate';
  };
  const handler = request => {
    if (isValidateRequest(request)) requests.push(request);
  };
  const responseHandler = response => {
    if (isValidateRequest(response.request())) responses.push(response);
  };
  page.on('request', handler);
  page.on('response', responseHandler);

  return {
    async expectCount(count, message) {
      await expect.poll(() => requests.length, {message, timeout: VALIDATE_REQUEST_TIMEOUT}).toBe(count);
    },
    async expectResponseCount(count, message) {
      await expect.poll(() => responses.length, {message, timeout: VALIDATE_REQUEST_TIMEOUT}).toBe(count);
    },
    async expectStableCount(count, message) {
      await expect(requests, message).toHaveLength(count);
      await expect(responses, message).toHaveLength(count);
      await page.waitForTimeout(STABLE_CHECK_DELAY);
      await expect(requests, message).toHaveLength(count);
      await expect(responses, message).toHaveLength(count);
    },
    stop() {
      page.off('request', handler);
      page.off('response', responseHandler);
    },
  };
}

function field(dialog, label) {
  return dialog.locator('label').filter({hasText: label}).first();
}

function textField(dialog, label) {
  return field(dialog, label).getByRole('textbox');
}

function selectField(dialog, label) {
  return field(dialog, label).locator('select');
}

function escapeRegExp(s) {
  return String(s).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export async function createSpaceViaUI(page, name) {
  await page.getByTestId('nav-spaces').click();
  await page.getByRole('button', {name: 'Add space'}).click();
  await page.getByPlaceholder('New space name').fill(name);
  await page.getByRole('button', {name: 'Save', exact: true}).click();
  const row = page.locator('[data-testid^="space-row-"]')
    .filter({has: page.getByLabel(`Space name ${name}`, {exact: true})});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  return Number((await row.getAttribute('data-testid')).replace('space-row-', ''));
}

export async function spaceIdByName(page, name) {
  await page.getByTestId('nav-spaces').click();
  // Built-in spaces render their name as text rather than an editable input,
  // so match on row text rather than the rename field's label.
  const row = page.locator('[data-testid^="space-row-"]').filter({hasText: name}).first();
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  return Number((await row.getAttribute('data-testid')).replace('space-row-', ''));
}

function networkPolicyDeploymentRow(form, side, name) {
  return form.locator(`[data-testid^="network-policy-${side}-deployment-row-"]`)
    .filter({has: form.page().getByText(name, {exact: true})});
}

// deploymentIdByName reads a deployment's id from the deployment picker of
// the network policy dialog, whose rows carry the id of their deployment.
// The kernel checks that run after the Playwright flow address workloads by
// id (netns `opendeploy-<id>-v<version>`, veth `od<id>s<slot>`), and this is
// the only place the UI exposes one.
export async function deploymentIdByName(page, name) {
  await page.getByTestId('nav-policies').click();
  await page.getByTestId('network-policy-add').click();
  const form = page.getByTestId('network-policy-editor');
  await expect(form).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await form.getByTestId('network-policy-source-kind-deployment').click();
  await form.getByTestId('network-policy-source-deployment').click();
  await form.getByTestId('network-policy-source-deployment-search').fill(name);
  const row = networkPolicyDeploymentRow(form, 'source', name);
  await expect(row).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
  const id = Number((await row.getAttribute('data-testid')).replace('network-policy-source-deployment-row-', ''));
  await row.click();
  await form.getByTestId('network-policy-cancel').click();
  await expect(form).toBeHidden({timeout: LONG_UI_TIMEOUT});
  return id;
}

// writeNetworkPolicyState hands the ids of the policy workloads to the
// orchestrator's post-flow kernel checks, which cannot authenticate to the API.
// Same channel as the backup-restore extension.
export function writeNetworkPolicyState(values) {
  const path = process.env.OPD_NETPOLICY_STATE || '/e2e/test-results/netpolicy.env';
  const lines = [
    '# Generated by the network policy E2E cases for the kernel checks.',
    ...Object.entries(values).map(([key, value]) => `${key}=${shellQuote(String(value))}`),
    '',
  ];
  fs.writeFileSync(path, lines.join('\n'));
  console.log(`[opendeploy-e2e] network policy kernel check state: ${JSON.stringify(values)}`);
}

async function networkPolicyRowIds(page) {
  const rows = page.locator('[data-testid^="network-policy-row-"]');
  const ids = [];
  for (let i = 0; i < await rows.count(); i += 1) {
    ids.push(Number((await rows.nth(i).getAttribute('data-testid')).replace('network-policy-row-', '')));
  }
  return ids;
}

// A space is named by its name and a deployment by its name, which the
// picker must hold once.
async function chooseNetworkPolicyPeer(form, side, kind, name) {
  await form.getByTestId(`network-policy-${side}-kind-${kind}`).click();
  if (kind === 'space') {
    await form.locator(`[data-testid^="network-policy-${side}-space-"]`)
      .filter({hasText: new RegExp(`^${escapeRegExp(name)}$`)}).click();
    return;
  }
  await form.getByTestId(`network-policy-${side}-deployment`).click();
  await form.getByTestId(`network-policy-${side}-deployment-search`).fill(name);
  const row = networkPolicyDeploymentRow(form, side, name);
  await expect(row).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
  await row.click();
}

async function fillNetworkPolicyForm(form, {sourceKind, source, destinationKind, destination, ports}) {
  await chooseNetworkPolicyPeer(form, 'source', sourceKind, source);
  await chooseNetworkPolicyPeer(form, 'destination', destinationKind, destination);
  if (!ports) {
    await form.getByTestId('network-policy-ports-all').click();
    return;
  }
  await form.getByTestId('network-policy-ports-some').click();
  await form.getByTestId('network-policy-ports').fill(ports);
}

// createNetworkPolicy returns the new policy's id, identified by diffing the
// row ids rather than by matching peer labels: several cases keep policies
// with the same source or destination alive at once, and a label filter would
// silently return the wrong row. With expectError it asserts the rejection
// instead and leaves no policy behind.
export async function createNetworkPolicy(page, {
  sourceKind = 'space',
  source,
  destinationKind = 'space',
  destination,
  ports = '',
  expectError,
} = {}) {
  await page.getByTestId('nav-policies').click();
  const before = await networkPolicyRowIds(page);
  await page.getByTestId('network-policy-add').click();
  const form = page.getByTestId('network-policy-editor');
  await expect(form).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await fillNetworkPolicyForm(form, {sourceKind, source, destinationKind, destination, ports});
  await form.getByTestId('network-policy-save').click();

  if (expectError) {
    await expect(form.getByTestId('network-policy-error')).toContainText(expectError, {timeout: LONG_UI_TIMEOUT});
    await form.getByTestId('network-policy-cancel').click();
    await expect(form).toBeHidden({timeout: LONG_UI_TIMEOUT});
    expect(await networkPolicyRowIds(page), 'rejected policy must not be stored').toEqual(before);
    return null;
  }

  await expect(form).toBeHidden({timeout: LONG_UI_TIMEOUT});
  let created = null;
  await expect.poll(async () => {
    created = (await networkPolicyRowIds(page)).find(id => !before.includes(id)) ?? null;
    return created;
  }, {message: `expected a new network policy row for ${source} → ${destination}`, timeout: LONG_UI_TIMEOUT})
    .not.toBeNull();
  return created;
}

export async function updateNetworkPolicy(page, {
  id,
  sourceKind = 'space',
  source,
  destinationKind = 'space',
  destination,
  ports = '',
  expectError,
} = {}) {
  await page.getByTestId('nav-policies').click();
  await page.getByLabel(`Edit policy ${id}`, {exact: true}).click();
  const form = page.getByTestId('network-policy-editor');
  await expect(form).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await fillNetworkPolicyForm(form, {sourceKind, source, destinationKind, destination, ports});
  await form.getByTestId('network-policy-save').click();

  if (expectError) {
    await expect(form.getByTestId('network-policy-error')).toContainText(expectError, {timeout: LONG_UI_TIMEOUT});
    await form.getByTestId('network-policy-cancel').click();
    await expect(form).toBeHidden({timeout: LONG_UI_TIMEOUT});
    return;
  }

  await expect(form).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByTestId(`network-policy-row-${id}`)).toContainText(ports || 'all ports', {timeout: LONG_UI_TIMEOUT});
}

export async function deleteNetworkPolicy(page, policyId) {
  await page.getByTestId('nav-policies').click();
  await page.getByLabel(`Delete policy ${policyId}`, {exact: true}).click();
  await page.getByTestId('network-policy-delete-confirm').click();
  await expect(page.getByTestId(`network-policy-row-${policyId}`)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
}

export async function expectNetworkPolicyCount(page, count) {
  await page.getByTestId('nav-policies').click();
  await expect.poll(async () => (await networkPolicyRowIds(page)).length,
    {message: `expected ${count} visible network policies`, timeout: LONG_UI_TIMEOUT}).toBe(count);
}

// expectDeploymentNetworkPolicies asserts the deployment inspector's derived
// read-only view. `present` entries are `<source label> → <destination label>`
// strings as the summary renders them.
export async function expectDeploymentNetworkPolicies(page, {name, machine, present = [], absent = []} = {}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const summary = inspector.getByTestId('deployment-network-policies');
  await expect(summary).toBeVisible({timeout: LONG_UI_TIMEOUT});
  for (const entry of present) {
    await expect(summary.getByText(entry, {exact: false})).toBeVisible({timeout: LONG_UI_TIMEOUT});
  }
  for (const entry of absent) {
    await expect(summary.getByText(entry, {exact: false})).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
  }
  await inspector.getByLabel('Close inspector').click();
  await expect(inspector).toBeHidden();
}

// expectNetworkPolicyResolved asserts a policy row names live peers: no peer
// is dangling, and the row carries every entry of text.
export async function expectNetworkPolicyResolved(page, policyId, {text = []} = {}) {
  await page.getByTestId('nav-policies').click();
  const row = page.getByTestId(`network-policy-row-${policyId}`);
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  for (const entry of text) {
    await expect(row).toContainText(entry, {timeout: LONG_UI_TIMEOUT});
  }
  await expect(row.getByText('dangling', {exact: true})).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
}

// Opens the move dialog of a deployment from its inspector and picks the
// destination space. Returns the id the deployment has before the move.
async function openDeploymentMove(page, {name, machine, space}) {
  await byTestId(page, 'nav-status', page.getByText('Deployments')).click();
  await showStoppedDeployments(page);
  const row = deploymentRow(page, {name, machine});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('td').first().click();
  const inspector = page.getByTestId('deployment-inspector');
  await expect(inspector).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const oldId = Number(await inspector.getAttribute('data-deployment-id'));
  expect(oldId, `expected the inspector of ${name} to carry its id`).toBeGreaterThan(0);
  await inspector.getByTestId('deployment-move').click();
  const overlay = spaceMoveOverlay(page);
  await expect(overlay).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await expect(overlay).toHaveAttribute('data-state', 'choose');
  await expect(overlay.getByTestId('space-move-confirm')).toBeDisabled();
  await overlay.getByTestId('space-move-destination').selectOption({label: space});
  const spaceId = Number(await overlay.getByTestId('space-move-destination').inputValue());
  return {oldId, spaceId};
}

// moveDeploymentToSpace moves a stopped deployment through the Move dialog of
// its inspector. The move deletes the deployment and creates a clone in the
// destination space under a new id; the clone starts stopped, at version 1,
// and holds the volume. referrers and referrerPolicies are what the dialog
// must list as rewritten. Returns {oldId, newId, spaceId}.
export async function moveDeploymentToSpace(page, {name, machine, space, referrers, referrerPolicies = []} = {}) {
  let moved = null;
  await step(`open move dialog ${name}`, async () => {
    moved = await openDeploymentMove(page, {name, machine, space});
    await expectSpaceMovePreview(page, {referrers, referrerPolicies});
  });

  await step(`submit space move ${name}`, () => confirmSpaceMove(page));

  await step(`the inspector follows ${name} to the clone`, async () => {
    const inspector = page.getByTestId('deployment-inspector');
    await expect(inspector).toBeVisible({timeout: LONG_UI_TIMEOUT});
    await expect(inspector).toHaveAttribute('data-space-id', String(moved.spaceId), {timeout: LONG_UI_TIMEOUT});
    moved.newId = Number(await inspector.getAttribute('data-deployment-id'));
    expect(moved.newId, 'the clone has a new id').not.toBe(moved.oldId);
    await expect(page.locator(`[data-testid="deployment-row-${name}"][data-deployment-id="${moved.oldId}"]`)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
    await expect(page.locator(`[data-testid="deployment-row-${name}"][data-deployment-id="${moved.newId}"]`)).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
    await inspector.getByLabel('Close inspector').click();
    await expect(inspector).toBeHidden();
  });
  return moved;
}

// expectDeploymentMoveRefused opens the move dialog of a deployment and
// asserts the preview refuses the move with every code in codes.
export async function expectDeploymentMoveRefused(page, {name, machine, space, codes = [], entities = []} = {}) {
  await openDeploymentMove(page, {name, machine, space});
  await expectSpaceMoveRefused(page, {codes, entities});
  const inspector = page.getByTestId('deployment-inspector');
  await inspector.getByLabel('Close inspector').click();
  await expect(inspector).toBeHidden();
}

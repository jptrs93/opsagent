import {accessEditor, chooseTemplate, startRule} from '../helpers/access.js';
import {execFileSync} from 'node:child_process';
import {expect, test} from '@playwright/test';
import {
  ACCESS_DENIED,
  createNixDockerDeployment,
  deleteDeployment,
  deploymentOutputMatches,
  deploymentRestartCount,
  expectDeploymentOutput,
  expectDeploymentOutputDistinctMatches,
  expectDeploymentRunning,
  expectDeploymentStopRefused,
  NETWORKING_VIRTUAL,
  REFUSED_BY_A_LAW,
  stopDeployment,
} from '../helpers/ui.js';

const LONG_UI_TIMEOUT = 15_000;
const ACCOUNT = 'e2e-runner';
const RENAMED_ACCOUNT = 'e2e-session-runner';
const CLUSTER_ACCOUNT = 'e2e-cluster-runner';
export const clusterAccountOption = CLUSTER_ACCOUNT + ' (cluster)';
const DEPLOYMENT = 'sessionclient';
const MADE_VALUE = 'e2e-made-by-account';
const PRIMARY_DEPLOYMENT = 'sessionclient-primary';
const PRIMARY_MADE_VALUE = 'e2e-made-on-primary';
const RESTRICTED_DEPLOYMENT = 'sessionclient-restricted';
const RESTRICTED_ACCOUNT = 'restricted-runner';
const RESTRICTED_USER = 'E2E Restricted';
const RESTRICTED_SPACE = 'e2e-restricted';
const RENEW_SECONDS = 75;
const RENEWAL_TIMEOUT = 240_000;
const GRANTED = /sessionclient session result=granted n=(\d+)/g;
const TOKEN = /sessionclient session token=(s_\d+\.[0-9a-f]+) n=(\d+)/g;
const CLIENTS = [
  {name: DEPLOYMENT, machine: 'worker-1'},
  {name: PRIMARY_DEPLOYMENT, machine: 'primary'},
];

function requiredEnv(name) {
  const value = process.env[name]?.trim();
  if (!value) throw new Error(`${name} is required`);
  return value;
}

// clientEnv is the environment of the test workload. A container of the
// harness resolves no name of the Web UI listener, so the workload is given
// the address to dial and the CA. It asks for another session every
// RENEW_SECONDS, which stays inside the rate a node allows an instance.
function clientEnv(name) {
  return {
    SESSION_VALUE_NAME: name,
    SESSION_API_ORIGIN: requiredEnv('OPD_BASE_URL'),
    SESSION_API_ADDR: `${requiredEnv('OPD_PRIMARY_ADDRESS')}:443`,
    SESSION_API_CA_B64: requiredEnv('OPD_TLS_INGRESS_CA_B64'),
    SESSION_RENEW_SECONDS: String(RENEW_SECONDS),
    SESSION_PRINT_TOKEN: 'true',
  };
}

async function latestSession(page, name) {
  const granted = await deploymentOutputMatches(page, name, GRANTED);
  return Math.max(0, ...granted.map(([n]) => Number(n)));
}

async function expectValueListed(page, name) {
  await page.getByTestId('nav-secrets').click();
  await expect(page.getByRole('row').filter({hasText: name})).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

async function denyAccountAccess(page) {
  await page.getByTestId('nav-users').click();
  await page.getByTestId('users-tab-users').click();
  await page.getByRole('button', {name: `Grant access to ${RESTRICTED_USER}`, exact: true}).click();
  const overlay = accessEditor(page);
  await overlay.getByLabel('Name', {exact: true}).fill('deny_runner');
  await overlay.getByLabel('Scope').selectOption({label: RESTRICTED_SPACE});
  const rule = await startRule(page, overlay, 'service_account.run_as');
  await rule.getByRole('checkbox', {name: 'view', exact: true}).check();
  await rule.getByRole('combobox').last().selectOption({label: 'Deny'});
  await overlay.getByRole('button', {name: 'Create grant', exact: true}).click();
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function openAccounts(page) {
  await page.getByTestId('nav-users').click();
  await page.getByTestId('users-tab-accounts').click();
  await expect(page.getByTestId('service-accounts-panel')).toBeVisible();
}

async function saveAccountName(page, name, prefix = 'service-account') {
  const editor = page.getByTestId('service-account-editor');
  await expect(editor).toBeVisible();
  await editor.getByTestId('service-account-name').fill(name);
  await editor.getByTestId('service-account-save').click();
  await expect(editor).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByTestId(`${prefix}-row-${name}`)).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

async function checkClusterAccount(page) {
  await openAccounts(page);
  await page.getByTestId('service-account-add').click();
  await page.getByTestId('service-account-space').selectOption({label: 'Cluster'});
  await saveAccountName(page, RENAMED_ACCOUNT, 'cluster-service-account');
  await page.getByTestId(`cluster-service-account-edit-${RENAMED_ACCOUNT}`).click();
  await expect(page.getByTestId('service-account-space')).toBeDisabled();
  await saveAccountName(page, CLUSTER_ACCOUNT, 'cluster-service-account');
  const row = page.getByTestId(`cluster-service-account-row-${CLUSTER_ACCOUNT}`);
  const id = (await row.innerText()).match(/id (\d+)/)[1];
  for (const [scope, name, permission] of [
    ['Cluster', 'runner_identity', 'cluster_service_account.view'],
    ['global', 'runner_value', 'plain_value.write'],
  ]) {
    await row.getByRole('button', {name: 'Grant', exact: true}).click();
    const editor = accessEditor(page);
    await editor.getByLabel('Scope').selectOption({label: scope});
    await expect(editor.getByRole('listbox').locator('option:checked')).toHaveText(CLUSTER_ACCOUNT);
    await editor.getByLabel('Name', {exact: true}).fill(name);
    const rule = await startRule(page, editor, permission);
    if (scope === 'Cluster') await rule.getByLabel('Target IDs').fill(id);
    await editor.getByRole('button', {name: 'Create grant'}).click();
    await expect(editor).toBeHidden();
    await expect(row).toContainText(name);
  }
  await expect(page.getByTestId(`service-account-grants-${RENAMED_ACCOUNT}`)).toHaveText('no grants');
  await page.getByRole('button', {name: 'Explain access for ' + CLUSTER_ACCOUNT}).click();
  const detail = accessEditor(page, 'Access details');
  await expect(detail).toContainText('cluster service account · view · IDs ' + id);
  await expect(detail).toContainText('plain value · write');
  await detail.getByRole('button', {name: 'Close', exact: true}).click();
}

export async function removeClusterAccount(page) {
  await openAccounts(page);
  await page.getByTestId('users-tab-grants').click();
  for (const name of ['runner_identity', 'runner_value']) {
    const grant = page.locator('[data-testid^="grant-row-"]').filter({hasText: name});
    await expect(grant).toContainText('cluster service account ' + CLUSTER_ACCOUNT);
    await grant.getByRole('button', {name: 'Delete ' + name, exact: true}).click();
    await page.getByRole('button', {name: 'Delete', exact: true}).click();
    await expect(grant).toHaveCount(0);
  }
  await openAccounts(page);
  await page.getByTestId(`cluster-service-account-delete-${CLUSTER_ACCOUNT}`).click();
  await page.getByTestId('service-account-delete-confirm').click();
  await expect(page.getByTestId(`cluster-service-account-row-${CLUSTER_ACCOUNT}`)).toHaveCount(0);
  await expect(page.getByTestId(`service-account-row-${RENAMED_ACCOUNT}`)).toBeVisible();
}

async function checkAccessEditor(page) {
  await page.getByTestId('users-tab-templates').click();
  await page.getByTestId('new-template-button').click();
  const template = accessEditor(page, 'New grant template');
  await template.getByLabel('Name', {exact: true}).fill('runner_reader');
  await template.getByLabel('Scope').selectOption({label: 'global'});
  await startRule(page, template, 'secret.view');
  await template.getByRole('button', {name: 'Create template'}).click();
  await expect(template).toBeHidden();
  const templateRow = page.locator('[data-testid^="template-row-"]').filter({hasText: 'runner_reader'});
  await expect(templateRow).toContainText('global');

  await openAccounts(page);
  await page.getByTestId(`service-account-grant-${RENAMED_ACCOUNT}`).click();
  const editor = accessEditor(page);
  await expect(editor.getByRole('listbox').locator('option:checked')).toHaveText(RENAMED_ACCOUNT);
  await chooseTemplate(page, 'runner_reader');
  await editor.getByLabel('Name', {exact: true}).fill('runner_read');
  await editor.getByRole('button', {name: 'Create grant'}).click();
  await expect(page.getByTestId(`service-account-grants-${RENAMED_ACCOUNT}`)).toHaveText('runner_read');
  await page.getByRole('button', {name: 'Explain access for ' + RENAMED_ACCOUNT}).click();
  const detail = accessEditor(page, 'Access details');
  await expect(detail).toContainText(/secret\s*·\s*view/);
  await detail.getByRole('button', {name: 'Close', exact: true}).click();
  await page.getByTestId('users-tab-templates').click();
  await expect(templateRow).toContainText(RENAMED_ACCOUNT);

  await page.getByTestId('users-tab-grants').click();
  const grant = page.locator('[data-testid^="grant-row-"]').filter({hasText: 'runner_read'});
  await grant.getByRole('button', {name: 'Disable runner_read'}).click();
  await expect(grant.getByRole('button', {name: 'Enable runner_read'})).toBeVisible();
  await grant.getByRole('button', {name: 'Edit runner_read'}).click();
  const edit = accessEditor(page, 'Edit grant');
  await edit.getByLabel('Name', {exact: true}).fill('runner_read_renamed');
  await edit.getByRole('button', {name: 'Save', exact: true}).click();
  await grant.getByRole('button', {name: 'Delete runner_read_renamed'}).click();
  await page.getByRole('button', {name: 'Delete', exact: true}).click();
  await expect(grant).toHaveCount(0);
  await page.getByTestId('users-tab-templates').click();
  await templateRow.getByRole('button', {name: 'Delete grant template runner_reader'}).click();
  await page.getByRole('button', {name: 'Delete', exact: true}).click();
  await expect(templateRow).toHaveCount(0);
}

export const serviceAccountCases = [
  {
    id: 'service-account-created',
    title: 'create and rename a service account',
    description: 'A cluster admin creates a service account on the Service accounts tab of Users & access and renames it. A second account with the same name is refused in the editor.',
    requires: ['passkey-login'],
    async run(ctx) {
      const page = ctx.page;
      await openAccounts(page);
      await page.getByTestId('service-account-add').click();
      await page.getByTestId('service-account-space').selectOption({label: 'global'});
      await saveAccountName(page, ACCOUNT);
      await expect(page.getByTestId(`service-account-deployments-${ACCOUNT}`)).toHaveText('no deployments');
      await expect(page.getByTestId(`service-account-grants-${ACCOUNT}`)).toHaveText('no grants');

      await page.getByTestId(`service-account-edit-${ACCOUNT}`).click();
      await saveAccountName(page, RENAMED_ACCOUNT);
      await expect(page.getByTestId(`service-account-row-${ACCOUNT}`)).toHaveCount(0);

      await page.getByTestId('service-account-add').click();
      const editor = page.getByTestId('service-account-editor');
      await editor.getByTestId('service-account-space').selectOption({label: 'global'});
      await editor.getByTestId('service-account-name').fill(RENAMED_ACCOUNT);
      await expect(editor.getByTestId('service-account-problem')).toHaveText('Another service account has this name.');
      await expect(editor.getByTestId('service-account-save')).toBeDisabled();
      await editor.getByTestId('service-account-cancel').click();
      await expect(editor).toBeHidden();
      await test.step('create a scoped template, grant it to the account, inspect, edit and revoke it', () => checkAccessEditor(page));
      await test.step('give a cluster account cluster and space grants independently', () => checkClusterAccount(page));
    },
  },
  {
    id: 'service-account-session-refused-without-grant',
    title: 'run a deployment as the service account with no grant',
    description: 'Creates a deployment on worker-1 that runs as the service account. Its container asks the session socket of its instance for a session, which the node states to the primary, and resumes the session over the WebSocket tunnel. The account has no grant, so the cluster refuses its attempt to create a plain value.',
    requires: ['service-account-created', 'worker-enrolled'],
    async run(ctx) {
      const page = ctx.page;
      await createNixDockerDeployment(page, {
        name: DEPLOYMENT,
        machine: 'worker-1',
        flake: 'testing-vms-rust/testdata/session-image/flake.nix',
        networkingMode: NETWORKING_VIRTUAL,
        serviceAccount: RENAMED_ACCOUNT,
        env: clientEnv(MADE_VALUE),
        verifyLogs: false,
      });
      await expectDeploymentRunning(page, {name: DEPLOYMENT, machine: 'worker-1'});
      await expectDeploymentOutput(page, DEPLOYMENT, [
        'sessionclient session result=granted n=1 origin=https://',
        `sessionclient write result=refused class=access value=${MADE_VALUE}`,
      ]);

      await test.step('the account lists the deployment and cannot be deleted', async () => {
        await openAccounts(page);
        await expect(page.getByTestId(`service-account-deployments-${RENAMED_ACCOUNT}`)).toHaveText(DEPLOYMENT, {timeout: LONG_UI_TIMEOUT});
        await page.getByTestId(`service-account-delete-${RENAMED_ACCOUNT}`).click();
        const dialog = page.getByTestId('service-account-delete-dialog');
        await dialog.getByTestId('service-account-delete-confirm').click();
        await expect(dialog.getByTestId('service-account-delete-error')).toHaveText(REFUSED_BY_A_LAW, {timeout: LONG_UI_TIMEOUT});
        await dialog.getByRole('button', {name: 'Cancel'}).click();
        await expect(page.getByTestId(`service-account-row-${RENAMED_ACCOUNT}`)).toBeVisible();
      });
    },
  },
  {
    id: 'service-account-writes-with-grant',
    title: 'grant the service account access and see its write',
    description: 'An administrator grants plain_value.write in the owning space. The running container uses its existing session to create a plain value visible in the vault.',
    requires: ['service-account-session-refused-without-grant'],
    async run(ctx) {
      const page = ctx.page;
      await openAccounts(page);
      await page.getByTestId(`service-account-grant-${RENAMED_ACCOUNT}`).click();
      const overlay = accessEditor(page);
      await expect(overlay.getByRole('listbox').locator('option:checked')).toHaveText(RENAMED_ACCOUNT);
      await overlay.getByLabel('Name', {exact: true}).fill('e2e_runner_write');
      await expect(overlay.getByLabel('Scope').locator('option:checked')).toHaveText('global');
      await expect(overlay.getByLabel('Scope')).toBeDisabled();
      await startRule(page, overlay, 'plain_value.write');
      await overlay.getByRole('button', {name: 'Create grant', exact: true}).click();
      await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
      await expect(page.getByTestId(`service-account-grants-${RENAMED_ACCOUNT}`)).toHaveText('e2e_runner_write', {timeout: LONG_UI_TIMEOUT});

      await test.step('the grant names the service account on the Grants tab', async () => {
        await page.getByTestId('users-tab-grants').click();
        const row = page.locator('[data-testid^="grant-row-"]').filter({hasText: 'e2e_runner_write'});
        await expect(row).toContainText(`service account ${RENAMED_ACCOUNT}`, {timeout: LONG_UI_TIMEOUT});
      });

      await expectDeploymentOutput(page, DEPLOYMENT, [`sessionclient write result=made value=${MADE_VALUE}`]);
      await expectValueListed(page, MADE_VALUE);
    },
  },
  {
    id: 'service-account-session-on-primary-node',
    title: 'run a deployment as a cluster service account on the node of the primary',
    description: 'The local worker on the primary issues an instance session for a cluster account. The container uses its global space grant to create a plain value.',
    requires: ['service-account-writes-with-grant'],
    async run(ctx) {
      const page = ctx.page;
      await createNixDockerDeployment(page, {
        name: PRIMARY_DEPLOYMENT,
        machine: 'primary',
        flake: 'testing-vms-rust/testdata/session-image/flake.nix',
        networkingMode: NETWORKING_VIRTUAL,
        serviceAccount: clusterAccountOption,
        env: clientEnv(PRIMARY_MADE_VALUE),
        verifyLogs: false,
      });
      await expectDeploymentRunning(page, {name: PRIMARY_DEPLOYMENT, machine: 'primary'});
      await expectDeploymentOutput(page, PRIMARY_DEPLOYMENT, [
        'sessionclient session result=granted n=1 origin=https://',
        `sessionclient write result=made value=${PRIMARY_MADE_VALUE}`,
      ]);
      await expectValueListed(page, PRIMARY_MADE_VALUE);
    },
  },
  {
    id: 'service-account-session-renewed',
    title: 'a container asks for another session and writes with it',
    description: `The workload asks its session socket for another session every ${RENEW_SECONDS} seconds. The case waits for the second session of the container on worker-1 and for a write that states it: the key already exists so the new write reaches the uniqueness check and is refused.`,
    requires: ['service-account-session-on-primary-node'],
    async run(ctx) {
      const page = ctx.page;
      await expectDeploymentOutputDistinctMatches(page, DEPLOYMENT, GRANTED, 2);
      await expectDeploymentOutputDistinctMatches(page, DEPLOYMENT,
        new RegExp(`sessionclient write result=refused class=laws value=${MADE_VALUE} n=([2-9]|\\d\\d+)`, 'g'), 1);
      ctx.sessionClientRestarts = new Map();
      for (const client of CLIENTS) {
        ctx.sessionClientRestarts.set(client.name, await deploymentRestartCount(page, client));
      }
    },
  },
];

// The restricted user holds the local administrator template. A matching
// denial temporarily removes its service account permissions.
export const serviceAccountAccessCases = [
  {
    id: 'service-account-run-as-required',
    title: 'a space admin needs run_as to change a deployment that runs as a service account',
    description: 'The operator creates an account in the restricted space and denies its administrator view and run_as. Stopping the deployment is refused until the denial is removed.',
    requires: ['access-restricted-space-visible', 'service-account-writes-with-grant'],
    async run(ctx) {
      const admin = ctx.page;
      if (!ctx.restricted?.page) throw new Error('restricted user session is not open');
      const page = ctx.restricted.page;
      const target = {name: RESTRICTED_DEPLOYMENT, machine: 'worker-1'};

      await test.step('the cluster admin runs a deployment as the account in the space', async () => {
        await openAccounts(admin);
        await admin.getByTestId('service-account-add').click();
        await admin.getByTestId('service-account-space').selectOption({label: RESTRICTED_SPACE});
        await saveAccountName(admin, RESTRICTED_ACCOUNT);
        await denyAccountAccess(admin);
        await createNixDockerDeployment(admin, {
          ...target,
          space: RESTRICTED_SPACE,
          flake: 'testing-vms-rust/testdata/session-image/flake.nix',
          networkingMode: NETWORKING_VIRTUAL,
          serviceAccount: RESTRICTED_ACCOUNT,
          env: clientEnv(MADE_VALUE),
          verifyLogs: false,
        });
        await expectDeploymentRunning(admin, target);
      });

      await test.step('the space admin sees no service account and is refused a stop', async () => {
        await openAccounts(page);
        await expect(page.getByTestId('service-account-empty')).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await expectDeploymentStopRefused(page, {
          ...target,
          expectError: ACCESS_DENIED,
          inspect: async dialog => {
            await expect(dialog.getByTestId('deployment-service-account-select').locator('option:checked'))
              .toHaveText(/^service account \d+$/);
          },
        });
        await expectDeploymentRunning(admin, target);
      });

      await test.step('the operator removes the local denial', async () => {
        await admin.getByTestId('nav-users').click();
        await admin.getByTestId('users-tab-grants').click();
        await admin.getByRole('button', {name: 'Delete deny_runner', exact: true}).click();
        await admin.getByRole('button', {name: 'Delete', exact: true}).click();
      });

      await test.step('the space admin sees the account, and stops and deletes the deployment', async () => {
        await openAccounts(page);
        await expect(page.getByTestId(`service-account-row-${RESTRICTED_ACCOUNT}`)).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await stopDeployment(page, target);
        await deleteDeployment(page, target);
      });
    },
  },
];

// The cases that follow the upgrade of the agents.
export const serviceAccountAfterUpgradeCases = [
  {
    id: 'service-account-session-after-agent-upgrade',
    title: 'a running container obtains a session from the upgraded agent',
    description: 'The worker upgrade replaces the service that owns the socket on worker-1. Both that container and the one on the unchanged primary must obtain another session without restarting.',
    requires: ['opendeploy-agents-upgraded', 'service-account-session-renewed', 'service-account-session-on-primary-node'],
    async run(ctx) {
      const page = ctx.page;
      for (const client of CLIENTS) {
        await test.step(`${client.name} on ${client.machine}`, async () => {
          await expectDeploymentRunning(page, client);
          expect(await deploymentRestartCount(page, client), 'the container was not restarted')
            .toBe(ctx.sessionClientRestarts.get(client.name));
          const before = await latestSession(page, client.name);
          expect(before, 'the container holds a session').toBeGreaterThan(0);
          await expect.poll(() => latestSession(page, client.name), {
            message: `expected ${client.name} to obtain a session after session ${before}`,
            timeout: RENEWAL_TIMEOUT,
            intervals: [10_000],
          }).toBeGreaterThan(before);
        });
      }
    },
  },
  {
    id: 'service-account-session-ends-with-its-instance',
    title: 'the session of an instance ends when the instance stops',
    description: 'Reads the token of the last session of the container on worker-1 from its output, which the test workload prints. From outside the container the token reads the state of the cluster, and is refused a personal account read. Once the deployment is stopped the same token is no session.',
    requires: ['service-account-session-after-agent-upgrade'],
    async run(ctx) {
      const page = ctx.page;
      const tokens = await deploymentOutputMatches(page, DEPLOYMENT, TOKEN);
      expect(tokens.length, 'the workload printed a token').toBeGreaterThan(0);
      const [token] = tokens.reduce((last, next) => Number(next[1]) > Number(last[1]) ? next : last);
      // The probe takes the credential on stdin so a failure cannot print it
      // with the command line. It checks the authenticated viewer and account
      // read before reporting an active instance.
      const status = () => execFileSync('sessionclient', ['check'], {
        env: {
          PATH: process.env.PATH,
          SESSION_API_ORIGIN: requiredEnv('OPD_BASE_URL'),
          SESSION_API_CA_B64: requiredEnv('OPD_TLS_INGRESS_CA_B64'),
        },
        input: token,
        encoding: 'utf8',
        timeout: 25_000,
      }).trim();
      expect(status()).toBe('active');
      await stopDeployment(page, {name: DEPLOYMENT, machine: 'worker-1'});
      await expect.poll(status, {
        message: 'expected the worker session to end after finalization',
        timeout: LONG_UI_TIMEOUT,
      }).toBe('denied');
    },
  },
];

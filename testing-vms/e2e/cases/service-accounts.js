import {expect, request, test} from '@playwright/test';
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
  stopDeployment,
} from '../helpers/ui.js';

const LONG_UI_TIMEOUT = 15_000;
const ACCOUNT = 'e2e-runner';
const RENAMED_ACCOUNT = 'e2e-session-runner';
const DEPLOYMENT = 'sessionclient';
const MADE_SPACE = 'e2e-made-by-account';
const PRIMARY_DEPLOYMENT = 'sessionclient-primary';
const PRIMARY_MADE_SPACE = 'e2e-made-on-primary';
const RESTRICTED_DEPLOYMENT = 'sessionclient-restricted';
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
function clientEnv(space) {
  return {
    SESSION_SPACE_NAME: space,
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

async function expectSpaceListed(page, name) {
  await page.getByTestId('nav-spaces').click();
  const row = page.locator('[data-testid^="space-row-"]')
    .filter({has: page.getByLabel(`Space name ${name}`, {exact: true})});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

async function accountId(page, name) {
  await openAccounts(page);
  const text = await page.getByTestId(`service-account-row-${name}`).textContent();
  const id = Number(/id (\d+)/.exec(text || '')?.[1]);
  expect(id, `the row of ${name} states its id`).toBeGreaterThan(0);
  return id;
}

// grantRunAs gives a user one rule from its row on the Users tab: run_as and
// view on the one service account.
async function grantRunAs(page, userName, account) {
  await page.getByTestId('nav-users').click();
  await page.getByTestId('users-tab-users').click();
  const row = page.locator('[data-testid^="user-row-"]').filter({hasText: userName});
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.getByRole('button', {name: `Grant access to ${userName}`, exact: true}).click();
  const overlay = page.locator('.fixed.inset-0.z-50').filter({hasText: `Grant access to ${userName}`});
  await expect(overlay).toBeVisible();
  await overlay.getByPlaceholder('optional_name').fill('e2e_run_as_runner');
  await overlay.getByRole('button', {name: 'Direct rule', exact: true}).click();
  // A position menu stays open over a backdrop until a click outside it.
  const closeMenu = () => page.locator('.fixed.inset-0.z-\\[55\\]').click({position: {x: 4, y: 4}});
  await overlay.getByRole('button', {name: 'Entity types', exact: true}).click();
  await page.getByRole('button', {name: 'service_account', exact: true}).click();
  await closeMenu();
  await overlay.getByRole('button', {name: 'Entity refs', exact: true}).click();
  await page.getByPlaceholder('deployment#4, deployment#7').fill(`service_account#${account}`);
  await closeMenu();
  await overlay.getByRole('button', {name: 'Permissions', exact: true}).click();
  await page.getByRole('button', {name: 'run_as', exact: true}).click();
  await page.getByRole('button', {name: 'view', exact: true}).click();
  await closeMenu();
  await expect(overlay).toContainText(`service_account#${account}`);
  await overlay.getByRole('button', {name: 'Grant', exact: true}).click();
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
}

async function openAccounts(page) {
  await page.getByTestId('nav-users').click();
  await page.getByTestId('users-tab-accounts').click();
  await expect(page.getByTestId('service-accounts-panel')).toBeVisible();
}

async function saveAccountName(page, name) {
  const editor = page.getByTestId('service-account-editor');
  await expect(editor).toBeVisible();
  await editor.getByTestId('service-account-name').fill(name);
  await editor.getByTestId('service-account-save').click();
  await expect(editor).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(page.getByTestId(`service-account-row-${name}`)).toBeVisible({timeout: LONG_UI_TIMEOUT});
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
      await saveAccountName(page, ACCOUNT);
      await expect(page.getByTestId(`service-account-deployments-${ACCOUNT}`)).toHaveText('no deployments');
      await expect(page.getByTestId(`service-account-grants-${ACCOUNT}`)).toHaveText('no grants');

      await page.getByTestId(`service-account-edit-${ACCOUNT}`).click();
      await saveAccountName(page, RENAMED_ACCOUNT);
      await expect(page.getByTestId(`service-account-row-${ACCOUNT}`)).toHaveCount(0);

      await page.getByTestId('service-account-add').click();
      const editor = page.getByTestId('service-account-editor');
      await editor.getByTestId('service-account-name').fill(RENAMED_ACCOUNT);
      await expect(editor.getByTestId('service-account-problem')).toHaveText('Another service account has this name.');
      await expect(editor.getByTestId('service-account-save')).toBeDisabled();
      await editor.getByTestId('service-account-cancel').click();
      await expect(editor).toBeHidden();
    },
  },
  {
    id: 'service-account-session-refused-without-grant',
    title: 'run a deployment as the service account with no grant',
    description: 'Creates a deployment on worker-1 that runs as the service account. Its container asks the session socket of its instance for a session, which the node states to the primary, and calls POST /v1/write on the Web UI listener with the token. The account has no grant, so the create of a space is refused for access.',
    requires: ['service-account-created', 'worker-enrolled'],
    async run(ctx) {
      const page = ctx.page;
      await createNixDockerDeployment(page, {
        name: DEPLOYMENT,
        machine: 'worker-1',
        flake: 'testexamples/sessionclient/flake.nix',
        networkingMode: NETWORKING_VIRTUAL,
        serviceAccount: RENAMED_ACCOUNT,
        env: clientEnv(MADE_SPACE),
        verifyLogs: false,
      });
      await expectDeploymentRunning(page, {name: DEPLOYMENT, machine: 'worker-1'});
      await expectDeploymentOutput(page, DEPLOYMENT, [
        'sessionclient session result=granted n=1 origin=https://',
        `sessionclient write result=refused class=access space=${MADE_SPACE}`,
      ]);

      await test.step('the account lists the deployment and cannot be deleted', async () => {
        await openAccounts(page);
        await expect(page.getByTestId(`service-account-deployments-${RENAMED_ACCOUNT}`)).toHaveText(DEPLOYMENT, {timeout: LONG_UI_TIMEOUT});
        await page.getByTestId(`service-account-delete-${RENAMED_ACCOUNT}`).click();
        const dialog = page.getByTestId('service-account-delete-dialog');
        await dialog.getByTestId('service-account-delete-confirm').click();
        await expect(dialog.getByTestId('service-account-delete-error')).toHaveText(
          `Remove references to ${RENAMED_ACCOUNT} from deployments, grants and grant templates before deleting it.`, {timeout: LONG_UI_TIMEOUT});
        await dialog.getByRole('button', {name: 'Cancel'}).click();
        await expect(page.getByTestId(`service-account-row-${RENAMED_ACCOUNT}`)).toBeVisible();
      });
    },
  },
  {
    id: 'service-account-writes-with-grant',
    title: 'grant the service account access and see its write',
    description: 'A cluster admin gives the service account the cluster_admin grant template from its row. The running container, with the session it holds, then creates the space, which the Spaces page lists.',
    requires: ['service-account-session-refused-without-grant'],
    async run(ctx) {
      const page = ctx.page;
      await openAccounts(page);
      await page.getByTestId(`service-account-grant-${RENAMED_ACCOUNT}`).click();
      const overlay = page.locator('.fixed.inset-0.z-50').filter({hasText: `Grant access to service account ${RENAMED_ACCOUNT}`});
      await expect(overlay).toBeVisible();
      await expect(overlay.locator('[data-testid^="grant-account-"]').filter({hasText: RENAMED_ACCOUNT})).toBeVisible();
      await overlay.getByPlaceholder('optional_name').fill('e2e_runner_admin');
      await overlay.locator('select').selectOption({label: 'cluster_admin'});
      await overlay.getByRole('button', {name: 'Grant', exact: true}).click();
      await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
      await expect(page.getByTestId(`service-account-grants-${RENAMED_ACCOUNT}`)).toHaveText('e2e_runner_admin', {timeout: LONG_UI_TIMEOUT});

      await test.step('the grant names the service account on the Grants tab', async () => {
        await page.getByTestId('users-tab-grants').click();
        const row = page.locator('[data-testid^="grant-row-"]').filter({hasText: 'e2e_runner_admin'});
        await expect(row).toContainText(`service account ${RENAMED_ACCOUNT}`, {timeout: LONG_UI_TIMEOUT});
      });

      await expectDeploymentOutput(page, DEPLOYMENT, [`sessionclient write result=made space=${MADE_SPACE}`]);
      await expectSpaceListed(page, MADE_SPACE);
    },
  },
  {
    id: 'service-account-session-on-primary-node',
    title: 'run a deployment as the service account on the node of the primary',
    description: 'Creates a second deployment that runs as the service account, on the node of the primary. The core of that node, which runs in the process of the primary, serves the session socket of the instance, and the container creates a space of its own with the grant the account holds.',
    requires: ['service-account-writes-with-grant'],
    async run(ctx) {
      const page = ctx.page;
      await createNixDockerDeployment(page, {
        name: PRIMARY_DEPLOYMENT,
        machine: 'primary',
        flake: 'testexamples/sessionclient/flake.nix',
        networkingMode: NETWORKING_VIRTUAL,
        serviceAccount: RENAMED_ACCOUNT,
        env: clientEnv(PRIMARY_MADE_SPACE),
        verifyLogs: false,
      });
      await expectDeploymentRunning(page, {name: PRIMARY_DEPLOYMENT, machine: 'primary'});
      await expectDeploymentOutput(page, PRIMARY_DEPLOYMENT, [
        'sessionclient session result=granted n=1 origin=https://',
        `sessionclient write result=made space=${PRIMARY_MADE_SPACE}`,
      ]);
      await expectSpaceListed(page, PRIMARY_MADE_SPACE);
    },
  },
  {
    id: 'service-account-session-renewed',
    title: 'a container asks for another session and writes with it',
    description: `The workload asks its session socket for another session every ${RENEW_SECONDS} seconds. The case waits for the second session of the container on worker-1 and for a write that states it: the space exists by then, so the write is refused by the law of the name of a space, which a write reaches only with a session the primary takes and a grant that allows it.`,
    requires: ['service-account-session-on-primary-node'],
    async run(ctx) {
      const page = ctx.page;
      await expectDeploymentOutputDistinctMatches(page, DEPLOYMENT, GRANTED, 2);
      await expectDeploymentOutputDistinctMatches(page, DEPLOYMENT,
        new RegExp(`sessionclient write result=refused class=laws space=${MADE_SPACE} n=([2-9]|\\d\\d+)`, 'g'), 1);
      ctx.sessionClientRestarts = new Map();
      for (const client of CLIENTS) {
        ctx.sessionClientRestarts.set(client.name, await deploymentRestartCount(page, client));
      }
    },
  },
];

// The cases a second user takes part in. They run while the restricted
// session of the access cases is open: that user is the admin of one space
// and holds nothing on a service account.
export const serviceAccountAccessCases = [
  {
    id: 'service-account-run-as-required',
    title: 'a space admin needs run_as to change a deployment that runs as a service account',
    description: 'The cluster admin creates a deployment that runs as the service account in the space of the restricted user. That user, the admin of the space, sees no service account and is refused a stop of the deployment. The cluster admin grants it one rule, run_as and view on the one account. The user then sees the account, and stops and deletes the deployment.',
    requires: ['access-restricted-space-visible', 'service-account-writes-with-grant'],
    async run(ctx) {
      const admin = ctx.page;
      if (!ctx.restricted?.page) throw new Error('restricted user session is not open');
      const page = ctx.restricted.page;
      const target = {name: RESTRICTED_DEPLOYMENT, machine: 'worker-1'};

      await test.step('the cluster admin runs a deployment as the account in the space', async () => {
        await createNixDockerDeployment(admin, {
          ...target,
          space: RESTRICTED_SPACE,
          flake: 'testexamples/sessionclient/flake.nix',
          networkingMode: NETWORKING_VIRTUAL,
          serviceAccount: RENAMED_ACCOUNT,
          env: clientEnv(MADE_SPACE),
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

      await test.step('the cluster admin grants run_as on the account', async () => {
        await grantRunAs(admin, RESTRICTED_USER, await accountId(admin, RENAMED_ACCOUNT));
      });

      await test.step('the space admin sees the account, and stops and deletes the deployment', async () => {
        await openAccounts(page);
        await expect(page.getByTestId(`service-account-row-${RENAMED_ACCOUNT}`)).toBeVisible({timeout: LONG_UI_TIMEOUT});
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
    description: 'The upgrade of an agent restarts the core that holds the session socket of each instance. The containers that run as the service account, on worker-1 and on the node of the primary, were not restarted, and each obtains another session over the socket the upgraded core made again in the directory mounted into it.',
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
    description: 'Reads the token of the last session of the container on worker-1 from its output, which the test workload prints. From outside the container the token reads the state of the cluster, and is refused a route that takes no session of an instance. Once the deployment is stopped the same token is no session.',
    requires: ['service-account-session-after-agent-upgrade'],
    async run(ctx) {
      const page = ctx.page;
      const tokens = await deploymentOutputMatches(page, DEPLOYMENT, TOKEN);
      expect(tokens.length, 'the workload printed a token').toBeGreaterThan(0);
      const [token] = tokens.reduce((last, next) => Number(next[1]) > Number(last[1]) ? next : last);
      const api = await request.newContext({
        baseURL: requiredEnv('OPD_BASE_URL'),
        ignoreHTTPSErrors: process.env.OPD_IGNORE_HTTPS_ERRORS === 'true',
      });
      const status = async path => (await api.post(path, {
        headers: {Authorization: `Bearer ${token}`, 'Content-Type': 'application/x-protobuf'},
        data: Buffer.alloc(0),
      })).status();
      try {
        expect(await status('/v1/global/events'), 'the session reads the state').toBe(200);
        expect(await status('/v1/secrets/reveal'), 'a route that takes no session of an instance').toBe(403);
        await stopDeployment(page, {name: DEPLOYMENT, machine: 'worker-1'});
        await expect.poll(() => status('/v1/global/events'), {
          message: 'expected the token to be no session once its instance stopped',
          timeout: LONG_UI_TIMEOUT,
        }).toBe(401);
      } finally {
        await api.dispose();
      }
    },
  },
];

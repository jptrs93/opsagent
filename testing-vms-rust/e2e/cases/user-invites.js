import {credentialAttempts} from '../helpers/credentialRate.js';
import {accessEditor, chooseTemplate, startRule} from '../helpers/access.js';
import {observeTunnel} from '../helpers/tunnel.js';
import {expect, test} from '@playwright/test';
import {backupPhrase, signInWithPhrase} from '../helpers/ui.js';

const LONG_UI_TIMEOUT = 15_000;
const INVITEE = 'E2E Invitee';
const REJECTED = 'E2E Rejected';
const INVITE_LABEL = 'e2e invite';

function userRow(page, userName) {
  return page.locator('[data-testid^="user-row-"]').filter({hasText: userName});
}

function confirmDialog(page, titleText) {
  return page.locator('.fixed.inset-0.z-50').filter({hasText: titleText});
}

async function newContextPage(ctx) {
  const browser = ctx.page.context().browser();
  const context = await browser.newContext({
    baseURL: process.env.OPD_BASE_URL || 'http://localhost:8080',
    ignoreHTTPSErrors: process.env.OPD_IGNORE_HTTPS_ERRORS === 'true',
  });
  const page = await context.newPage();
  observeTunnel(page);
  page.setDefaultTimeout(5_000);
  page.setDefaultNavigationTimeout(10_000);
  return {context, page};
}

async function openUsers(page) {
  await page.getByTestId('nav-users').click();
  await page.getByTestId('users-tab-users').click();
}

async function openInvites(page) {
  await page.getByTestId('nav-users').click();
  await page.getByTestId('users-tab-invites').click();
  await expect(page.getByTestId('invites-tab-panel')).toBeVisible({timeout: LONG_UI_TIMEOUT});
}

// readLink takes the link the dialog that made it shows and closes the
// dialog.
async function readLink(overlay, segment) {
  const link = overlay.getByTestId('user-link');
  await expect(link).toBeVisible({timeout: LONG_UI_TIMEOUT});
  const url = (await link.textContent())?.trim() || '';
  expect(url).toContain(`/${segment}/`);
  await overlay.getByTestId('user-link-done').click();
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
  return url;
}

// A signed copy keeps the parent ID inside the proposal. The latest
// row on the Invites tab identifies the newly issued parent.
const linkIds = new Map();

async function noteLinkId(page, url, segment) {
  const link = new URL(url);
  expect(link.pathname).toBe(`/${segment}/signed`);
  expect(link.hash.length).toBeGreaterThan(50);
  const prefix = segment === 'invite' ? 'invite-status-' : 'recovery-status-';
  const known = new Set([...linkIds.entries()].filter(([held]) => held.includes(`/${segment}/`)).map(([, id]) => id));
  await openInvites(page);
  let newest = '';
  await expect.poll(async () => {
    const ids = await page.locator(`[data-testid^="${prefix}"]`)
      .evaluateAll((cells, p) => cells.map(cell => Number(cell.dataset.testid.slice(p.length))), prefix);
    newest = ids.length ? String(Math.max(...ids)) : '';
    return newest !== '' && !known.has(newest);
  }, {message: `expected the row of the new ${segment} link`, timeout: LONG_UI_TIMEOUT}).toBe(true);
  linkIds.set(url, newest);
}

function linkEntityId(url) {
  return linkIds.get(url);
}

async function createInvite(page, {maxUses, offer} = {}) {
  await openUsers(page);
  await page.getByTestId('invite-users-button').click();
  await page.getByTestId('link-choice-invite').click();
  const overlay = page.getByTestId('invite-overlay');
  await expect(overlay).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await overlay.getByTestId('invite-label-input').fill(INVITE_LABEL);
  if (maxUses) await overlay.getByTestId('invite-max-uses-input').fill(String(maxUses));
  if (offer) {
    await overlay.getByTestId('user-link-add-grant-open').click();
    const editor = accessEditor(page, 'Add privilege');
    await startRule(page, editor, offer);
    await editor.getByRole('button', {name: 'Add privilege', exact: true}).click();
    await expect(overlay).toContainText('Direct grant');
  }
  await overlay.getByTestId('invite-create').click();
  const url = await readLink(overlay, 'invite');
  await noteLinkId(page, url, 'invite');
  return url;
}

async function createRecoveryLink(page, userName) {
  await openUsers(page);
  const row = userRow(page, userName);
  await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await row.locator('[data-testid^="user-recover-"]').click();
  const overlay = page.getByTestId('recovery-overlay');
  await expect(overlay).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await overlay.getByTestId('recovery-create').click();
  const url = await readLink(overlay, 'recover');
  await noteLinkId(page, url, 'recover');
  return url;
}

// The invitee waits for approval in a signed-out browser.
async function acceptInvite(ctx, url, {name}) {
  const {context, page} = await newContextPage(ctx);
  await credentialAttempts(3);
  await page.goto(url);
  await expect(page.getByTestId('landing-invite-intro')).toBeVisible({timeout: LONG_UI_TIMEOUT});
  await page.getByTestId('landing-name-input').fill(name);
  await page.getByTestId('credential-phrase').check();
  await page.getByTestId('landing-submit').click();
  const phrase = await backupPhrase(page);
  await expect(page.getByTestId('landing-pending').or(page.getByTestId('landing-error'))).toBeVisible({timeout: LONG_UI_TIMEOUT});
  if (await page.getByTestId('landing-error').isVisible()) throw new Error(await page.getByTestId('landing-error').innerText());
  await expect(page.getByTestId('landing-pending')).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem('opendeploy.session'))).toBeNull();
  return {context, page, phrase};
}

async function expectLinkRefused(ctx, url) {
  const {context, page} = await newContextPage(ctx);
  try {
    await credentialAttempts();
    await page.goto(url);
    await expect(page.getByTestId('landing-error')).toContainText('This link is not valid any more', {timeout: LONG_UI_TIMEOUT});
    await expect(page.getByTestId('landing-submit')).toHaveCount(0);
  } finally {
    await context.close();
  }
}

async function approve(page, userName, offeredGrant) {
  await openUsers(page);
  const row = userRow(page, userName);
  await row.locator('[data-testid^="user-approve-"]').click();
  const overlay = page.getByTestId('approve-overlay');
  await expect(overlay).toBeVisible({timeout: LONG_UI_TIMEOUT});
  if (offeredGrant) await expect(overlay).toContainText(offeredGrant);
  await overlay.getByTestId('approve-confirm').click();
  await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
  await expect(row.locator('[data-testid^="user-approve-"]')).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
}

export const userInviteCases = [
  {
    id: 'invite-created',
    title: 'create an invite for one user',
    description: 'The admin creates an invite from the Users page that may make one user and takes its link; the Invites tab lists the invite as open with no users made and allows a fresh signed copy.',
    requires: ['phrase-login'],
    async run(ctx) {
      ctx.inviteLink = await createInvite(ctx.page, {maxUses: 1, offer: 'cluster.view'});
      const id = linkEntityId(ctx.inviteLink);
      await openInvites(ctx.page);
      const row = ctx.page.getByTestId(`invite-row-${id}`);
      await expect(row).toContainText(INVITE_LABEL);
      await expect(ctx.page.getByTestId(`invite-status-${id}`)).toHaveText('Open');
      await expect(ctx.page.getByTestId(`invite-uses-${id}`)).toHaveText('0 of 1');
      await expect(ctx.page.getByTestId(`invite-copy-${id}`)).toBeVisible();
    },
  },
  {
    id: 'invite-accepted-locked',
    title: 'follow the invite and wait as a locked user',
    description: 'The invitee sets credentials and stays signed out. The admin sees the pending account and the used invite.',
    requires: ['invite-created'],
    async run(ctx) {
      ctx.invitee = await acceptInvite(ctx, ctx.inviteLink, {name: INVITEE});
      await test.step('sign-in is refused before approval', async () => {
        await ctx.invitee.page.goto('/');
        await signInWithPhrase(ctx.invitee.page, {username: INVITEE, phrase: ctx.invitee.phrase});
        await expect(ctx.invitee.page.getByText('Invalid username or signing phrase')).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await expect(ctx.invitee.page.getByTestId('nav-sign-out')).toHaveCount(0);
      });
      await test.step('the admin sees the user awaiting approval', async () => {
        await openUsers(ctx.page);
        const row = userRow(ctx.page, INVITEE);
        await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await expect(row.getByText('awaiting approval', {exact: true})).toBeVisible();
      });
      await test.step('the invite has made its one user', async () => {
        const id = linkEntityId(ctx.inviteLink);
        await openInvites(ctx.page);
        await expect(ctx.page.getByTestId(`invite-uses-${id}`)).toHaveText('1 of 1', {timeout: LONG_UI_TIMEOUT});
        await expect(ctx.page.getByTestId(`invite-status-${id}`)).toHaveText('Used up');
      });
    },
  },
  {
    id: 'invite-used-up-refused',
    title: 'refuse the invite once it has made its users',
    description: 'Opening the used-up invite again is refused and offers the login page instead.',
    requires: ['invite-accepted-locked'],
    async run(ctx) {
      await expectLinkRefused(ctx, ctx.inviteLink);
    },
  },
  {
    id: 'invite-approved',
    title: 'approve the invited user',
    description: 'The admin approves the user with the offered cluster.view grant. The user can now sign in.',
    requires: ['invite-accepted-locked'],
    async run(ctx) {
      await approve(ctx.page, INVITEE, 'Direct grant');
      await expect(userRow(ctx.page, INVITEE).getByText('awaiting approval', {exact: true})).toHaveCount(0);
      await expect(ctx.invitee.page.getByTestId('login-username-input')).toBeVisible({timeout: LONG_UI_TIMEOUT});
    },
  },
  {
    id: 'invitee-phrase-login',
    title: 'the invitee signs in with their generated phrase',
    description: 'The invitee signs in with the credentials chosen on the landing page.',
    requires: ['invite-approved'],
    async run(ctx) {
      const page = ctx.invitee.page;
      await signInWithPhrase(page, {username: INVITEE, phrase: ctx.invitee.phrase});
      await expect(page.getByTestId('nav-sign-out')).toBeVisible({timeout: LONG_UI_TIMEOUT});
      await test.step('grant and revoke space access on a live viewer', async () => {
        await page.getByTestId('nav-spaces').click();
        await expect(page.getByText('No spaces yet.', {exact: false})).toBeVisible({timeout: LONG_UI_TIMEOUT});
        const globalSpace = page.getByTestId('space-row-1');
        await expect(globalSpace).toHaveCount(0);

        const admin = ctx.page;
        await openUsers(admin);
        const row = userRow(admin, INVITEE);
        const label = `Grant access to ${INVITEE}`;
        await row.getByRole('button', {name: label, exact: true}).click();
        const overlay = accessEditor(admin);
        await chooseTemplate(admin, 'space_admin', 'global');
        await overlay.getByRole('button', {name: 'Create grant'}).click();
        await expect(overlay).toBeHidden({timeout: LONG_UI_TIMEOUT});
        await expect(globalSpace).toBeVisible({timeout: LONG_UI_TIMEOUT});

        await row.getByRole('button', {name: 'Explain access for ' + INVITEE}).click();
        const permissions = admin.getByRole('dialog', {name:'Access details'});
        await expect(permissions.getByText('Allow · cluster · view').first()).toBeVisible();
        await expect(permissions.getByText('Allow · deployment · view').first()).toBeVisible();
        await permissions.getByRole('button', {name: 'Close', exact: true}).click();
        const revoke = row.getByRole('button', {name: /^Revoke space_admin/});
        await revoke.click();
        // The handler that signs with the passkey runs only while Playwright
        // waits on the page of the admin.
        await expect(revoke).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
        await expect(globalSpace).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
        await expect(page.getByText('No spaces yet.', {exact: false})).toBeVisible();
      });
    },
  },
  {
    id: 'recovery-link-revoked',
    title: 'revoke a recovery link before it is used',
    description: 'The admin makes a recovery link for the invitee, revokes it from the Invites tab, and the link is refused; the account is untouched.',
    requires: ['invitee-phrase-login'],
    async run(ctx) {
      const url = await createRecoveryLink(ctx.page, INVITEE);
      const id = linkEntityId(url);
      await openInvites(ctx.page);
      const row = ctx.page.getByTestId(`recovery-row-${id}`);
      await expect(row).toContainText(INVITEE);
      await expect(ctx.page.getByTestId(`recovery-status-${id}`)).toHaveText('Unused');
      await expect(ctx.page.getByTestId(`recovery-copy-${id}`)).toBeVisible();
      await ctx.page.getByTestId(`recovery-revoke-${id}`).click();
      const confirm = confirmDialog(ctx.page, 'Revoke the recovery link');
      await expect(confirm).toBeVisible();
      await confirm.getByRole('button', {name: 'Revoke', exact: true}).click();
      await expect(ctx.page.getByTestId(`recovery-status-${id}`)).toHaveText('Revoked', {timeout: LONG_UI_TIMEOUT});
      await expect(ctx.page.getByTestId(`recovery-copy-${id}`)).toHaveCount(0);
      await expectLinkRefused(ctx, url);
      await openUsers(ctx.page);
      await expect(userRow(ctx.page, INVITEE).getByText('recovering', {exact: true})).toHaveCount(0);
    },
  },
  {
    id: 'recovery-redeemed-locked',
    title: 'recover the invitee with a link',
    description: 'A fresh browser follows a recovery link and sets a new signing phrase: the session the invitee had ends, the old signing phrase is refused, and the account is locked until an admin approves.',
    requires: ['recovery-link-revoked'],
    async run(ctx) {
      ctx.recoveryLink = await createRecoveryLink(ctx.page, INVITEE);
      const {context, page} = await newContextPage(ctx);
      await credentialAttempts(3);
      await page.goto(ctx.recoveryLink);
      await expect(page.getByTestId('landing-recovery-intro')).toContainText(INVITEE, {timeout: LONG_UI_TIMEOUT});
      await page.getByTestId('credential-phrase').check();
      await page.getByTestId('landing-submit').click();
      const phrase = await backupPhrase(page);
      await expect(page.getByTestId('landing-pending').or(page.getByTestId('landing-error'))).toBeVisible({timeout: LONG_UI_TIMEOUT});
      if (await page.getByTestId('landing-error').isVisible()) throw new Error(await page.getByTestId('landing-error').innerText());
      await expect(page.getByTestId('landing-pending')).toBeVisible();

      await page.getByTestId('landing-back-to-login').click();
      await signInWithPhrase(page, {username: INVITEE, phrase});
      await expect(page.getByText('Invalid username or signing phrase')).toBeVisible({timeout: LONG_UI_TIMEOUT});

      await test.step('the session the invitee had is ended', async () => {
        const old = ctx.invitee.page;
        await old.goto('/');
        await expect(old.getByTestId('login-username-input')).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await signInWithPhrase(old, {username: INVITEE, phrase: ctx.invitee.phrase});
        await expect(old.getByText('Invalid username or signing phrase')).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await ctx.invitee.context.close();
      });
      ctx.invitee = {context, page, phrase};

      await test.step('the admin sees the user recovering and the link used', async () => {
        await openUsers(ctx.page);
        await expect(userRow(ctx.page, INVITEE).getByText('recovering', {exact: true})).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await openInvites(ctx.page);
        await expect(ctx.page.getByTestId(`recovery-status-${linkEntityId(ctx.recoveryLink)}`)).toHaveText('Used');
      });
      await expectLinkRefused(ctx, ctx.recoveryLink);
    },
  },
  {
    id: 'recovery-approved',
    title: 'approve the recovered user',
    description: 'The user signs in with the new signing phrase after an admin approves the recovery.',
    requires: ['recovery-redeemed-locked'],
    async run(ctx) {
      await approve(ctx.page, INVITEE);
      await expect(userRow(ctx.page, INVITEE).getByText('recovering', {exact: true})).toHaveCount(0);
      const page = ctx.invitee.page;
      await signInWithPhrase(page, {username: INVITEE, phrase: ctx.invitee.phrase});
      await expect(page.getByTestId('nav-sign-out')).toBeVisible({timeout: LONG_UI_TIMEOUT});
      await ctx.invitee.context.close();
      ctx.invitee = null;
    },
  },
  {
    id: 'invite-rejected',
    title: 'reject a user who followed an invite',
    description: 'A second invite makes a user whom the admin rejects: the user leaves the roster and cannot sign in.',
    requires: ['recovery-approved'],
    async run(ctx) {
      const url = await createInvite(ctx.page);
      const {context, page, phrase} = await acceptInvite(ctx, url, {name: REJECTED});
      try {
        await openUsers(ctx.page);
        const row = userRow(ctx.page, REJECTED);
        await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await row.locator('[data-testid^="user-reject-"]').click();
        const confirm = confirmDialog(ctx.page, `Reject ${REJECTED}`);
        await expect(confirm).toBeVisible();
        await confirm.getByRole('button', {name: 'Reject', exact: true}).last().click();
        await expect(row).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});

        await page.getByTestId('landing-back-to-login').click();
        await signInWithPhrase(page, {username: REJECTED, phrase});
        await expect(page.getByText('Invalid username or signing phrase')).toBeVisible({timeout: LONG_UI_TIMEOUT});
      } finally {
        await context.close();
      }

      await test.step('the admin revokes the open invite', async () => {
        const id = linkEntityId(url);
        await openInvites(ctx.page);
        await ctx.page.getByTestId(`invite-revoke-${id}`).click();
        const confirm = confirmDialog(ctx.page, 'Revoke the invite');
        await expect(confirm).toBeVisible();
        await confirm.getByRole('button', {name: 'Revoke', exact: true}).click();
        await expect(ctx.page.getByTestId(`invite-status-${id}`)).toHaveText('Revoked', {timeout: LONG_UI_TIMEOUT});
        await expectLinkRefused(ctx, url);
      });
      await ctx.page.getByTestId('nav-status').click();
    },
  },
];

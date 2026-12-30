import {expect, test} from '@playwright/test';
import {orderedCases} from '../cases/bootstrap-enroll-nixdocker.js';
import {runCases} from '../cases/runner.js';
import {observeTunnel} from '../helpers/tunnel.js';
import {installVirtualAuthenticator} from '../helpers/webauthn.js';
import {enterPhrase, signInWithPhrase} from '../helpers/ui.js';

// Runs the cases named in OPD_CASES, in the order of the catalogue, against a
// cluster that an earlier run left behind. A name may hold * for any text.
// The operator signs in with an existing signing phrase, so a case that needs the passkey
// of the first browser cannot be resumed.
test('resume selected cases on the existing cluster', async ({page}) => {
  const names = (process.env.OPD_CASES || '').split(',').map(id => id.trim()).filter(Boolean);
  if (!names.length) throw new Error('OPD_CASES is required');
  const patterns = names.map(name => new RegExp('^' + name.split('*').map(part => part.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('.*') + '$'));
  for (const [index, pattern] of patterns.entries()) {
    if (!orderedCases.some(c => pattern.test(c.id))) throw new Error('Unknown case ' + names[index]);
  }
  const cases = orderedCases.filter(c => patterns.some(pattern => pattern.test(c.id)));
  observeTunnel(page);
  await installVirtualAuthenticator(page);
  await page.goto('/');
  const phrase = process.env.OPD_TEST_PHRASE;
  if (!phrase) throw new Error('OPD_TEST_PHRASE is required to resume an operator session');
  await signInWithPhrase(page, {username: 'E2E Operator', phrase});
  await page.addLocatorHandler(page.getByTestId('signing-phrase-input'), async () => {
    await enterPhrase(page, 'signing-phrase-input', phrase);
    await page.getByTestId('signing-phrase-sign').click();
  });
  await expect(page.getByTestId('add-deployment-button')).toBeVisible();
  const completedCases = new Set(orderedCases.map(c => c.id));
  for (const c of cases) completedCases.delete(c.id);
  await runCases({page, completedCases}, cases);
});

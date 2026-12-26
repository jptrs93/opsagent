import {observeTunnel} from '../helpers/tunnel.js';
import {test} from '@playwright/test';

export async function runCase(ctx, caseDef) {
  if (caseDef.when && !caseDef.when(ctx)) return;

  for (const requirement of caseDef.requires || []) {
    if (!ctx.completedCases?.has(requirement)) {
      throw new Error(`case ${caseDef.id} requires ${requirement}`);
    }
  }

  return test.step(caseDef.title, () => caseDef.run(ctx));
}

// OPD_KEEP_GOING=true maps every failure of a run instead of the first one.
// A case whose requirement did not complete is skipped. The run still fails.
export async function runCases(ctx, cases) {
  observeTunnel(ctx.page);
  ctx.completedCases = ctx.completedCases || new Set();
  const seen = new Set();
  const keepGoing = process.env.OPD_KEEP_GOING === 'true';
  const failed = [];
  const skipped = [];

  for (const caseDef of cases) {
    if (seen.has(caseDef.id)) throw new Error(`duplicate case id: ${caseDef.id}`);
    seen.add(caseDef.id);

    if (keepGoing) {
      const missing = (caseDef.requires || []).filter(id => !ctx.completedCases.has(id));
      if (missing.length) {
        skipped.push(`${caseDef.id} (needs ${missing.join(', ')})`);
        console.log(`[opd-case] skipped ${caseDef.id}: needs ${missing.join(', ')}`);
        continue;
      }
      try {
        await runCase(ctx, caseDef);
      } catch (error) {
        const message = String(error?.message || error).split('\n')[0];
        failed.push(`${caseDef.id}: ${message}`);
        console.log(`[opd-case] failed ${caseDef.id}: ${message}`);
        await ctx.page.screenshot({
          path: `test-results/failed-cases/${caseDef.id}.png`,
          mask: [ctx.page.locator('dialog, input[type="password"], [data-testid*="phrase"], [data-testid*="root-key"], [data-testid="user-link"], [data-testid="agent-link-url"], [data-testid="node-invite-link"], [data-testid="node-invite-command"]')],
        }).catch(() => {});
        await ctx.page.keyboard.press('Escape').catch(() => {});
        await ctx.page.goto('/').catch(() => {});
        continue;
      }
      console.log(`[opd-case] passed ${caseDef.id}`);
    } else {
      await runCase(ctx, caseDef);
    }
    if (!caseDef.when || caseDef.when(ctx)) ctx.completedCases.add(caseDef.id);
  }
  if (failed.length || skipped.length) {
    throw new Error(`${failed.length} failed, ${skipped.length} skipped\n${[...failed, ...skipped.map(s => 'skipped ' + s)].join('\n')}`);
  }
}

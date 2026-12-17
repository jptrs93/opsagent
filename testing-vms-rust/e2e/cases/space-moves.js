import {expect, test} from '@playwright/test';
import {
  REFUSED_BY_A_LAW,
  clearExplorerSearch,
  closeExplorerInspector,
  createAsset,
  createNixDockerCrasherDeployment,
  createNixDockerDeployment,
  createValueInSelection,
  deleteDeployment,
  deleteExplorerSelection,
  deploymentConfigVersion,
  deploymentOutputOccurrenceCount,
  expectDeleteSelectionBlocked,
  expectDeletedDeploymentListed,
  expectDeploymentConfigVersion,
  expectDeploymentMoveRefused,
  expectDeploymentOutput,
  expectDeploymentRestartCount,
  expectDeploymentRunning,
  expectExplorerPath,
  expectMoveToSpaceBlocked,
  expectReferenceUsage,
  moveDeploymentToSpace,
  moveExplorerSelectionToSpace,
  NETWORKING_VIRTUAL,
  searchExplorerAndSelect,
  selectExplorerRow,
  showStoppedDeployments,
  startDeployment,
  stopDeployment,
} from '../helpers/ui.js';

const LONG_UI_TIMEOUT = 15_000;

// Names shared with the access-enforcement cases these run between.
const RESTRICTED_SPACE = 'e2e-restricted';
const RESTRICTED_DEPLOYMENT = 'nixdocker-restricted';
const RESTRICTED_SECRET = 'e2e.restricted.secret';
const RESTRICTED_FOLDER = 'e2e-restricted-values';

const MOVE_SECRET = 'e2e.spacemove.secret';
const MOVE_PLAIN_VALUE = 'e2e.spacemove.config';
const MOVE_ASSET = 'e2e-spacemove-asset.txt';
const REFHOST_DEPLOYMENT = 'spacemove-refhost';
const VOLUME_DEPLOYMENT = 'spacemove-volume';
const WORKER = 'worker-1';

const VALUES_SEARCH = 'Search secrets / plain values';
const ASSETS_SEARCH = 'Search assets';
const REFERENCED_OUTSIDE = 'move_references_outside_space';
const NOT_STOPPED = 'deployment_move_not_stopped';
const PINNED_BY_INSTANCE = 'move_pinned_by_instance';
// The version cell of a deployment row, which reads none once nothing runs.
const VERSION_COLUMN = 3;

// The crasher keeps its crash count in a file on its default volume and stays
// alive once the file says 3, so its first line after a start says whether the
// volume it was started on holds the earlier data.
const CRASHER_SETTLED = 'nixdockercrasher crash count=3; staying alive';
const CRASHER_COUNTING = 'nixdockercrasher will crash number=';

function restrictedPage(ctx) {
  if (!ctx.restricted?.page) throw new Error('restricted user session is not open');
  return ctx.restricted.page;
}

function rowNamed(page, name) {
  return page.getByRole('row', {name: new RegExp(name.replaceAll('.', '\\.'))});
}

function deploymentRows(page, name) {
  return page.locator(`[data-testid="deployment-row-${name}"]`);
}

// Cross-space move coverage. A move to another space is a clone: the object
// is deleted and a new one is created in the destination under a new id, and
// every reference to the old object is rewritten to the new one, in one write.
// These cases run inside the access-enforcement window on purpose: at that
// point a global deployment pins the global baseline values, a restricted
// deployment pins the restricted values, and the restricted space_admin
// session is a live second observer of the state stream, which receives the
// create of a clone that enters its space and the delete of an object that
// leaves it.
export const spaceMoveCases = [
  {
    id: 'space-move-value-cross-space',
    title: 'move a secret between spaces and verify both live sessions',
    description: 'The admin moves an unreferenced secret from global into the restricted space and back. Each move leaves a secret with a new id and removes the old one; the restricted session watches the clone appear live, reveals its value, and watches the delete remove it again.',
    requires: ['access-restricted-values-created'],
    async run(ctx) {
      const admin = ctx.page;
      const restricted = restrictedPage(ctx);
      let first = null;

      await test.step('restricted session parks on secrets filtered to the move name', async () => {
        await restricted.getByTestId('nav-secrets').click();
        await restricted.getByPlaceholder(VALUES_SEARCH).fill(MOVE_SECRET);
        await expect(rowNamed(restricted, MOVE_SECRET)).toHaveCount(0);
      });

      await test.step('admin creates the secret in global and moves it across', async () => {
        await admin.getByTestId('nav-secrets').click();
        await selectExplorerRow(admin, 'global');
        await createValueInSelection(admin, {
          type: 'secret', name: MOVE_SECRET, value: 'space-move-secret-value',
          location: 'global/',
        });
        await expectExplorerPath(admin, `global/${MOVE_SECRET}`);
        first = await moveExplorerSelectionToSpace(admin, {space: RESTRICTED_SPACE, referrers: []});
        expect(first.after, 'the secret in the restricted space is a new secret').not.toBe(first.before);
        await expectExplorerPath(admin, `${RESTRICTED_SPACE}/${MOVE_SECRET}`);
        // One row is left: the old secret is gone from global.
        await expect(rowNamed(admin, MOVE_SECRET)).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
      });

      await test.step('restricted session sees the clone appear live and reveals the value', async () => {
        const row = rowNamed(restricted, MOVE_SECRET).first();
        await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await row.click();
        await restricted.getByRole('button', {name: 'Reveal value', exact: true}).click();
        await expect(restricted.getByText('space-move-secret-value')).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await closeExplorerInspector(restricted);
      });

      await test.step('admin moves it back; the restricted session drops it live', async () => {
        const second = await moveExplorerSelectionToSpace(admin, {space: 'global', referrers: []});
        expect(second.before, 'the selection had followed the first move').toBe(first.after);
        expect([first.before, first.after], 'a move back is a third secret, not the first one again').not.toContain(second.after);
        await expectExplorerPath(admin, `global/${MOVE_SECRET}`);
        await expect(rowNamed(admin, MOVE_SECRET)).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
        // The delete of the secret in its space is the only signal a session
        // that cannot see the destination space receives.
        await expect(rowNamed(restricted, MOVE_SECRET)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
        await clearExplorerSearch(restricted, VALUES_SEARCH);
      });

      await test.step('admin deletes the moved secret', async () => {
        await deleteExplorerSelection(admin);
        await expect(rowNamed(admin, MOVE_SECRET)).toBeHidden({timeout: LONG_UI_TIMEOUT});
      });
    },
  },
  {
    id: 'space-move-blocked-by-references',
    title: 'a move is refused while references live outside the destination, and rewrites them otherwise',
    description: 'The move dialog refuses to move the globally referenced secret into the restricted space and names the reason. The secret the restricted deployment pins moves into global and back once that deployment is stopped, since a version in use holds the secret it pins. Each move rewrites the pin to the clone, which makes a new version of the deployment, and the deployment starts again with the value of the clone.',
    requires: ['asset-backed-nix-docker-deployment', 'access-restricted-deployment-created'],
    async run(ctx) {
      const admin = ctx.page;
      await admin.getByTestId('nav-secrets').click();

      await test.step('a secret pinned by a global deployment cannot leave global', async () => {
        await searchExplorerAndSelect(admin, VALUES_SEARCH, 'e2e.secret.message');
        await expectExplorerPath(admin, 'global/e2e.secret.message');
        await expectMoveToSpaceBlocked(admin, {space: RESTRICTED_SPACE, code: REFERENCED_OUTSIDE});
        await expectExplorerPath(admin, 'global/e2e.secret.message');
      });

      await test.step('the restricted deployment stops, so no version in use pins its secret', async () => {
        // A secret cannot be deleted while a deployment version in use pins
        // it, and a move deletes the secret it clones.
        await stopDeployment(admin, {name: RESTRICTED_DEPLOYMENT, machine: WORKER});
        await expect(deploymentRows(admin, RESTRICTED_DEPLOYMENT).locator('td').nth(VERSION_COLUMN))
          .toHaveText('none', {timeout: LONG_UI_TIMEOUT});
      });

      const version = await deploymentConfigVersion(admin, {name: RESTRICTED_DEPLOYMENT, machine: WORKER});

      await test.step('a secret pinned by the restricted deployment moves to global, and the pin follows', async () => {
        await admin.getByTestId('nav-secrets').click();
        await searchExplorerAndSelect(admin, VALUES_SEARCH, RESTRICTED_SECRET);
        await expectExplorerPath(admin, `${RESTRICTED_SPACE}/${RESTRICTED_FOLDER}/${RESTRICTED_SECRET}`);
        // A global secret is referenceable from every space, so the pin of a
        // restricted deployment does not refuse a move to global: the move
        // rewrites it.
        const moved = await moveExplorerSelectionToSpace(admin, {space: 'global', referrers: [RESTRICTED_DEPLOYMENT]});
        expect(moved.after).not.toBe(moved.before);
        await expectExplorerPath(admin, `global/${RESTRICTED_SECRET}`);
        await expectReferenceUsage(admin, {
          resourceType: 'secret', resourceName: RESTRICTED_SECRET,
          deploymentName: RESTRICTED_DEPLOYMENT, space: RESTRICTED_SPACE, machine: WORKER,
        });
        await expectDeploymentConfigVersion(admin, {name: RESTRICTED_DEPLOYMENT, machine: WORKER, version: version + 1});
      });

      await test.step('the secret moves home again, into its folder', async () => {
        await admin.getByTestId('nav-secrets').click();
        await searchExplorerAndSelect(admin, VALUES_SEARCH, RESTRICTED_SECRET);
        // Its only pin lives in the destination, so nothing refuses.
        await moveExplorerSelectionToSpace(admin, {
          space: RESTRICTED_SPACE, destination: RESTRICTED_FOLDER, referrers: [RESTRICTED_DEPLOYMENT],
        });
        await expectExplorerPath(admin, `${RESTRICTED_SPACE}/${RESTRICTED_FOLDER}/${RESTRICTED_SECRET}`);
        await expect(rowNamed(admin, RESTRICTED_SECRET)).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
        await expectReferenceUsage(admin, {
          resourceType: 'secret', resourceName: RESTRICTED_SECRET,
          deploymentName: RESTRICTED_DEPLOYMENT, space: RESTRICTED_SPACE, machine: WORKER,
        });
        await expectDeploymentConfigVersion(admin, {name: RESTRICTED_DEPLOYMENT, machine: WORKER, version: version + 2});
        await startDeployment(admin, {name: RESTRICTED_DEPLOYMENT, machine: WORKER});
        await expectDeploymentOutput(admin, RESTRICTED_DEPLOYMENT, [
          'nixdockerbuild1 env OPENDEPLOY_E2E_COLOR=restricted-secret-value',
        ]);
        await admin.getByTestId('nav-secrets').click();
        await clearExplorerSearch(admin, VALUES_SEARCH);
        await closeExplorerInspector(admin);
      });
    },
  },
  {
    id: 'space-move-toward-references',
    title: 'a value moves toward its referencing space, and back to global',
    description: 'The move dialog refuses to move a global plain value while the restricted-space deployment that pins it runs, and names that deployment. Once the deployment is stopped the value moves into that space and back to global. Each move rewrites the pin of the deployment to the clone at version 1, which is one new version of the deployment, and the deployment then starts with the value.',
    requires: ['access-restricted-space-granted', 'worker-enrolled'],
    async run(ctx) {
      const admin = ctx.page;

      await test.step('create a global plain value and a restricted-space deployment referencing it', async () => {
        await admin.getByTestId('nav-secrets').click();
        await selectExplorerRow(admin, 'global');
        await createValueInSelection(admin, {
          type: 'plainValue', name: MOVE_PLAIN_VALUE, value: 'space-move-config-value',
          location: 'global/',
        });
        await createNixDockerDeployment(admin, {
          name: REFHOST_DEPLOYMENT,
          machine: WORKER,
          space: RESTRICTED_SPACE,
          env: {OPENDEPLOY_E2E_MESSAGE: {type: 'plainValue', name: MOVE_PLAIN_VALUE}},
          expectedEnv: {OPENDEPLOY_E2E_MESSAGE: 'space-move-config-value'},
        });
      });

      await test.step('the running deployment pins the value, so the move dialog refuses and names it', async () => {
        await admin.getByTestId('nav-secrets').click();
        await searchExplorerAndSelect(admin, VALUES_SEARCH, MOVE_PLAIN_VALUE);
        await expectExplorerPath(admin, `global/${MOVE_PLAIN_VALUE}`);
        await expectMoveToSpaceBlocked(admin, {
          space: RESTRICTED_SPACE, code: PINNED_BY_INSTANCE, entities: [REFHOST_DEPLOYMENT],
        });
        await expectExplorerPath(admin, `global/${MOVE_PLAIN_VALUE}`);
      });

      await test.step('the deployment stops, so no version in use pins the value', async () => {
        // A value cannot be deleted while a deployment version in use pins
        // it, and a move deletes the value it clones.
        await stopDeployment(admin, {name: REFHOST_DEPLOYMENT, machine: WORKER});
        await expect(deploymentRows(admin, REFHOST_DEPLOYMENT).locator('td').nth(VERSION_COLUMN))
          .toHaveText('none', {timeout: LONG_UI_TIMEOUT});
      });

      const version = await deploymentConfigVersion(admin, {name: REFHOST_DEPLOYMENT, machine: WORKER});

      await test.step('the plain value moves into the referencing space', async () => {
        await admin.getByTestId('nav-secrets').click();
        await searchExplorerAndSelect(admin, VALUES_SEARCH, MOVE_PLAIN_VALUE);
        const moved = await moveExplorerSelectionToSpace(admin, {space: RESTRICTED_SPACE, referrers: [REFHOST_DEPLOYMENT]});
        expect(moved.after).not.toBe(moved.before);
        await expectExplorerPath(admin, `${RESTRICTED_SPACE}/${MOVE_PLAIN_VALUE}`);
        await expectReferenceUsage(admin, {
          resourceType: 'plainValue', resourceName: MOVE_PLAIN_VALUE,
          deploymentName: REFHOST_DEPLOYMENT, space: RESTRICTED_SPACE, machine: WORKER,
        });
        // The pin is rewritten to the clone, which is one new version of the
        // deployment.
        await expectDeploymentConfigVersion(admin, {name: REFHOST_DEPLOYMENT, machine: WORKER, version: version + 1});
      });

      await test.step('moving it back to global rewrites the pin again', async () => {
        // Same rule as secrets: a global value is referenceable from every
        // space, so the pin does not refuse the move.
        await admin.getByTestId('nav-secrets').click();
        await searchExplorerAndSelect(admin, VALUES_SEARCH, MOVE_PLAIN_VALUE);
        await moveExplorerSelectionToSpace(admin, {space: 'global', referrers: [REFHOST_DEPLOYMENT]});
        await expectExplorerPath(admin, `global/${MOVE_PLAIN_VALUE}`);
        await expectDeploymentConfigVersion(admin, {name: REFHOST_DEPLOYMENT, machine: WORKER, version: version + 2});
      });

      await test.step('the deployment starts with the value of the clone', async () => {
        await startDeployment(admin, {name: REFHOST_DEPLOYMENT, machine: WORKER});
        await expectDeploymentOutput(admin, REFHOST_DEPLOYMENT, [
          'nixdockerbuild1 env OPENDEPLOY_E2E_MESSAGE=space-move-config-value',
        ]);
      });

      await test.step('delete the deployment and the moved plain value', async () => {
        // Delete is only offered once a deployment is stopped.
        await stopDeployment(admin, {name: REFHOST_DEPLOYMENT, machine: WORKER});
        await deleteDeployment(admin, {name: REFHOST_DEPLOYMENT, machine: WORKER});
        await admin.getByTestId('nav-secrets').click();
        await searchExplorerAndSelect(admin, VALUES_SEARCH, MOVE_PLAIN_VALUE);
        await deleteExplorerSelection(admin);
        await expect(rowNamed(admin, MOVE_PLAIN_VALUE)).toBeHidden({timeout: LONG_UI_TIMEOUT});
        await clearExplorerSearch(admin, VALUES_SEARCH);
      });
    },
  },
  {
    id: 'space-move-asset',
    title: 'assets move between spaces; referenced assets refuse move and delete',
    description: 'The move dialog refuses to move the mounted workload asset out of global, and its delete is refused too; a fresh asset moves into the restricted space under a new id, appears live in the restricted session, and moves back.',
    requires: ['asset-backed-nix-docker-deployment', 'access-restricted-space-granted'],
    async run(ctx) {
      const admin = ctx.page;
      const restricted = restrictedPage(ctx);

      await test.step('the mounted asset refuses cross-space move and delete', async () => {
        await admin.getByTestId('nav-assets').click();
        await searchExplorerAndSelect(admin, ASSETS_SEARCH, 'e2e-workload-asset.txt');
        await expectExplorerPath(admin, 'global/e2e-workload-asset.txt');
        await expectMoveToSpaceBlocked(admin, {space: RESTRICTED_SPACE, code: REFERENCED_OUTSIDE});
        await expectDeleteSelectionBlocked(admin, {message: REFUSED_BY_A_LAW});
        await expect(rowNamed(admin, 'e2e-workload-asset.txt').first()).toBeVisible();
        await clearExplorerSearch(admin, ASSETS_SEARCH);
      });

      await test.step('a fresh asset moves into the restricted space and back', async () => {
        await restricted.getByTestId('nav-assets').click();
        await restricted.getByPlaceholder(ASSETS_SEARCH).fill(MOVE_ASSET);
        await expect(rowNamed(restricted, MOVE_ASSET)).toHaveCount(0);

        await selectExplorerRow(admin, 'global');
        await createAsset(admin, {key: MOVE_ASSET, content: 'space-move-asset-content'});
        await searchExplorerAndSelect(admin, ASSETS_SEARCH, MOVE_ASSET);
        await expectExplorerPath(admin, `global/${MOVE_ASSET}`);
        const first = await moveExplorerSelectionToSpace(admin, {space: RESTRICTED_SPACE, referrers: []});
        expect(first.after, 'the asset in the restricted space is a new asset').not.toBe(first.before);
        await expectExplorerPath(admin, `${RESTRICTED_SPACE}/${MOVE_ASSET}`);
        await expect(rowNamed(admin, MOVE_ASSET)).toHaveCount(1, {timeout: LONG_UI_TIMEOUT});
        await expect(rowNamed(restricted, MOVE_ASSET).first()).toBeVisible({timeout: LONG_UI_TIMEOUT});

        const second = await moveExplorerSelectionToSpace(admin, {space: 'global', referrers: []});
        expect([first.before, first.after]).not.toContain(second.after);
        await expectExplorerPath(admin, `global/${MOVE_ASSET}`);
        await expect(rowNamed(restricted, MOVE_ASSET)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
        await clearExplorerSearch(restricted, ASSETS_SEARCH);

        await deleteExplorerSelection(admin);
        await expect(rowNamed(admin, MOVE_ASSET)).toBeHidden({timeout: LONG_UI_TIMEOUT});
        await clearExplorerSearch(admin, ASSETS_SEARCH);
      });
    },
  },
  {
    id: 'space-move-deployment-volume',
    title: 'move a stopped deployment with data in its volume, and read the data back',
    description: 'A deployment that has written to its default volume is refused a move while it runs. Stopped, it moves into the restricted space: the old deployment is deleted, a clone with a new id appears stopped in both live sessions, and once started the clone reads the data the old deployment wrote. It then moves back, and the restricted session sees the clone leave.',
    requires: ['access-restricted-space-granted', 'worker-enrolled'],
    async run(ctx) {
      const admin = ctx.page;
      const restricted = restrictedPage(ctx);
      let moved = null;

      await test.step('restricted session parks on the deployments table with stopped deployments shown', async () => {
        await restricted.getByTestId('nav-status').click();
        await showStoppedDeployments(restricted);
        await expect(deploymentRows(restricted, VOLUME_DEPLOYMENT)).toHaveCount(0);
      });

      await test.step('admin creates a deployment in global that writes to its volume', async () => {
        // Three crashes, each written to the volume, then it stays up.
        await createNixDockerCrasherDeployment(admin, {
          name: VOLUME_DEPLOYMENT, machine: WORKER, networkingMode: NETWORKING_VIRTUAL,
        });
      });

      await test.step('a running deployment is refused the move', async () => {
        await expectDeploymentMoveRefused(admin, {
          name: VOLUME_DEPLOYMENT, machine: WORKER, space: RESTRICTED_SPACE, codes: [NOT_STOPPED],
        });
        await expect(deploymentRows(admin, VOLUME_DEPLOYMENT)).toHaveCount(1);
      });

      await test.step('stopped, it moves into the restricted space as a clone', async () => {
        await stopDeployment(admin, {name: VOLUME_DEPLOYMENT, machine: WORKER});
        moved = await moveDeploymentToSpace(admin, {
          name: VOLUME_DEPLOYMENT, machine: WORKER, space: RESTRICTED_SPACE, referrers: [],
        });
        await expect(deploymentRows(admin, VOLUME_DEPLOYMENT)).toHaveAttribute('data-space-id', String(moved.spaceId));
        // The clone starts stopped whatever the old deployment was.
        await expect(deploymentRows(admin, VOLUME_DEPLOYMENT).getByTestId(`deployment-runner-status-${VOLUME_DEPLOYMENT}`))
          .toHaveText('Stopped', {timeout: LONG_UI_TIMEOUT});
        // The old deployment keeps its history, logs and metrics as a deleted
        // deployment of the source space.
        await expectDeletedDeploymentListed(admin, {name: VOLUME_DEPLOYMENT});
      });

      await test.step('restricted session sees the clone appear live', async () => {
        const row = restricted.locator(`[data-testid="deployment-row-${VOLUME_DEPLOYMENT}"][data-deployment-id="${moved.newId}"]`);
        await expect(row).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await expect(row.getByTestId(`deployment-runner-status-${VOLUME_DEPLOYMENT}`)).toHaveText('Stopped', {timeout: LONG_UI_TIMEOUT});
      });

      await test.step('the started clone reads the data the old deployment wrote', async () => {
        await startDeployment(admin, {name: VOLUME_DEPLOYMENT, machine: WORKER});
        // The output of the clone starts empty: its logs belong to its new
        // id. On an empty volume the workload would count its crashes again.
        await expectDeploymentOutput(admin, VOLUME_DEPLOYMENT, [CRASHER_SETTLED]);
        expect(await deploymentOutputOccurrenceCount(admin, VOLUME_DEPLOYMENT, CRASHER_COUNTING),
          'the clone must find the crash count on its volume').toBe(0);
        await expectDeploymentRestartCount(admin, {name: VOLUME_DEPLOYMENT, machine: WORKER, count: 0});
      });

      await test.step('it moves back to global; the restricted session drops the clone live', async () => {
        await stopDeployment(admin, {name: VOLUME_DEPLOYMENT, machine: WORKER});
        const back = await moveDeploymentToSpace(admin, {
          name: VOLUME_DEPLOYMENT, machine: WORKER, space: 'global', referrers: [],
        });
        expect(back.oldId, 'the second move starts from the clone of the first').toBe(moved.newId);
        expect([moved.oldId, moved.newId], 'a move back is a third deployment').not.toContain(back.newId);
        await restricted.getByTestId('nav-status').click();
        await expect(deploymentRows(restricted, VOLUME_DEPLOYMENT)).toHaveCount(0, {timeout: LONG_UI_TIMEOUT});
      });

      await test.step('admin deletes the deployment', async () => {
        await deleteDeployment(admin, {name: VOLUME_DEPLOYMENT, machine: WORKER});
      });
    },
  },
  {
    id: 'space-move-restricted-scope',
    title: 'the restricted move dialog offers only visible spaces',
    description: 'For the space admin, the item Move dialog lists only its granted space — global is not offered — and folder Move dialogs carry no space picker at all.',
    requires: ['access-restricted-values-created'],
    async run(ctx) {
      const restricted = restrictedPage(ctx);
      await restricted.getByTestId('nav-secrets').click();

      await test.step('item move dialog lists only the granted space', async () => {
        await searchExplorerAndSelect(restricted, VALUES_SEARCH, RESTRICTED_SECRET);
        await restricted.getByRole('button', {name: 'Move', exact: true}).click();
        const dialog = restricted.getByRole('dialog').filter({hasText: /Move /});
        await expect(dialog).toBeVisible({timeout: LONG_UI_TIMEOUT});
        const options = dialog.getByLabel('Destination space', {exact: true}).locator('option');
        await expect(options).toHaveCount(1);
        await expect(options.first()).toHaveText(RESTRICTED_SPACE);
        await dialog.getByRole('button', {name: 'Cancel', exact: true}).click();
        await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
      });

      await test.step('folder move dialog has no space picker', async () => {
        await searchExplorerAndSelect(restricted, VALUES_SEARCH, RESTRICTED_FOLDER);
        await restricted.getByRole('button', {name: 'Move', exact: true}).click();
        const dialog = restricted.getByRole('dialog').filter({hasText: /Move /});
        await expect(dialog).toBeVisible({timeout: LONG_UI_TIMEOUT});
        await expect(dialog.getByLabel('Destination space', {exact: true})).toHaveCount(0);
        await dialog.getByRole('button', {name: 'Cancel', exact: true}).click();
        await expect(dialog).toBeHidden({timeout: LONG_UI_TIMEOUT});
        await clearExplorerSearch(restricted, VALUES_SEARCH);
        await closeExplorerInspector(restricted);
      });
    },
  },
];

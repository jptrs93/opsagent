import {allocateDomains, grantSpaceAdmin} from '../helpers/access.js';
import {Buffer} from 'node:buffer';
import crypto from 'node:crypto';
import {accessEnforcementCases} from './access-enforcement.js';
import {userInviteCases} from './user-invites.js';
import {caseDef as nixDockerBaselineCase} from './nix-docker-baseline.js';
import {caseDef as nixDockerVirtualNetworkCase} from './nix-docker-virtual-network.js';
import {nixBuildContainerCases} from './nix-build-container.js';
import {hostRolloverCase, virtualPortForwardingCase, virtualRolloverCase} from './rollover-networking.js';
import {forcedRestartCases} from './forced-restart.js';
import {portForwardIpFilterCases} from './port-forward-ipfilter.js';
import {expectTLSPassthroughRoutes, tlsPassthroughCases} from './tls-passthrough.js';
import {expectHTTPSIngressRoutes, httpsIngressCases} from './https-ingress.js';
import {acmeCases} from './acme.js';
import {rolloverIngressCases} from './rollover-ingress.js';
import {ingressListenCases} from './ingress-listen.js';
import {httpsHeaderCases} from './https-headers.js';
import {expectProtoStreamRoutes, protoStreamCases} from './proto-stream.js';
import {expectWebSocketRoute, websocketCases} from './websocket.js';
import {networkPolicyCases} from './network-policy.js';
import {networkPolicyCrossNodeCases} from './network-policy-cross-node.js';
import {networkPolicyInteractionCases} from './network-policy-interactions.js';
import {pgBackRestCases} from './postgres-pgbackrest.js';
import {metricsAfterUpgradeCases, metricsDeployCases, metricsVerifyCases} from './metrics.js';
import {archiveEnableCases, archiveVerifyCases} from './archive.js';
import {containerResourceCases} from './container-resources.js';
import {serviceAccountAfterUpgradeCases, serviceAccountCases} from './service-accounts.js';
import {installVirtualAuthenticator} from '../helpers/webauthn.js';
import {
  acceptWaitingWorker,
  workerMachineID,
  createNodeInvite,
  revokeNodeInvite,
  bootstrapFirstUser,
  configureLargeAssetStorage,
  configureGithubToken,
  createAsset,
  createPlainValue,
  createNixDockerCrasherDeployment,
  runContainerAsNonRootUser,
  applyNodeProfile,
  createNixDockerDeployment,
  createPostgresClientDeployment,
  createPostgresDeployment,
  createSecret,
  deploymentRestartCount,
  expectDeploymentRestartCount,
  expectBackupStorageDisabled,
  expectDeploymentOutput,
  expectReferenceUsage,
  expectNodeSoftware,
  expectOpenDeployLogs,
  expectDeploymentRunning,
  runBackupRestoreSetup,
  signOutAndLoginWithPasskey,
  phraseLoginRoundTrip,
  uploadAsset,
  upgradeNodeSoftware,
  upgradeOpenDeployAgents,
  verifyAssetDirectoryExplorer,
  verifyVaultDirectoryExplorer,
} from '../helpers/ui.js';

const NODE_INVITE_LABEL = 'e2e workers';
const PRE_MIGRATION_LARGE_ASSETS = [
  {key: 'e2e-large-asset-local.bin', path: '/tmp/e2e-large-asset-local.bin', seed: 17},
  {key: 'e2e-large-asset-migrated.bin', path: '/tmp/e2e-large-asset-migrated.bin', seed: 73},
  {key: 'e2e-large-asset-extra.bin', path: '/tmp/e2e-large-asset-extra.bin', seed: 131},
];
const POST_MIGRATION_LARGE_ASSET = {
  key: 'e2e-large-asset-s3.bin',
  path: '/tmp/e2e-large-asset-s3.bin',
  seed: 191,
};

function requiredEnv(name) {
  const value = process.env[name]?.trim();
  if (!value) throw new Error(`${name} is required`);
  return value;
}

function generateLargeAsset(asset) {
  const content = Buffer.allocUnsafe(11 * 1024 * 1024);
  for (let i = 0; i < content.length; i += 1) {
    content[i] = (i * 31 + asset.seed) % 251;
  }
  return {
    ...asset,
    content,
    sha256: crypto.createHash('sha256').update(content).digest('hex'),
  };
}

async function createLargeAssetDeployment(page, {name, asset}) {
  await createNixDockerDeployment(page, {
    name,
    flake: 'testexamples/largeassetverify/flake.nix',
    env: {
      OPENDEPLOY_E2E_ASSET_PATH: asset.path,
      OPENDEPLOY_E2E_ASSET_SHA256: asset.sha256,
    },
    expectedEnv: {},
    assetMount: {
      asset: asset.key,
      path: asset.path,
    },
  });
}

async function expectLargeAssetDeploymentOutput(page, {name, asset}) {
  await expectDeploymentOutput(page, name, [
    `largeassetverify asset read path=${asset.path} bytes=${asset.content.length}`,
    `largeassetverify asset sha256=${asset.sha256}`,
    'largeassetverify asset verified true',
  ]);
}

export const orderedCases = [
  {
    id: 'virtual-authenticator-installed',
    title: 'install virtual authenticator',
    description: 'Installs a Chromium virtual WebAuthn authenticator for passkey registration and login.',
    requires: [],
    async run(ctx) {
      await installVirtualAuthenticator(ctx.page);
    },
  },
  {
    id: 'bootstrap',
    title: 'create the first administrator with the root phrase',
    description: 'Creates the first cluster admin with the root phrase the installer printed, signs in with a new signing phrase and registers a passkey from the You tab.',
    requires: ['virtual-authenticator-installed'],
    async run(ctx) {
      await bootstrapFirstUser(ctx.page);
    },
  },
  {
    id: 'passkey-login',
    title: 'sign out and login with passkey',
    description: 'Signs in, appoints the test operator in global and allocates its ingress names.',
    requires: ['bootstrap'],
    async run(ctx) {
      await signOutAndLoginWithPasskey(ctx.page);
      await grantSpaceAdmin(ctx.page, 'E2E Operator', 'global');
      const hosts = ['acme-http', 'acme-alpn', 'api', 'listen', 'one', 'two', 'three', 'reserved',
        'rollover', 'stream', 'streamh1', 'web', 'ws'];
      await allocateDomains(ctx.page, 'global', hosts.map(name => name + '.ingress.opendeploy.test'));
    },
  },
  {
    id: 'github-token-configured',
    title: 'configure github token',
    description: 'Configures the GitHub token secret when OPENDEPLOY_GITHUB_TOKEN is available.',
    requires: ['passkey-login'],
    async run(ctx) {
      await configureGithubToken(ctx.page, process.env.OPENDEPLOY_GITHUB_TOKEN || '');
    },
  },
  {
    id: 'primary-version-verified',
    title: 'verify primary version',
    description: 'Verifies the primary runs the install version as its agent and its proxy.',
    requires: ['passkey-login'],
    async run(ctx) {
      const version = requiredEnv('OPD_INSTALL_VERSION');
      await expectNodeSoftware(ctx.page, {machine: 'primary', version});
    },
  },
  {
    id: 'opendeploy-logs-verified',
    title: 'verify opendeploy logs',
    description: 'Checks the primary node’s reconciler and proxy logs and filters by a phrase and time range.',
    requires: ['passkey-login'],
    async run(ctx) {
      await expectOpenDeployLogs(ctx.page);
    },
  },
  {
    id: 'phrase-login',
    title: 'sign in with the operator signing phrase',
    description: 'Signs out, rejects a mismatched username, signs in with the locally generated phrase, then returns to the passkey operator.',
    requires: ['passkey-login'],
    async run(ctx) {
      await phraseLoginRoundTrip(ctx.page);
    },
  },
  ...userInviteCases,
  {
    id: 'node-invite-created',
    title: 'create a node invite',
    description: 'Makes a node invite in the UI, checks its link and install command, and hands both to the orchestrator, which installs the workers with them.',
    requires: ['passkey-login'],
    async run(ctx) {
      await createNodeInvite(ctx.page, {label: NODE_INVITE_LABEL});
    },
  },
  {
    id: 'worker-enrolled',
    title: 'enroll worker',
    description: 'Accepts worker-1 by its persistent secondary enrollment identity.',
    requires: ['node-invite-created'],
    async run(ctx) {
      await acceptWaitingWorker(ctx.page, {
        machineID: await workerMachineID(1),
        workerName: 'worker-1',
      });
    },
  },
  {
    id: 'worker-2-enrolled',
    title: 'enroll second worker',
    description: 'Accepts worker-2 by its persistent secondary enrollment identity.',
    requires: ['worker-enrolled'],
    async run(ctx) {
      await acceptWaitingWorker(ctx.page, {
        machineID: await workerMachineID(2),
        workerName: 'worker-2',
        expectNoPending: true,
      });
    },
  },
  {
    id: 'node-invite-revoked',
    title: 'revoke the node invite',
    description: 'Checks that the one invite counted both workers, and revokes it. The workers it made stay members.',
    requires: ['worker-2-enrolled'],
    async run(ctx) {
      await revokeNodeInvite(ctx.page, {label: NODE_INVITE_LABEL, expectedUses: 2, members: ['worker-1', 'worker-2']});
    },
  },
  nixDockerBaselineCase,
  nixDockerVirtualNetworkCase,
  ...nixBuildContainerCases,
  ...metricsDeployCases,
  hostRolloverCase,
  virtualRolloverCase,
  virtualPortForwardingCase,
  ...forcedRestartCases,
  ...portForwardIpFilterCases,
  ...tlsPassthroughCases,
  ...httpsIngressCases,
  ...acmeCases,
  ...ingressListenCases,
  ...rolloverIngressCases,
  ...httpsHeaderCases,
  ...protoStreamCases,
  ...websocketCases,
  ...metricsVerifyCases,
  ...containerResourceCases,
  ...networkPolicyCases,
  ...networkPolicyCrossNodeCases,
  ...networkPolicyInteractionCases,
  {
    id: 'private-github-deployment',
    title: 'create private github deployment',
    description: 'Optionally verifies a private GitHub deployment when a token is available.',
    requires: ['github-token-configured', 'primary-version-verified'],
    when() {
      return Boolean(process.env.OPENDEPLOY_GITHUB_TOKEN);
    },
    async run(ctx) {
      await createNixDockerDeployment(ctx.page, {
        name: 'jnotes-primary',
        machine: 'primary',
        repo: 'https://github.com/jptrs93/jnotes',
        flake: 'flake.nix',
        env: {
          JNOTES_BIND_PORT: '8081',
          JNOTES_LOCAL_DEV: 'true',
        },
        expectedEnv: {},
        verifyLogs: false,
      });
    },
  },
  {
    id: 'plain-value-created',
    title: 'create plain value',
    description: 'Creates a plain value used by the asset-backed deployment.',
    requires: ['passkey-login'],
    async run(ctx) {
      await createPlainValue(ctx.page, {
        name: 'e2e.config.message',
        value: 'hello-from-config-page',
      });
    },
  },
  {
    id: 'secret-created',
    title: 'create secret',
    description: 'Creates a secret value used by the asset-backed deployment.',
    requires: ['passkey-login'],
    async run(ctx) {
      await createSecret(ctx.page, {
        name: 'e2e.secret.message',
        value: 'hello-from-secret-page',
      });
    },
  },
  {
    id: 'small-asset-created',
    title: 'create small asset',
    description: 'Creates a small text asset used by the asset-backed deployment.',
    requires: ['passkey-login'],
    async run(ctx) {
      await createAsset(ctx.page, {
        key: 'e2e-workload-asset.txt',
        content: 'hello-from-asset-page',
      });
    },
  },
  {
    id: 'vault-directories-explorer-verified',
    title: 'verify secrets/plain values folder explorer',
    description: 'Creates nested folders on the Vault page, creates items inside them, moves items and folders in and out, renames, and deletes.',
    requires: ['plain-value-created', 'secret-created'],
    async run(ctx) {
      await verifyVaultDirectoryExplorer(ctx.page);
    },
  },
  {
    id: 'asset-directories-explorer-verified',
    title: 'verify assets folder explorer',
    description: 'Creates nested folders on the assets page, creates an asset inside them, moves the asset and a non-empty folder, renames, and deletes.',
    requires: ['small-asset-created'],
    async run(ctx) {
      await verifyAssetDirectoryExplorer(ctx.page);
    },
  },
  {
    id: 'asset-backed-nix-docker-deployment',
    title: 'create asset-backed nix docker deployment',
    description: 'Creates a Nix Docker deployment wired to plain value, secret, and asset inputs.',
    requires: ['worker-enrolled', 'plain-value-created', 'secret-created', 'small-asset-created'],
    async run(ctx) {
      await createNixDockerDeployment(ctx.page, {
        name: 'nixdockerbuild-assets',
        env: {
          OPENDEPLOY_E2E_MESSAGE: {type: 'plainValue', name: 'e2e.config.message'},
          OPENDEPLOY_E2E_COLOR: {type: 'secret', name: 'e2e.secret.message'},
          OPENDEPLOY_E2E_CONFIG: {type: 'plainValue', name: 'e2e.config.message'},
          OPENDEPLOY_E2E_SECRET: {type: 'secret', name: 'e2e.secret.message'},
        },
        expectedEnv: {
          OPENDEPLOY_E2E_MESSAGE: 'hello-from-config-page',
          OPENDEPLOY_E2E_COLOR: 'hello-from-secret-page',
        },
        assetMount: {
          asset: 'e2e-workload-asset.txt',
          path: '/tmp/opendeploy-e2e-asset.txt',
        },
      });
    },
  },
  {
    id: 'reference-usage-overlays-verified',
    title: 'verify reference usage overlays',
    description: 'Verifies plain value, secret, and asset usage overlays identify their consuming deployment.',
    requires: ['asset-backed-nix-docker-deployment'],
    async run(ctx) {
      const expected = {deploymentName: 'nixdockerbuild-assets'};
      await expectReferenceUsage(ctx.page, {resourceType: 'plainValue', resourceName: 'e2e.config.message', ...expected});
      await expectReferenceUsage(ctx.page, {resourceType: 'secret', resourceName: 'e2e.secret.message', ...expected});
      await expectReferenceUsage(ctx.page, {resourceType: 'asset', resourceName: 'e2e-workload-asset.txt', ...expected});
    },
  },
  {
    id: 'asset-backed-output-verified',
    title: 'verify asset-backed deployment output',
    description: 'Verifies the asset-backed deployment read the mounted asset content.',
    requires: ['asset-backed-nix-docker-deployment'],
    async run(ctx) {
      await expectDeploymentOutput(ctx.page, 'nixdockerbuild-assets', [
        'nixdockerbuild1 asset file opendeploy-e2e-asset.txt',
        'nixdockerbuild1 asset content opendeploy-e2e-asset.txt=hello-from-asset-page',
      ]);
    },
  },
  ...serviceAccountCases,
  ...accessEnforcementCases,
  {
    id: 'backup-storage-disabled',
    title: 'verify backup storage disabled',
    description: 'Confirms large assets initially use primary-local storage because Backup is disabled.',
    requires: ['worker-enrolled'],
    async run(ctx) {
      await expectBackupStorageDisabled(ctx.page);
    },
  },
  {
    id: 'pre-migration-large-assets-generated',
    title: 'generate pre-migration large assets',
    description: 'Generates three distinct deterministic large assets and records their SHA-256 digests.',
    requires: ['backup-storage-disabled'],
    async run(ctx) {
      ctx.preMigrationLargeAssets = PRE_MIGRATION_LARGE_ASSETS.map(generateLargeAsset);
    },
  },
  {
    id: 'pre-migration-large-assets-uploaded',
    title: 'upload pre-migration large assets',
    description: 'Uploads several large assets while Backup is disabled so they are stored locally.',
    requires: ['pre-migration-large-assets-generated'],
    async run(ctx) {
      for (const asset of ctx.preMigrationLargeAssets) {
        await uploadAsset(ctx.page, {
          key: asset.key,
          content: asset.content,
          fileName: asset.key,
        });
      }
    },
  },
  {
    id: 'local-large-asset-deployment-created',
    title: 'create local large asset deployment',
    description: 'Creates a deployment that consumes one large asset while the primary stores content on its disk.',
    requires: ['pre-migration-large-assets-uploaded'],
    async run(ctx) {
      await createLargeAssetDeployment(ctx.page, {
        name: 'largeassetlocal',
        asset: ctx.preMigrationLargeAssets[0],
      });
    },
  },
  {
    id: 'local-large-asset-output-verified',
    title: 'verify local large asset output',
    description: 'Verifies the deployment reads the locally stored asset.',
    requires: ['local-large-asset-deployment-created'],
    async run(ctx) {
      await expectLargeAssetDeploymentOutput(ctx.page, {
        name: 'largeassetlocal',
        asset: ctx.preMigrationLargeAssets[0],
      });
    },
  },
  {
    id: 'large-asset-storage-configured',
    title: 'configure large asset backup',
    description: 'Enables Backup with the asset prefix in the backup bucket and waits for the write log to be in sync. Content the primary already holds stays on its disk: the Rust primary moves none.',
    requires: ['local-large-asset-output-verified'],
    async run(ctx) {
      await configureLargeAssetStorage(ctx.page);
    },
  },
  ...archiveEnableCases,
  {
    id: 'migrated-large-asset-deployment-created',
    title: 'create migrated large asset deployment',
    description: 'Creates a fresh deployment using an asset uploaded before the bucket became the store.',
    requires: ['large-asset-storage-configured'],
    async run(ctx) {
      await createLargeAssetDeployment(ctx.page, {
        name: 'largeassetmigrated',
        asset: ctx.preMigrationLargeAssets[1],
      });
    },
  },
  {
    id: 'migrated-large-asset-output-verified',
    title: 'verify migrated large asset output',
    description: 'Verifies a fresh deployment reads the asset the primary still holds on its disk.',
    requires: ['migrated-large-asset-deployment-created'],
    async run(ctx) {
      await expectLargeAssetDeploymentOutput(ctx.page, {
        name: 'largeassetmigrated',
        asset: ctx.preMigrationLargeAssets[1],
      });
    },
  },
  {
    id: 'post-migration-large-asset-uploaded',
    title: 'upload post-migration large asset',
    description: 'Creates and uploads a new large asset while the bucket is the store.',
    requires: ['migrated-large-asset-output-verified'],
    async run(ctx) {
      ctx.postMigrationLargeAsset = generateLargeAsset(POST_MIGRATION_LARGE_ASSET);
      await uploadAsset(ctx.page, {
        key: ctx.postMigrationLargeAsset.key,
        content: ctx.postMigrationLargeAsset.content,
        fileName: ctx.postMigrationLargeAsset.key,
      });
    },
  },
  {
    id: 'post-migration-large-asset-deployment-created',
    title: 'create post-migration large asset deployment',
    description: 'Creates a deployment using the large asset uploaded to the bucket.',
    requires: ['post-migration-large-asset-uploaded'],
    async run(ctx) {
      await createLargeAssetDeployment(ctx.page, {
        name: 'largeassets3',
        asset: ctx.postMigrationLargeAsset,
      });
    },
  },
  {
    id: 'post-migration-large-asset-output-verified',
    title: 'verify post-migration large asset output',
    description: 'Verifies the asset the bucket holds is available to deployments.',
    requires: ['post-migration-large-asset-deployment-created'],
    async run(ctx) {
      await expectLargeAssetDeploymentOutput(ctx.page, {
        name: 'largeassets3',
        asset: ctx.postMigrationLargeAsset,
      });
    },
  },
  {
    id: 'crashing-nix-docker-deployment',
    title: 'create crashing nix docker deployment',
    description: 'Creates a crashing deployment and verifies restart/output behavior.',
    requires: ['worker-enrolled'],
    async run(ctx) {
      await createNixDockerCrasherDeployment(ctx.page);
    },
  },
  {
    id: 'non-root-container-user',
    title: 'run a container as a non-root user',
    description: 'A user name the image does not have is reported as a failed start; a numeric user starts, and the orchestrator checks the volume owner on the node afterwards.',
    requires: ['crashing-nix-docker-deployment'],
    async run(ctx) {
      await runContainerAsNonRootUser(ctx.page);
    },
  },
  {
    id: 'node-profile-applied',
    title: 'apply a node profile with SSH keys to worker-1',
    description: 'Writes an Exact node profile with no password as code: a group with a test key for the account Lima signs in as and for an account the machine does not have, a group with the key Lima signs in with for the first account, and passwordless sudo for both; sets it on worker-1 and waits until the node applied it and states the missing account; the orchestrator signs in with the test key afterwards.',
    requires: ['worker-enrolled'],
    async run(ctx) {
      const user = requiredEnv('OPD_NODE_PROFILE_USER');
      const testKey = requiredEnv('OPD_NODE_PROFILE_TEST_KEY');
      await applyNodeProfile(ctx.page, {
        name: 'e2e-ssh',
        machine: 'worker-1',
        groups: [
          {users: [user, 'e2e-nobody'], keys: [testKey]},
          {users: [user], keys: [requiredEnv('OPD_NODE_PROFILE_LIMA_KEY')]},
        ],
        sudo: [user, 'e2e-nobody'],
        missing: ['e2e-nobody'],
      });
    },
  },
  {
    id: 'postgres-user-secret-created',
    title: 'create postgres user secret',
    description: 'Creates the Postgres username secret.',
    requires: ['passkey-login'],
    async run(ctx) {
      await createSecret(ctx.page, {
        name: 'postgres',
        value: 'postgres',
      });
    },
  },
  {
    id: 'postgres-password-secret-created',
    title: 'create postgres password secret',
    description: 'Creates the Postgres password secret.',
    requires: ['passkey-login'],
    async run(ctx) {
      await createSecret(ctx.page, {
        name: 'postgrespass',
        value: 'postgrespass',
      });
    },
  },
  {
    id: 'opendeploy-agents-upgraded',
    title: 'upgrade opendeploy agents',
    description: 'Moves the worker release and the proxy release of the remote nodes together, keeping the primary on its initial release.',
    requires: ['nix-docker-virtual-network', 'virtual-network-rollover', 'virtual-port-forwarding', 'tls-ingress-route-restored', 'https-routes-restored', 'protostream-routes-added', 'wsecho-route-added'],
    async run(ctx) {
      const virtualWorkloads = [
        {name: 'nixdockerbuild-virtual', machine: 'worker-1'},
        {name: 'rollover-virtual', machine: 'worker-1'},
        {name: 'port-forward-virtual', machine: 'worker-1'},
        {name: 'tls-ingress-one', machine: 'worker-2'},
        {name: 'tls-ingress-two', machine: 'worker-2'},
        {name: 'tls-ingress-three', machine: 'worker-2'},
        {name: 'https-echo-root', machine: 'worker-2'},
        {name: 'https-echo-api', machine: 'worker-2'},
        {name: 'protostream', machine: 'worker-2'},
        {name: 'wsecho', machine: 'worker-2'},
      ];
      const restartCounts = new Map();
      for (const workload of virtualWorkloads) {
        restartCounts.set(workload.name, await deploymentRestartCount(ctx.page, workload));
      }
      await upgradeOpenDeployAgents(ctx.page, {
        version: requiredEnv('OPD_UPGRADE_VERSION'),
        afterWorkerUpgrade: async workerName => {
          for (const workload of virtualWorkloads.filter(item => item.machine === workerName)) {
            await expectDeploymentRunning(ctx.page, workload);
            await expectDeploymentRestartCount(ctx.page, {...workload, count: restartCounts.get(workload.name)});
          }
          if (workerName === 'worker-2') {
            await expectTLSPassthroughRoutes();
            await expectHTTPSIngressRoutes();
            await expectProtoStreamRoutes();
            await expectWebSocketRoute();
          }
        },
        afterUpgrade: async () => {
          await expectNodeSoftware(ctx.page, {machine: 'primary', version: requiredEnv('OPD_INSTALL_VERSION')});
          for (const machine of ['worker-1', 'worker-2']) {
            await expectNodeSoftware(ctx.page, {machine, version: requiredEnv('OPD_UPGRADE_VERSION')});
          }
          await expectTLSPassthroughRoutes();
          await expectHTTPSIngressRoutes();
          await expectProtoStreamRoutes();
          await expectWebSocketRoute();
        },
      });
    },
  },
  ...serviceAccountAfterUpgradeCases,
  ...metricsAfterUpgradeCases,
  {
    id: 'postgres-deployment-created',
    title: 'create virtual-network postgres deployment',
    description: 'Creates and verifies a Postgres container image deployment on the virtual network.',
    requires: ['worker-enrolled', 'postgres-user-secret-created', 'postgres-password-secret-created'],
    async run(ctx) {
      await createPostgresDeployment(ctx.page);
    },
  },
  {
    id: 'postgres-client-deployment-created',
    title: 'verify cross-deployment virtual networking',
    description: 'Connects a virtual-network client to Postgres through internal DNS and verifies writes and reads.',
    requires: ['postgres-deployment-created'],
    async run(ctx) {
      await createPostgresClientDeployment(ctx.page);
    },
  },
  {
    id: 'postgres-cross-node-client-deployment-created',
    title: 'verify cross-node virtual networking',
    description: 'Connects a worker-2 virtual-network client to Postgres on worker-1 through its stable virtual address and verifies writes and reads.',
    requires: ['postgres-client-deployment-created', 'worker-2-enrolled'],
    async run(ctx) {
      await createPostgresClientDeployment(ctx.page, {
        name: 'postgresclient-worker-2',
        machine: 'worker-2',
        postgresHost: {type: 'address', name: 'postgres18'},
      });
    },
  },
  {
    id: 'postgres-address-client-deployment-created',
    title: 'verify direct virtual address reference',
    description: 'Connects a second virtual-network client to Postgres through an Address-typed environment variable.',
    requires: ['postgres-cross-node-client-deployment-created'],
    async run(ctx) {
      await createPostgresClientDeployment(ctx.page, {
        name: 'postgresclient-address',
        postgresHost: {type: 'address', name: 'postgres18'},
      });
    },
  },
  {
    id: 'backup-restore-state-prepared',
    title: 'prepare backup restore state',
    description: 'Optionally writes backup/restore state for the restore harness extension.',
    requires: ['large-asset-storage-configured'],
    when() {
      return process.env.OPD_BACKUP_RESTORE === 'true';
    },
    async run(ctx) {
      await runBackupRestoreSetup(ctx.page);
    },
  },
  {
    id: 'opendeploy-net-upgraded-on-worker-1',
    title: 'upgrade the proxy on worker-1 alone',
    description: 'Moves the proxy of worker-1 to a second release, keeps its worker release and verifies its virtual-network containers remain running.',
    requires: ['postgres-address-client-deployment-created', 'postgres-cross-node-client-deployment-created'],
    async run(ctx) {
      const virtualWorkloads = ['nixdockerbuild-virtual', 'rollover-virtual', 'port-forward-virtual', 'postgres18', 'postgresclient', 'postgresclient-address'];
      const restartCounts = new Map();
      for (const name of virtualWorkloads) {
        restartCounts.set(name, await deploymentRestartCount(ctx.page, {name, machine: 'worker-1'}));
      }
      await upgradeNodeSoftware(ctx.page, {version: 'keep', proxy: 'v1.0.1', machines: ['worker-1']});
      await expectNodeSoftware(ctx.page, {machine: 'worker-1', version: requiredEnv('OPD_UPGRADE_VERSION'), proxy: 'v1.0.1'});
      for (const name of virtualWorkloads) {
        await expectDeploymentRunning(ctx.page, {name, machine: 'worker-1'});
        await expectDeploymentRestartCount(ctx.page, {name, machine: 'worker-1', count: restartCounts.get(name)});
      }
      await expectDeploymentRunning(ctx.page, {name: 'postgresclient-worker-2', machine: 'worker-2'});
    },
  },
  {
    id: 'opendeploy-worker-upgraded-on-worker-1',
    title: 'upgrade the worker release on worker-1 alone',
    description: 'Moves the agent and reconciler of worker-1 to a third release, keeps its proxy release and verifies its virtual-network containers remain running.',
    requires: ['opendeploy-net-upgraded-on-worker-1'],
    async run(ctx) {
      const virtualWorkloads = ['nixdockerbuild-virtual', 'rollover-virtual', 'port-forward-virtual', 'postgres18', 'postgresclient', 'postgresclient-address'];
      const restartCounts = new Map();
      for (const name of virtualWorkloads) {
        restartCounts.set(name, await deploymentRestartCount(ctx.page, {name, machine: 'worker-1'}));
      }
      await upgradeNodeSoftware(ctx.page, {version: 'v1.0.2', proxy: 'keep', machines: ['worker-1']});
      await expectNodeSoftware(ctx.page, {machine: 'worker-1', version: 'v1.0.2', proxy: 'v1.0.1'});
      for (const name of virtualWorkloads) {
        await expectDeploymentRunning(ctx.page, {name, machine: 'worker-1'});
        await expectDeploymentRestartCount(ctx.page, {name, machine: 'worker-1', count: restartCounts.get(name)});
      }
      await expectDeploymentRunning(ctx.page, {name: 'postgresclient-worker-2', machine: 'worker-2'});
    },
  },
  ...pgBackRestCases,
  ...archiveVerifyCases,
  {
    id: 'opendeploy-primary-upgraded',
    title: 'upgrade the primary from the Nodes page',
    description: 'Moves the node that hosts the cluster to a release its directory does not hold, which it reads from the published releases, and verifies the node runs it after the restart.',
    requires: ['opendeploy-worker-upgraded-on-worker-1'],
    async run(ctx) {
      await upgradeNodeSoftware(ctx.page, {version: 'v1.0.2', proxy: 'keep', machines: ['primary']});
      // A node that never stated a proxy runs the proxy of its own release.
      await expectNodeSoftware(ctx.page, {machine: 'primary', version: 'v1.0.2', proxy: 'v1.0.2'});
      await expectDeploymentRunning(ctx.page, {name: 'postgresclient-worker-2', machine: 'worker-2'});
    },
  },
];

import {Buffer} from 'node:buffer';
import {
  createNixDockerDeployment,
  createSecret,
  expectNodeHostAddresses,
  httpsRouteBlock,
  NETWORKING_VIRTUAL,
  REFUSED_BY_A_LAW,
  setDeploymentHttpsRoutes,
} from '../helpers/ui.js';
import {expectHTTPSEcho, expectHTTPSIngressUnavailable, ingressCertificateBundle} from '../helpers/httpsClient.js';

// The listen addresses of an ingress decide which host addresses of the
// placement node publish its hostname. The cases run on worker-1, whose 443
// publish set they own entirely: on worker-2 every other HTTPS and
// passthrough hostname publishes 443 on every address, and all ingresses
// that share a port on a node state the same addresses. The worker-1 tunnel
// dials the VM's own address, which is what a literal address names.

const FLAKE = 'testexamples/httpecho/flake.nix';
const LISTEN_HOST = 'listen.ingress.opendeploy.test';
const CERT_SECRET = 'e2e.tls.ingress.listen';
const NAME = 'listen-echo';
const WORKER = 'worker-1';
const PRIMARY_LOADGEN = 'loadgen-primary';

function requiredEnv(name) {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is required`);
  return value;
}

const worker1Address = () => requiredEnv('OPD_WORKER_1_INGRESS_ADDRESS');
const primaryAddress = () => requiredEnv('OPD_FILTERED_PORT_CLIENT_IP');
const route = (addresses = '') => httpsRouteBlock({hostname: LISTEN_HOST, containerPort: 8080, cert: {secret: CERT_SECRET}, addresses});

async function expectListenRouteServes() {
  await expectHTTPSEcho(LISTEN_HOST, '/hello', {backend: 'listen', path: '/hello'}, {
    certificateBundle: ingressCertificateBundle('listen'),
    node: WORKER,
  });
}

export const ingressListenCases = [
  {
    id: 'ingress-listen-inventory-visible',
    title: 'verify node host address inventory',
    description: 'Confirms the Machines page lists the host addresses each node reported, which is what listen selectors expand against.',
    requires: ['https-routes-restored', 'nix-docker-virtual-network', 'metrics-loadgen-primary-deployed'],
    async run(ctx) {
      await expectNodeHostAddresses(ctx.page, {machine: WORKER, contains: [worker1Address()]});
      await expectNodeHostAddresses(ctx.page, {machine: 'primary', contains: [primaryAddress()]});
    },
  },
  {
    id: 'ingress-listen-deployment-created',
    title: 'create listen echo deployment',
    description: 'Creates a virtual-network HTTP backend on worker-1 and confirms 443 there is dark before any route exists.',
    requires: ['ingress-listen-inventory-visible'],
    async run(ctx) {
      await createSecret(ctx.page, {name: CERT_SECRET, value: Buffer.from(ingressCertificateBundle('listen'), 'base64').toString('utf8')});
      await createNixDockerDeployment(ctx.page, {
        name: NAME,
        machine: WORKER,
        flake: FLAKE,
        networkingMode: NETWORKING_VIRTUAL,
        env: {OPENDEPLOY_HTTP_BACKEND: 'listen'},
        expectedEnv: {},
      });
      await expectHTTPSIngressUnavailable(LISTEN_HOST, {node: WORKER, timeout: 30_000});
    },
  },
  {
    id: 'ingress-listen-literal-serves',
    title: 'verify a literal listen address serves',
    description: 'Publishes the hostname on worker-1 at its own address only and confirms it serves there.',
    requires: ['ingress-listen-deployment-created'],
    async run(ctx) {
      await setDeploymentHttpsRoutes(ctx.page, {name: NAME, machine: WORKER, routes: [route(worker1Address())]});
      await expectListenRouteServes();
    },
  },
  {
    id: 'ingress-listen-unmatched-literal-dark',
    title: 'verify an unmatched listen address publishes nothing',
    description: 'Restricts the hostname to an address worker-1 does not have and confirms 443 at the node address is no longer forwarded to netproxy.',
    requires: ['ingress-listen-literal-serves'],
    async run(ctx) {
      await setDeploymentHttpsRoutes(ctx.page, {name: NAME, machine: WORKER, routes: [route('198.51.100.7')]});
      await expectHTTPSIngressUnavailable(LISTEN_HOST, {node: WORKER, timeout: 60_000});
    },
  },
  {
    id: 'ingress-listen-default-serves',
    title: 'verify the default listen serves',
    description: 'Drops the addresses so the hostname publishes on every address of worker-1 and confirms it serves.',
    requires: ['ingress-listen-unmatched-literal-dark'],
    async run(ctx) {
      await setDeploymentHttpsRoutes(ctx.page, {name: NAME, machine: WORKER, routes: [route()]});
      await expectListenRouteServes();
    },
  },
  {
    id: 'ingress-listen-hostname-held',
    title: 'verify a published hostname is refused to a second deployment',
    description: 'Confirms a second deployment on worker-1 cannot publish the hostname the first one holds, at any address.',
    requires: ['ingress-listen-default-serves'],
    async run(ctx) {
      await setDeploymentHttpsRoutes(ctx.page, {
        name: 'nixdockerbuild-virtual',
        machine: WORKER,
        routes: [route(worker1Address())],
        expectError: REFUSED_BY_A_LAW,
      });
    },
  },
  {
    id: 'ingress-listen-primary-reservation',
    title: 'verify the primary Web UI listener is a reserved claim',
    description: 'The Web UI binds :443 on every address of the primary, so an HTTPS hostname there is refused whether it names the primary address or keeps the default listen.',
    requires: ['ingress-listen-hostname-held'],
    async run(ctx) {
      const reserved = httpsRouteBlock({hostname: 'reserved.ingress.opendeploy.test', containerPort: 8080, cert: {secret: CERT_SECRET}});
      for (const addresses of [primaryAddress(), '']) {
        await setDeploymentHttpsRoutes(ctx.page, {
          name: PRIMARY_LOADGEN,
          machine: 'primary',
          routes: [{...reserved, addresses}],
          expectError: REFUSED_BY_A_LAW,
        });
      }
    },
  },
];

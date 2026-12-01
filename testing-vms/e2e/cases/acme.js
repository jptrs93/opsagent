import {
  createNixDockerDeployment,
  expectDeploymentAcmeStatus,
  httpsRouteBlock,
  NETWORKING_VIRTUAL,
  setDeploymentHttpsRoutes,
} from '../helpers/ui.js';
import {expectHTTPSEcho} from '../helpers/httpsClient.js';

// The orchestrator runs an ACME test CA on the repo mirror VM and points
// every node at it. The CA validates these two hostnames at worker-2 over
// the network and signs with the harness CA, so the HTTPS client verifies
// the certificates a node obtains.
const FLAKE = 'testexamples/httpecho/flake.nix';
const HTTP_HOST = 'acme-http.ingress.opendeploy.test';
const ALPN_HOST = 'acme-alpn.ingress.opendeploy.test';
const ISSUANCE_TIMEOUT = 240_000;

export const acmeCases = [
  {
    id: 'acme-echo-deployment-created',
    title: 'create the ACME echo deployment',
    description: 'Creates a virtual-network HTTP backend on worker-2 for the hostnames that get ACME certificates.',
    requires: ['https-routes-restored'],
    async run(ctx) {
      await createNixDockerDeployment(ctx.page, {
        name: 'acme-echo',
        machine: 'worker-2',
        flake: FLAKE,
        networkingMode: NETWORKING_VIRTUAL,
        env: {OPENDEPLOY_HTTP_BACKEND: 'acme'},
        expectedEnv: {},
      });
    },
  },
  {
    id: 'acme-routes-added',
    title: 'add routes with ACME certificates',
    description: 'Adds one HTTPS route that takes the default HTTP-01 challenge and one that states TLS-ALPN-01.',
    requires: ['acme-echo-deployment-created'],
    async run(ctx) {
      await setDeploymentHttpsRoutes(ctx.page, {
        name: 'acme-echo',
        routes: [
          httpsRouteBlock({hostname: HTTP_HOST, containerPort: 8080, cert: 'acme()'}),
          httpsRouteBlock({hostname: ALPN_HOST, containerPort: 8080, cert: 'acme("tls-alpn-01")'}),
        ],
      });
    },
  },
  {
    id: 'acme-http-01-certificate-served',
    title: 'verify the HTTP-01 certificate is served',
    description: 'The node orders a certificate, answers the challenge on port 80, and serves the hostname with a chain the test CA signed.',
    requires: ['acme-routes-added'],
    async run() {
      await expectHTTPSEcho(HTTP_HOST, '/hello', {backend: 'acme', path: '/hello'}, {timeout: ISSUANCE_TIMEOUT});
    },
  },
  {
    id: 'acme-tls-alpn-01-certificate-served',
    title: 'verify the TLS-ALPN-01 certificate is served',
    description: 'The node answers the challenge in the handshake on port 443 and serves the hostname with a chain the test CA signed.',
    requires: ['acme-routes-added'],
    async run() {
      await expectHTTPSEcho(ALPN_HOST, '/hello', {backend: 'acme', path: '/hello'}, {timeout: ISSUANCE_TIMEOUT});
    },
  },
  {
    id: 'acme-status-shown',
    title: 'verify the certificate status beside the routes',
    description: 'The networking pane of the deployment shows the expiry of the certificate of each hostname.',
    requires: ['acme-http-01-certificate-served', 'acme-tls-alpn-01-certificate-served'],
    async run(ctx) {
      await expectDeploymentAcmeStatus(ctx.page, {
        name: 'acme-echo',
        hostnames: [HTTP_HOST, ALPN_HOST],
        text: 'certificate valid until',
      });
    },
  },
];

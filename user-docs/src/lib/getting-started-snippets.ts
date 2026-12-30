export const buildBundle = `OPD_SELF_VERSION=0.1.0 rust/scripts/build-linux.sh`;

export const installPrimary = `sudo ./opendeploy-node install primary --origin https://primary.example.org \\
  --https 0.0.0.0:443 --cert /etc/tls/web-chain.pem --key /etc/tls/web-key.pem \\
  --cluster 0.0.0.0:9443 --underlay-address 192.0.2.10`;

export const installPrivate = `${installPrimary} \\
  --web-ca /etc/tls/web-ca.pem`;

export const createRoot = `./opendeploy-node root create --phrase-file root-phrase --bundle root-bundle`;

export const createSharedRoot = `# Each other signer, on a device of their own. Prints the signing key.
./opendeploy-node root key --new --phrase-file root-phrase

# You, with the signing keys of the other two signers
./opendeploy-node root create --phrase-file root-phrase --bundle root-bundle \\
  --signer REPLACE_WITH_KEY_OF_SIGNER_2 --signer REPLACE_WITH_KEY_OF_SIGNER_3 --threshold 2

# Each other signer in turn, on the bundle file
./opendeploy-node root sign-bundle root-bundle --phrase-file root-phrase`;

export const firstDeployment = `deployment {
  name  = "hello"
  space = space("global")

  container {
    source {
      remote_image {
        image = "docker.io/library/nginx:1.27"
      }
    }
  }

  network {
    ingress {
      port_forward {
        protocol       = "tcp"
        container_port = 80
        host_port      = 8081
      }
    }
  }

  scheduling {
    running = true
    dedicated_nodes {
      nodes = [node("primary")]
    }
  }
}
`;

export const checkIt = `curl http://your-machine:8081/
`;

export const changeIt = `image = "docker.io/library/nginx:1.28"
`;

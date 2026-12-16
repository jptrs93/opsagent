export const buildBundle = `OPD_SELF_VERSION=0.1.0 rust/scripts/build-linux.sh`;

export const installPrimary = `sudo ./opendeploy-node install primary --origin https://primary.example.org \\
  --https 0.0.0.0:443 --cert /etc/tls/web-chain.pem --key /etc/tls/web-key.pem \\
  --cluster 0.0.0.0:9443 --underlay-address 192.0.2.10`;

export const installPrivate = `${installPrimary} \\
  --web-ca /etc/tls/web-ca.pem`;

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

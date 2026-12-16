export const fullExample = `deployment {
  name  = "payments-api"          # immutable once created
  space = space("prod")           # the space the deployment belongs to

  container {
    source {
      # exactly one of remote_image or nix_image_build
      remote_image {
        image = "ghcr.io/acme/payments:1.4.2"   # repository:tag or repository@sha256:...
      }
      # nix_image_build {
      #   repo    = "github.com/acme/payments"   # git repository
      #   flake   = "nix/flake.nix"              # path to flake.nix inside the repository
      #   target  = ".#image"                    # flake output; default: the flake's default output
      #   version = "3f2a9c1e0b7d4f6a8c2e1d3b5a7f9c0e2d4b6a8c"   # full 40-character commit sha
      # }
    }

    process {
      user        = "1000"                          # uid or user name the process runs as
      command     = ["/bin/payments", "serve"]      # replaces the image entrypoint
      working_dir = "/srv"                          # replaces the image working directory
    }

    env_vars = {
      "LOG_LEVEL"   = "info"                                 # literal
      "DB_PASSWORD" = secret("prod", "db/password")          # latest version of the secret
      "DB_URL"      = plain_value("prod", "db/url", 3)       # pinned to version 3
      "RULES_FILE"  = asset("prod", "payments/rules.json")   # path of the asset inside the container
      "LEDGER_ADDR" = address("prod", "ledger")              # inbound address of another deployment
    }

    mounts = [
      mount(default_volume(), "/data"),                                            # persistent per-deployment volume
      mount(asset("prod", "payments/config.toml"), "/etc/payments/config.toml"),   # read-only file
      mount(deployment("prod", "ledger"), "/mnt/ledger", { read_only = true }),    # ledger's default volume
      mount(host_path("/srv/exports"), "/exports"),                                 # needs use_host_mounts
    ]

    resources {
      memory_bytes          = 2147483648   # memory reserved, which is also the limit; default: none
      cpu_millis            = 500          # CPU reserved, in thousandths of a CPU; default: none
      cpu_limit_millis      = 2000         # hard CPU limit; default: none
      # nvidia_gpus         = 1            # whole GPUs; needs strategy = "recreate"
      dev_shm_size_kb       = 65536        # /dev/shm size in KiB; default: the runtime's
      file_descriptor_limit = 8192         # open files; default 2048
    }

    upgrade {
      strategy                  = "rollover"   # or "recreate" (default)
      readiness_timeout_seconds = 120          # default 600; see upgrade
    }
  }

  network {
    # mode = "virtual" is the default; "host" needs use_host_network and allows no ingress
    ingress {
      https {
        hostname       = "api.example.com"
        container_port = 8080
        path_prefix    = "/v1"        # default "/"
        strip_prefix   = false        # default false
        backend        = "http1"      # or "h2c"; default "http1"
        cert           = acme()       # default; or acme("tls-alpn-01"), or secret("prod", "tls/api")
        listen {
          node    = scheduled_node()  # default; or any_node(); node("name") must be the scheduled node today
          address = any_address()     # default; or ipv4(), ipv6(), "203.0.113.10", ["..."]
        }
      }
      tls_passthrough {
        hostname       = "db.example.com"
        container_port = 5432
        host_port      = 5433         # default 443
      }
      port_forward {
        protocol       = "udp"        # "tcp" or "udp"
        container_port = 9000
        host_port      = 9000         # default: container_port
        allow          = ["198.51.100.0/24"]   # default: everyone
      }
    }
  }

  scheduling {
    running = true                     # false keeps the config but runs nothing
    dedicated_nodes {
      nodes = [node("worker-1")]       # exactly one node; immutable once created
    }
  }
}
`;

export const minimalExample = `deployment {
  name  = "echo"
  space = space("prod")

  container {
    source {
      remote_image {
        image = "docker.io/library/nginx:1.27"
      }
    }
  }

  scheduling {
    running = true
    dedicated_nodes {
      nodes = [node("worker-1")]
    }
  }
}
`;

export const listenExamples = `listen {}                                       # the scheduled node, every address
listen { address = ipv4() }                     # the scheduled node, IPv4 addresses only
listen { node = any_node() }                    # every node that can reach the backend
listen {
  node    = node("edge-1")
  address = ["203.0.113.10", "2001:db8::10"]
}
`;

export const deploymentType = `type Deployment root {
    id: u64
    name: DeploymentName
    space_id: Space.id
    spec: oneof {
        type ContainerSpec {
            container: type Container {
                source: oneof {
                    type NixImageBuild {
                        repo: NonEmptyString
                        flake: string
                        target: ?NixTarget
                        version: ?NixCommit
                    }
                    type RemoteImage {
                        image: NonEmptyString
                        version: ?NonEmptyString
                    }
                }
                runtime: type ContainerRuntime {
                    user: ?NonEmptyString
                    env_vars: map<EnvKey, oneof {
                        type LiteralEnv {
                            value: string
                        }
                        type SecretEnv {
                            secret: SecretRef
                        }
                        type PlainValueEnv {
                            plain_value: PlainValueRef
                        }
                        type AssetEnv {
                            asset: AssetRef
                        }
                        type AddressEnv {
                            deployment_id: Deployment.id
                            space_id: Space.id
                        }
                        type OwnAddressEnv {
                        }
                    }>
                    override_command: []string
                    override_working_dir: ?NonEmptyString
                    default_volume: oneof {
                        type NoVolume {
                        }
                        type DefaultPath {
                        }
                        type AtPath {
                            container_path: ContainerPath
                        }
                    }
                    cross_deployment_mounts: []type CrossDeploymentMount {
                        deployment_id: Deployment.id
                        container_path: ContainerPath
                        permission: FilePermission
                    }
                    host_mounts: []type HostMount {
                        host_path: HostPath
                        container_path: ContainerPath
                        permission: FilePermission
                    }
                    asset_mounts: []type AssetMount {
                        asset: AssetRef
                        container_path: ContainerPath
                        permission: FilePermission
                    }
                    dev_shm_size_bytes: ?PositiveU64
                    file_descriptor_limit: ?PositiveU32
                    resources: ?type ContainerResources {
                        memory_bytes: ?PositiveU64
                        cpu_millis: ?PositiveU32
                        cpu_limit_millis: ?PositiveU32
                        devices: []type DeviceRequest {
                            kind: DeviceKind
                            count: PositiveU32
                        }
                    }
                }
            }
            upgrade_strategy: oneof {
                type Recreate {
                }
                type Rollover {
                    readiness_signal: ?type ContainerReadinessSignal {
                        timeout_seconds: ?PositiveU32
                    }
                }
            }
            networking: type NetworkingConfig {
                mode: enum NetworkingMode { Virtual | Host }
                port_forwarding: []type PortForward {
                    protocol: enum PortForwardProtocol { Tcp | Udp }
                    host_port: Port
                    container_port: Port
                    ip_filter: []type IpFilter {
                        mode: enum IpFilterMode { Allow | Deny }
                        prefix: oneof { IPv4Prefix | IPv6Prefix }
                    }
                }
            }
            service_account: ?ServiceAccount.id
        }
    }
    scheduling: type Scheduling {
        running: bool
        placement: oneof {
            type DedicatedNodesScheduling {
                nodes: []Node.id
            }
        }
        restart_generation: u32
    }
    volume_id: ?u64
}

type IPv4Address {
    octets: [4]u8
}

type IPv6Address {
    octets: [16]u8
}

type IPv4Prefix {
    address: IPv4Address
    prefix_length: u8
}

type IPv6Prefix {
    address: IPv6Address
    prefix_length: u8
}

type SecretRef {
    secret_id: Secret.id
    version: PositiveU32
}

type PlainValueRef {
    plain_value_id: PlainValue.id
    version: PositiveU32
}

type AssetRef {
    asset_id: Asset.id
    version: PositiveU32
}

enum FilePermission { ReadWrite | ReadOnly | ReadExecute }

enum DeviceKind {
    NvidiaGpu
}
`;

export const gpuExample = `container {
  resources {
    memory_bytes = 34359738368   # 32 GiB
    cpu_millis   = 8000          # 8 CPUs
    nvidia_gpus  = 1
  }

  upgrade {
    strategy = "recreate"        # the default; a rollover is refused with a GPU
  }
}
`;

export const ingressType = `type Ingress root {
    id: u64
    hostname: Hostname
    listen: []type IngressListen {
        node: ?oneof { AnyNode | SpecificNode }
        addresses: []oneof { IPv4Prefix | IPv6Prefix }
    }
    config: oneof {
        type TlsPassthroughConfig {
            host_port: ?Port
            target: IngressTarget
        }
        type HttpsConfig {
            cert_source: ?oneof { AcmeCertSource | SecretCertSource }
            routes: []type HttpsRoute {
                path_prefix: string
                target: IngressTarget
                strip_prefix: bool
                backend_protocol: enum HttpBackendProtocol { H2c | Http1 }
                max_request_body_bytes: ?PositiveU64
                flush_interval_ms: ?PositiveU32
            }
        }
    }
}

type IngressTarget {
    deployment_id: Deployment.id
    container_port: Port
}

type SpecificNode { node_id: Node.id }
type AnyNode {}
type AcmeCertSource { challenge: enum AcmeChallenge { Http01 | TlsAlpn01 } }
type SecretCertSource { secret: SecretRef }`;

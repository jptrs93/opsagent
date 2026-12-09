import "entities/core"

// The file the node writes for its netproxy. The format outlives an agent upgrade, so every tag is kept.
type WorkerLocalNetState@M {
    seq@1: i64
    ula_prefix@2: [6]u8
    node_identifier@3: string
    dns_services@4: []type WorkerDnsService {
        name@1: string
        environment@2: string
        endpoints@3: []type Endpoint {
            reserve @3, @5
            ordinal@1: u32
            address@2: core.IPv6Address
            // the writer sets Ready; the netproxy resolves no other state
            state@4: enum EndpointState {
                Ready@1
                Draining@2
                Down@3
            }
        }
    }
    upstream_resolvers@5: []string
    ingress@6: []type NetIngress {
        // says which of the two bodies is set
        kind@1: enum IngressKind {
            TlsPassthrough@1
            Https@2
        }
        hostname@2: string
        tls_passthrough@3: ?type TlsPassthroughNetIngress {
            host_port@1: core.Port
            backends@2: []IngressBackend
        }
        https@4: ?type HttpsNetIngress {
            path_prefix@1: string
            strip_prefix@2: bool
            backend_protocol@3: core.Deployment.DeploymentSpec.NetworkingConfig.Ingress.HttpsConfig.HttpBackendProtocol
            max_request_body_bytes@4: ?core.PositiveU64
            flush_interval_ms@5: ?core.PositiveU32
            cert_id@6: string
            backends@7: []IngressBackend
        }
    }
    acme_challenges@7: []type AcmeHttpChallenge {
        token@1: string
        key_authorization@2: string
        hostname@3: string
    }
}

type IngressBackend {
    address@1: core.IPv6Address
    port@2: core.Port
}

// The certificate file beside WorkerLocalNetState.
type CertBundle {
    seq@1: i64
    certs@2: []type CertBundleEntry {
        cert_id@1: string
        pem@2: []u8
    }
}

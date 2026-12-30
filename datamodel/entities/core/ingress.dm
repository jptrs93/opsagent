/// One publication per hostname, independent of deployment versions.
/// The targets determine the space. All routes currently name one
/// deployment. Retargeting within the same space leaves the publication
/// ID and hostname unchanged. The publication survives a restart or
/// stop of its deployment. Serving instances supply the backends.
type Ingress@R43 {
    id@1: u64 [key]
    hostname@2: Hostname
    /// Only placement nodes may listen. With no
    /// selectors NetProxy listens on all its addresses. A selector with
    /// no address prefixes also matches all addresses. Otherwise take
    /// the union of matching reported host addresses. With no match the
    /// node does not publish this hostname or qualify for its certificate.
    listen@3: []type IngressListen@C30 {
        node@1: ?oneof {
            type AnyNode {
            }@1
            type SpecificNode@C11 {
                node_id@1: Node.id
            }@2
        }
        addresses@2: []oneof { IPv4Prefix@1 | IPv6Prefix@2 }
        laws value {
            addresses_distinct@1 {
                prose "No entry of addresses is there twice."
            }
            placement_only@2 {
                forbid node is AnyNode
            }
        }
    }
    config@4: oneof {
        type TlsPassthroughConfig@C31 {
            /// Defaults to 443.
            host_port@1: ?Port
            target@2: IngressTarget
            laws value {
                host_port_not_reserved@1 {
                    forbid host_port == 53 || host_port == 80
                }
            }
        }@1
        type HttpsConfig@C32 {
            /// HTTPS claims ports 443 and 80.
            /// One source for the hostname. Defaults to ACME HTTP-01.
            cert_source@1: ?oneof {
                type AcmeCertSource {
                    challenge@1: enum AcmeChallenge { Http01@1 | TlsAlpn01@2 }
                }@1
                type SecretCertSource {
                    secret@1: SecretRef
                }@2
            }
            routes@2: []type HttpsRoute@C61 {
                path_prefix@1: string
                target@2: IngressTarget
                strip_prefix@3: bool
                backend_protocol@4: enum HttpBackendProtocol { H2c@1 | Http1@2 }
                max_request_body_bytes@5: ?PositiveU64
                flush_interval_ms@6: ?PositiveU32
                laws value {
                    path_prefix_normal@1 {
                        prose "path_prefix is /, or a clean absolute path with no trailing slash, query, fragment, backslash, white space or control character."
                    }
                }
            }
            laws value {
                routes_required@1 {
                    assert routes.len() >= 1
                }
                distinct_prefixes@2 {
                    assert all a in routes : (count b in routes where b.path_prefix == a.path_prefix) == 1
                }
                single_deployment@3 {
                    assert all a in routes : a.target.deployment_id == routes.first()?.target?.deployment_id
                }
            }
        }@2
    }
    laws instance {
        hostname_fixed@1 on update {
            immutable (hostname)
        }
        space_fixed@2 on update {
            prose "The space derived from the targets cannot change."
        }
    }
    laws entity {
        hostname_unique@3 {
            unique (hostname)
        }
    }
    laws global {
        local_listener@4 {
            prose "For dedicated placement a listener may omit its node selector or name the placement node. Dynamic placement omits the selector and uses the serving assignments. Recheck listener conflicts on promotion."
        }
        certificate_in_reach@5 {
            prose "The exact version of a pinned certificate secret exists in the target space or the default space."
        }
        existing_targets@6 on change {
            prose "Each target deployment exists before the write. A write cannot create a deployment and refer to it from an Ingress."
        }
        /// After destination NAT the current proxy cannot distinguish
        /// the original destination addresses of connections to one port.
        shared_port_selectors@7 {
            prose "All Ingress records claiming the same host port on a node must select the same address prefixes. Compare the combined prefix sets, ignoring order, repeated prefixes across selectors and whether the placement node is explicit. No selectors or a selector with no prefixes means all addresses. Comparing only the addresses that happen to match today is insufficient."
        }
    }
    laws access {
        view@1 {
            prose "Viewing an Ingress requires deployment.view on every target deployment."
        }
        manage@2 {
            prose "Creating, updating or deleting an Ingress requires deployment.view and deployment.manage_ingress on every deployment named before or after the write."
        }
        privileged_ports@3 {
            prose "A TLS passthrough port below 1024 other than 443 in the stored or proposed configuration requires deployment.use_privileged_ports on its deployment."
        }
        certificate@4 {
            prose "Creating or updating an Ingress requires secret.view on the certificate secret in the proposed configuration, even when its pin is unchanged."
        }
    }
}

type IngressTarget@C62 {
    deployment_id@1: Deployment.id
    container_port@2: Port
    laws global {
        virtual_target@1 {
            assert deployment_id->spec is ContainerSpec s && s.networking.mode == Virtual
        }
    }
}

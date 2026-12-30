//! Deployments, the versions they pin and the hostnames they publish.
use crate::{
    Result,
    convert::{Converter, create},
    history::DEPLOYMENT,
    schema::{self as old, core_entity::Value},
    source,
};
use datamodel::{
    block::{Mutation, MutationBody, MutationHeader, MutationKind},
    entities::core::*,
    operations::{Entity, EntityType},
};
use std::collections::BTreeMap;

pub(crate) const SECRET: u32 = 4;
pub(crate) const PLAIN_VALUE: u32 = 5;
pub(crate) const ASSET: u32 = 6;

/// Both models count content changes independently of changes to the
/// name. Record which source versions changed the content.
#[derive(Debug, Default)]
pub(crate) struct Pins {
    last: Vec<u8>,
    pub(crate) versions: Vec<u32>,
    /// The plain value of each pin.
    pub(crate) plain: Vec<String>,
    last_version: u32,
}

/// A hostname a deployment publishes, as the ingress of the new history.
#[derive(Debug, Clone)]
pub(crate) struct Publication {
    value: Ingress,
    version: u32,
}

/// A number of the source as the named case of the new enum. The source
/// has a case for no value, which no stored deployment may hold.
macro_rules! case {
    ($value:expr, $kind:ident { $($name:ident),+ $(,)? }) => {
        match old::$kind::try_from($value) {
            $(Ok(old::$kind::$name) => $kind::$name,)+
            _ => return Err(format!(concat!(stringify!($kind), " {}"), $value).into()),
        }
    };
}

fn nonzero(v: String) -> Option<String> {
    (!v.is_empty()).then_some(v)
}

fn slot<T: PartialEq>(list: &mut Vec<T>, item: T) -> u32 {
    let at = list
        .iter()
        .position(|held| *held == item)
        .unwrap_or_else(|| {
            list.push(item);
            list.len() - 1
        });
    at as u32
}

enum Prefix {
    V4(IPv4Prefix),
    V6(IPv6Prefix),
}

fn prefix(p: Option<old::IpPrefix>) -> Result<Prefix> {
    use old::ip_prefix::Value;
    Ok(
        match p.and_then(|p| p.value).ok_or("a prefix of no address")? {
            Value::Ipv4(p) => Prefix::V4(IPv4Prefix {
                address: IPv4Address {
                    octets: p.address.unwrap_or_default().octets.as_slice().try_into()?,
                },
                prefix_length: p.prefix_length.try_into()?,
            }),
            Value::Ipv6(p) => Prefix::V6(IPv6Prefix {
                address: IPv6Address {
                    octets: p.address.unwrap_or_default().octets.as_slice().try_into()?,
                },
                prefix_length: p.prefix_length.try_into()?,
            }),
        },
    )
}

fn permission(p: i32) -> Result<FilePermission> {
    Ok(case!(
        p,
        FilePermission {
            ReadWrite,
            ReadOnly,
            ReadExecute
        }
    ))
}

impl Converter<'_> {
    /// Note the content of a version, for the pins of later deployments.
    pub(crate) fn index(&mut self, m: &source::Mutation) {
        let (content, plain) = match &m.value {
            Some(Value::Secret(v)) => {
                use prost::Message;
                (v.sealed.clone().unwrap_or_default().encode_to_vec(), None)
            }
            Some(Value::PlainValue(v)) => (v.value.clone().into_bytes(), Some(&v.value)),
            Some(Value::Asset(v)) => {
                let mut content = v.storage_key.clone().into_bytes();
                content.extend(v.size_bytes.to_be_bytes());
                content.extend(&v.sha256);
                (content, None)
            }
            _ => return,
        };
        let pins = self.pins.entry((m.entity_type, m.entity_id)).or_default();
        pins.last_version = m.version;
        if pins.versions.is_empty() || content != pins.last {
            pins.versions.push(m.version);
            pins.last = content;
            pins.plain.extend(plain.cloned());
        }
    }

    fn pin(&mut self, t: u32, id: u64, n: u32) -> Result<PositiveU32> {
        let pins = self.pins.get(&(t, id));
        // Some compacted assets hold repeated versions of the one content
        // that survived, and old deployments pin those numbers.
        if t == ASSET && pins.is_some_and(|p| p.versions.len() == 1 && n > 1 && n <= p.last_version)
        {
            self.report.repeated_asset_pins += 1;
            return Ok(PositiveU32(1));
        }
        match pins.and_then(|p| p.versions.get((n as usize).wrapping_sub(1))) {
            Some(_) => Ok(PositiveU32(n)),
            None => Err(format!("missing pin for type {t} id {id} version {n}").into()),
        }
    }

    pub(crate) fn secret(&mut self, r: old::SecretRef) -> Result<SecretRef> {
        Ok(SecretRef {
            secret_id: r.secret_id,
            version: self.pin(SECRET, r.secret_id, r.version)?,
        })
    }

    /// The secret a deployment names, which is a secret of its space.
    fn workload_secret(&mut self, r: old::SecretRef) -> Result<SecretRef> {
        assert!(!self.setting_secrets.system.contains(&r.secret_id));
        self.secret(r)
    }

    pub(crate) fn plain(&mut self, r: old::PlainValueRef) -> Result<PlainValueRef> {
        Ok(PlainValueRef {
            plain_value_id: r.plain_value_id,
            version: self.pin(PLAIN_VALUE, r.plain_value_id, r.version)?,
        })
    }

    fn asset_ref(&mut self, r: old::AssetRef) -> Result<AssetRef> {
        Ok(AssetRef {
            asset_id: r.asset_id,
            version: self.pin(ASSET, r.asset_id, r.version)?,
        })
    }

    /// Whether the new history holds the entity. A reference to one it
    /// leaves out is stripped.
    fn names(&mut self, t: u32, id: u64) -> bool {
        if !self.history.dropped((t, id)) {
            return true;
        }
        self.report.stripped_references += 1;
        self.last_stripped = (t, id);
        false
    }

    /// Refuses a deployment version that lost a reference while it is the
    /// version at the cut or the version of an instance that has not ended.
    pub(crate) fn strict(&mut self, id: u64, version: u32) -> Result<()> {
        if self.stripped == self.report.stripped_references {
            return Ok(());
        }
        self.stripped = self.report.stripped_references;
        let last = self.history.last((DEPLOYMENT, id));
        let pinned = self.history.pinned(id, version);
        if Some(version) != last && !pinned {
            return Ok(());
        }
        let (t, named) = self.last_stripped;
        Err(format!(
            "deployment {id} version {version} is in use (final version {last:?}, pinned {pinned}) and names type {t} id {named}, which the source deleted"
        )
        .into())
    }

    pub(crate) fn deployment(&mut self, id: u64, d: old::Deployment) -> Result<LogicalDeployment> {
        use old::{
            container_source::Value as Source, env_var::Value as Env, workload::Value as Workload,
        };
        let spec = d.spec.ok_or("a deployment of no spec")?;
        let Some(Workload::Container(source)) = spec.workload.and_then(|w| w.value) else {
            return Err("unsupported workload".into());
        };
        let scheduling = d.scheduling.ok_or("a deployment of no scheduling")?;
        let Some(old::placement::Value::DedicatedNodes(nodes)) =
            scheduling.placement.and_then(|p| p.value)
        else {
            return Err("unsupported placement".into());
        };
        let networking = spec.networking.unwrap_or_default();
        let version = nonzero(source.version);
        let v = source.runtime.unwrap_or_default();
        let mut deps = DeploymentDependencies {
            secrets: vec![],
            plain_values: vec![],
            assets: vec![],
            addresses: vec![],
            volumes: vec![],
        };
        let mut env_vars = BTreeMap::new();
        for (key, e) in v.env_vars.into_iter().collect::<BTreeMap<_, _>>() {
            let env = match e.value.ok_or("an environment variable of no value")? {
                Env::Literal(l) => {
                    ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv { value: l.value })
                }
                Env::Secret(s) => {
                    let r = s.secret.ok_or("an environment variable of no secret")?;
                    if !self.names(SECRET, r.secret_id) {
                        continue;
                    }
                    ContainerRuntimeEnvVars::SecretEnv(SecretEnv {
                        secret_index: slot(&mut deps.secrets, self.workload_secret(r)?),
                    })
                }
                Env::PlainValue(p) => {
                    let r = p
                        .plain_value
                        .ok_or("an environment variable of no plain value")?;
                    if !self.names(PLAIN_VALUE, r.plain_value_id) {
                        continue;
                    }
                    ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                        plain_value_index: slot(&mut deps.plain_values, self.plain(r)?),
                    })
                }
                Env::Asset(a) => {
                    let r = a.asset.ok_or("an environment variable of no asset")?;
                    if !self.names(ASSET, r.asset_id) {
                        continue;
                    }
                    ContainerRuntimeEnvVars::AssetEnv(AssetEnv {
                        asset_index: slot(&mut deps.assets, self.asset_ref(r)?),
                    })
                }
                Env::Address(a) if a.deployment_id == id => {
                    ContainerRuntimeEnvVars::OwnAddressEnv(OwnAddressEnv {})
                }
                Env::Address(a) => {
                    if !self.names(DEPLOYMENT, a.deployment_id) {
                        continue;
                    }
                    ContainerRuntimeEnvVars::AddressEnv(AddressEnv {
                        address_index: slot(
                            &mut deps.addresses,
                            DeploymentAddress {
                                deployment_id: a.deployment_id,
                                space_id: SpaceNumber(a.space_id),
                            },
                        ),
                    })
                }
            };
            env_vars.insert(EnvKey(key), env);
        }
        let mut asset_mounts = vec![];
        for m in v.asset_mounts {
            let r = m.asset.ok_or("an asset mount of no asset")?;
            if !self.names(ASSET, r.asset_id) {
                continue;
            }
            asset_mounts.push(AssetMount {
                asset_index: slot(&mut deps.assets, self.asset_ref(r)?),
                container_path: ContainerPath(m.container_path),
                permission: permission(m.permission)?,
            });
        }
        let mut cross_deployment_mounts = vec![];
        for m in v.cross_deployment_mounts {
            if !self.names(DEPLOYMENT, m.deployment_id) {
                continue;
            }
            cross_deployment_mounts.push(CrossDeploymentMount {
                volume_index: slot(
                    &mut deps.volumes,
                    DeploymentVolume {
                        deployment_id: m.deployment_id,
                    },
                ),
                container_path: ContainerPath(m.container_path),
                permission: permission(m.permission)?,
            });
        }
        let host_mounts = v
            .mounts
            .into_iter()
            .map(|m| {
                Ok(HostMount {
                    host_path: HostPath(m.host_path),
                    container_path: ContainerPath(m.container_path),
                    permission: permission(m.permission)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let volume = v.default_volume.unwrap_or_default();
        let runtime = ContainerRuntime {
            user: nonzero(v.user).map(NonEmptyString),
            env_vars,
            override_command: v.override_command,
            override_working_dir: nonzero(v.override_working_dir).map(NonEmptyString),
            default_volume: if volume.disabled {
                ContainerRuntimeDefaultVolume::NoVolume(NoVolume {})
            } else if volume.container_path.is_empty() {
                ContainerRuntimeDefaultVolume::DefaultPath(DefaultPath {})
            } else {
                ContainerRuntimeDefaultVolume::AtPath(AtPath {
                    container_path: ContainerPath(volume.container_path),
                })
            },
            cross_deployment_mounts,
            host_mounts,
            asset_mounts,
            dev_shm_size_bytes: v
                .dev_shm_size_kb
                .map(|kb| PositiveU64(u64::from(kb) * 1024)),
            file_descriptor_limit: v.file_descriptor_limit.map(PositiveU32),
            resources: match v.resources {
                Some(r) => Some(ContainerResources {
                    memory_bytes: r.memory_bytes.map(PositiveU64),
                    cpu_millis: r.cpu_millis.map(PositiveU32),
                    cpu_limit_millis: r.cpu_limit_millis.map(PositiveU32),
                    devices: r
                        .devices
                        .into_iter()
                        .map(|d| {
                            Ok(DeviceRequest {
                                kind: case!(d.kind, DeviceKind { NvidiaGpu }),
                                count: PositiveU32(d.count),
                            })
                        })
                        .collect::<Result<_>>()?,
                }),
                None => None,
            },
        };
        let mut port_forwarding = vec![];
        for p in networking.port_forwarding {
            let mut ip_filter = vec![];
            for f in p.ip_filter {
                ip_filter.push(IpFilter {
                    mode: case!(f.mode, IpFilterMode { Allow, Deny }),
                    prefix: match prefix(f.prefix)? {
                        Prefix::V4(p) => IpFilterPrefix::IPv4Prefix(p),
                        Prefix::V6(p) => IpFilterPrefix::IPv6Prefix(p),
                    },
                });
            }
            port_forwarding.push(PortForward {
                protocol: case!(p.protocol, PortForwardProtocol { Tcp, Udp }),
                host_port: Port(p.host_port),
                container_port: Port(p.container_port),
                ip_filter,
            });
        }
        let uses_host_mounts = !runtime.host_mounts.is_empty();
        let input = match source.source.and_then(|s| s.value) {
            Some(Source::NixImageBuild(n)) => ContainerSource::NixImageBuild(NixImageBuild {
                repo: NonEmptyString(n.repo),
                flake: n.flake,
                target: nonzero(n.target).map(NixTarget),
                version: version.map(NixCommit),
            }),
            Some(Source::RemoteImage(image)) => ContainerSource::RemoteImage(RemoteImage {
                image: NonEmptyString(image.image),
                version: version.map(NonEmptyString),
            }),
            None => return Err("a container of no source".into()),
        };
        let origin = match &input {
            ContainerSource::NixImageBuild(v) => SourceOrigin::SourceRepository(SourceRepository {
                repo: v.repo.clone(),
            }),
            ContainerSource::RemoteImage(v) => SourceOrigin::SourceImage(SourceImage {
                image: v.image.clone(),
            }),
        };
        let source_id = self.sources.len() as u64 + 1;
        self.sources.push(datamodel::entities::core::Source {
            id: source_id,
            space_id: Some(SpaceNumber(d.space_id)),
            name: Label(format!("import-{source_id}")),
            available_to: vec![],
            origin,
            verification: SourceVerification::PinnedInput(PinnedInput {}),
            credential: None,
        });
        Ok(LogicalDeployment {
            id,
            name: DeploymentName(d.name),
            space_id: SpaceNumber(d.space_id),
            spec: DeploymentSpec::ContainerSpec(ContainerSpec {
                source_ref: SourceRef {
                    source_id,
                    version: PositiveU32(1),
                },
                artifact_sha256: None,
                input_signature: None,
                input_digest: ring::digest::digest(
                    &ring::digest::SHA256,
                    &datamodel::Record::encoded(&input),
                )
                .as_ref()
                .try_into()?,
                container: Container {
                    source: input,
                    runtime,
                },
                upgrade_strategy: match old::ContainerUpgradeStrategy::try_from(
                    source.upgrade_strategy,
                ) {
                    Ok(old::ContainerUpgradeStrategy::Rollover) => {
                        ContainerSpecUpgradeStrategy::Rollover(Rollover {
                            readiness_signal: source.readiness_signal.map(|s| {
                                ContainerReadinessSignal {
                                    timeout_seconds: s.timeout_seconds.map(PositiveU32),
                                }
                            }),
                        })
                    }
                    Ok(old::ContainerUpgradeStrategy::Recreate) => {
                        ContainerSpecUpgradeStrategy::Recreate(Recreate {})
                    }
                    _ => return Err("a container of no upgrade strategy".into()),
                },
                networking: NetworkingConfig {
                    connects_to: vec![],
                    mode: case!(networking.mode, NetworkingMode { Virtual, Host }),
                    port_forwarding,
                },
                service_account: spec.service_account.map(ServiceAccountRef::space),
                uses_host_mounts,
            }),
            scheduling: Scheduling {
                running: scheduling.running,
                placement: SchedulingPlacement::DedicatedNodesScheduling(
                    DedicatedNodesScheduling { nodes: nodes.nodes },
                ),
                restart_generation: scheduling.restart_generation,
            },
            volume_id: d.volume_id,
            dependencies: deps,
        })
    }

    /// The routes of one stored hostname of a deployment, `None` for one
    /// whose certificate secret the new history leaves out.
    fn route(&mut self, id: u64, i: old::Ingress) -> Result<Option<Ingress>> {
        use old::{cert_source::Value as Cert, ingress_config::Value as Config};
        let config = i
            .config
            .and_then(|c| c.value)
            .ok_or("an ingress of no config")?;
        let mut listen = vec![];
        for l in i.listen {
            let mut addresses = vec![];
            for a in l.addresses {
                addresses.push(match prefix(Some(a))? {
                    Prefix::V4(p) => IngressListenAddresses::IPv4Prefix(p),
                    Prefix::V6(p) => IngressListenAddresses::IPv6Prefix(p),
                });
            }
            listen.push(IngressListen {
                node: match l.node.map(|n| n.value) {
                    None => None,
                    Some(Some(old::ingress_node::Value::Specific(s))) => {
                        Some(IngressListenNode::SpecificNode(SpecificNode {
                            node_id: s.node_id,
                        }))
                    }
                    Some(_) => return Err(format!("deployment {id}: any-node listener").into()),
                },
                addresses,
            });
        }
        let config = match config {
            Config::TlsPassthrough(t) => {
                IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
                    host_port: t.host_port.map(Port),
                    target: IngressTarget {
                        deployment_id: id,
                        container_port: Port(t.container_port),
                    },
                })
            }
            Config::Https(h) => {
                let cert_source = match h.cert_source.and_then(|s| s.value) {
                    None => None,
                    Some(Cert::Acme(a)) => {
                        Some(HttpsConfigCertSource::AcmeCertSource(AcmeCertSource {
                            challenge: case!(a.challenge, AcmeChallenge { Http01, TlsAlpn01 }),
                        }))
                    }
                    Some(Cert::Secret(s)) => {
                        let r = s.secret.ok_or("a certificate source of no secret")?;
                        if !self.names(SECRET, r.secret_id) {
                            return Ok(None);
                        }
                        Some(HttpsConfigCertSource::SecretCertSource(SecretCertSource {
                            secret: self.workload_secret(r)?,
                        }))
                    }
                };
                IngressConfig::HttpsConfig(HttpsConfig {
                    cert_source,
                    routes: vec![HttpsRoute {
                        path_prefix: if h.path_prefix.is_empty() {
                            "/".into()
                        } else {
                            h.path_prefix
                        },
                        target: IngressTarget {
                            deployment_id: id,
                            container_port: Port(h.container_port),
                        },
                        strip_prefix: h.strip_prefix,
                        backend_protocol: case!(
                            h.backend_protocol,
                            HttpBackendProtocol { H2c, Http1 }
                        ),
                        max_request_body_bytes: h.max_request_body_bytes.map(PositiveU64),
                        flush_interval_ms: h.flush_interval_ms.map(PositiveU32),
                    }],
                })
            }
        };
        Ok(Some(Ingress {
            id: 0,
            hostname: Hostname(i.hostname.to_lowercase()),
            listen,
            config,
        }))
    }

    /// The changes of the published hostnames a version of a deployment
    /// brings, `None` for its delete.
    ///
    /// The new history publishes a hostname for one deployment, and the
    /// source lets several share one by path prefix. The deployment that
    /// claimed a hostname first holds it. A later claim is withheld, and is
    /// published once the holder lets the hostname go.
    pub(crate) fn ingress(
        &mut self,
        id: u64,
        d: Option<&old::Deployment>,
    ) -> Result<Vec<Mutation>> {
        let before = self.publications.remove(&id).unwrap_or_default();
        let mut next: BTreeMap<String, Publication> = BTreeMap::new();
        let stored = d
            .and_then(|d| d.spec.as_ref())
            .and_then(|s| s.networking.as_ref())
            .map(|n| n.ingress.clone())
            .unwrap_or_default();
        for i in stored {
            let Some(route) = self.route(id, i)? else {
                continue;
            };
            let host = route.hostname.0.clone();
            match next.get_mut(&host) {
                None => {
                    next.insert(
                        host,
                        Publication {
                            value: route,
                            version: 0,
                        },
                    );
                }
                Some(prior) => {
                    let (IngressConfig::HttpsConfig(a), IngressConfig::HttpsConfig(b)) =
                        (&mut prior.value.config, route.config)
                    else {
                        return Err(format!(
                            "deployment {id}: incompatible publications for one hostname"
                        )
                        .into());
                    };
                    if a.cert_source != b.cert_source || prior.value.listen != route.listen {
                        return Err(format!(
                            "deployment {id}: incompatible publications for one hostname"
                        )
                        .into());
                    }
                    if a.routes
                        .iter()
                        .any(|r| r.path_prefix == b.routes[0].path_prefix)
                    {
                        return Err(format!("deployment {id}: duplicate path").into());
                    }
                    a.routes.extend(b.routes);
                }
            }
        }
        let wanted: BTreeMap<String, Ingress> = next
            .iter()
            .map(|(host, p)| (host.clone(), p.value.clone()))
            .collect();
        next.retain(|host, _| self.hosts.get(host).is_none_or(|holder| *holder == id));
        if d.is_none() {
            self.wanted.remove(&id);
        } else {
            self.wanted.insert(id, wanted);
        }
        let mut result = vec![];
        let mut released = vec![];
        for (host, held) in &before {
            if !next.contains_key(host) {
                released.push(host.clone());
                self.hosts.remove(host);
                result.push(Mutation {
                    header: MutationHeader {
                        entity_type: EntityType::Ingress as u32,
                        kind: MutationKind::Delete,
                        entity_id: held.value.id,
                        version: held.version + 1,
                        source_id: 0,
                    },
                    body: MutationBody { payload: None },
                });
            }
        }
        for (host, p) in &mut next {
            match before.get(host) {
                Some(prev) => {
                    p.value.id = prev.value.id;
                    if p.value == prev.value {
                        *p = prev.clone();
                        continue;
                    }
                    p.version = prev.version + 1;
                    let mut update = create(Entity::from(p.value.clone()));
                    update.header.version = p.version;
                    update.header.kind = MutationKind::Update;
                    result.push(update);
                }
                None => {
                    self.report.ingresses += 1;
                    p.value.id = self.report.ingresses;
                    p.version = 1;
                    self.hosts.insert(host.clone(), id);
                    result.push(create(Entity::from(p.value.clone())));
                }
            }
        }
        self.publications.insert(id, next);
        for host in released {
            let waiting = self
                .wanted
                .iter()
                .find(|(waiting, hosts)| **waiting != id && hosts.contains_key(&host))
                .map(|(waiting, hosts)| (*waiting, hosts[&host].clone()));
            if let Some((waiting, mut value)) = waiting {
                self.report.ingresses += 1;
                value.id = self.report.ingresses;
                self.hosts.insert(host.clone(), waiting);
                result.push(create(Entity::from(value.clone())));
                self.publications
                    .entry(waiting)
                    .or_default()
                    .insert(host, Publication { value, version: 1 });
            }
        }
        Ok(result)
    }

    /// The hostnames more than one deployment claims.
    pub(crate) fn shared(&self) -> Vec<crate::Shared> {
        let mut out = vec![];
        for (host, holder) in self.hosts.iter().collect::<BTreeMap<_, _>>() {
            let withheld: Vec<u64> = self
                .wanted
                .iter()
                .filter(|(id, hosts)| *id != holder && hosts.contains_key(host))
                .map(|(id, _)| *id)
                .collect();
            if !withheld.is_empty() {
                out.push(crate::Shared {
                    hostname: host.clone(),
                    holder: *holder,
                    withheld,
                });
            }
        }
        out
    }
}

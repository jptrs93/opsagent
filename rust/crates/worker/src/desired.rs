//! Decode the projection's typed leaves once at the process boundary. The child
//! receives complete assignments, including their pinned deployment version.
//! A full snapshot also finalizes any previous assignments that disappeared.
use crate::{Result, VERSION, store::Store};
use client::cluster::NodeProjection;
use datamodel::{Record, codec::Malformed, entities::core::*, projections::*, wire::ApiEndpoint};
use openssl::base64::encode_block;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(crate) fn self_node(p: &NodeProjection, node: u64) -> Result<NodeEntityLeaf> {
    let bytes = p
        .leaves
        .get(&[2, node, 5][..])
        .ok_or("missing node entity")?;
    NodeEntityLeaf::decode(bytes).map_err(|_| "invalid node entity".into())
}

pub(crate) fn build(
    p: &NodeProjection,
    api: &ApiEndpoint,
    store: &Store,
    logs: &worker_logs::Store,
) -> Result<Value> {
    let mut builds = BTreeMap::new();
    let mut network = vec![];
    let mut instances = vec![];
    let mut attempts = vec![];
    let mut ingress = vec![];
    let mut listeners = vec![];
    let mut live = vec![];
    let ula = ClusterULA::decode(
        p.leaves
            .get(&[1][..])
            .ok_or("projection has no cluster prefix")?,
    )
    .map_err(|_| "invalid cluster prefix")?
    .ula_prefix;
    let mut profile = Value::Null;
    let own = self_node(p, store.node)?;
    let bad = |_: Malformed| "invalid projection leaf";
    // The Go reconciler uses its own network tree numbering. Translate at the process boundary.
    for (path, bytes) in &p.leaves {
        let leaf = match path.as_slice() {
            [1] => continue,
            [2, _, 2, id] => {
                let a = Assignment::decode_leaf(*id, bytes).map_err(bad)?;
                if !a.config.exact_dependencies() {
                    return Err("invalid deployment dependency declaration".into());
                }
                let version = a.instance.deployment.version.0;
                logs.instance(
                    *id,
                    a.config.unredacted.id,
                    version,
                    a.instance.instance_ordinal,
                )?;
                let status = store.latest(*id)?;
                let active = status
                    .as_ref()
                    .map(crate::status::pending_build)
                    .transpose()?
                    .unwrap_or(false);
                builds.insert(*id, (a.config.unredacted.id, version, active));
                instances.push(assignment(a, status, ula));
                continue;
            }
            [2, _, 3] => {
                for d in Vec::<LiveDeployment>::decode(bytes).map_err(bad)? {
                    live.push(json!({"deployment_id":d.deployment_id,"volume_id":d.volume_id}));
                }
                continue;
            }
            [2, id, 4] if *id == store.node => {
                let entry = SelfNode::decode(bytes).map_err(bad)?;
                listeners = entry.ingress_publish;
                let publish = list(
                    &listeners,
                    |i| json!({"address":listener_address(i),"port":i.port.0}),
                );
                json!({"path":[3,*id,7],"peer":peer(*id,entry.peer_node,publish)})
            }
            [2, _, 5] => continue,
            [2, _, 6] => {
                let held = NodeProfileLeaf::decode(bytes).map_err(bad)?;
                let v = held.profile;
                let ssh=v.redacted.ssh.map(|s|json!({"mode":s.mode as u32,"password_authentication":s.password_authentication,
                    "access":list(&s.access,|a|json!({"users":a.users.iter().map(|u|&u.0).collect::<Vec<_>>(),
                    "authorized_keys":list(&a.authorized_keys,|k|json!({"key":k.key.0,"comment":k.comment}))}))}));
                let sudo=v.redacted.sudo.map(|s|json!({"passwordless_users":s.passwordless_users.iter().map(|u|&u.0).collect::<Vec<_>>()}));
                profile = json!({"version":held.version,"profile":{"id":v.unredacted.id,"name":v.redacted.name.0,"ssh":ssh,"sudo":sudo}});
                continue;
            }
            [2, id, 7, ingress_id] if *id == store.node => {
                let held = NodeIngress::decode(bytes).map_err(bad)?;
                if held.ingress.id != *ingress_id {
                    return Err("ingress ID differs from projection path".into());
                }
                ingress.push(held);
                continue;
            }
            [3, _, _, id] => {
                let p = Peer::decode_leaf(*id, bytes).map_err(bad)?;
                json!({"path":[4,path[1]+3,path[2],*id],"peer":peer(*id,p.peer_node,vec![])})
            }
            [4, _, _, 2, id] => {
                let placement = Placement::decode_leaf(*id, bytes).map_err(bad)?;
                json!({"path":[5,path[1],path[2],4,*id],"route":{"hosting_node_id":placement.hosting_node_id,"ordinal":placement.ordinal}})
            }
            [4, _, _, 3, ordinal, id] => {
                json!({"path":[5,path[1],path[2],5,*ordinal,*id],"route":{"hosting_node_id":id,"ordinal":ordinal,"serving":true}})
            }
            [5, space, id] => {
                let dns = DnsService::decode_leaf(*id, bytes).map_err(bad)?;
                json!({"path":[6,*space,*id],"dns":{"space_id":space,"deployment_id":id,"name":dns.name,
                    "ordinals":list(&dns.ordinals,|n|json!({"ordinal":n}))}})
            }
            [6, _, _, _, id] => {
                let rule = PolicyRule::decode_leaf(*id, bytes).map_err(bad)?.rule;
                let side = |p: RulePeer| json!({"space_id":p.space_id.0,"deployment_id":p.deployment_id.unwrap_or(0)});
                json!({"path":[7,path[1],path[2],path[3],*id],"rule":{"source":side(rule.source),"destination":side(rule.destination),
                    "ports":list(&rule.ports,|p|json!({"protocol":p.protocol as u32,"range":{"start":p.range.start.0,"end":p.range.end.0}}))}})
            }
            [7, _, 2, _] => {
                attempts.push(attempt(NodeAcmeAttempt::decode(bytes).map_err(bad)?)?);
                continue;
            }
            _ => return Err(format!("unsupported projection path {path:?}").into()),
        };
        network.push(leaf);
    }
    check_listeners(&own.node, &ingress, &listeners)?;
    let ingress = ingress.into_iter().map(publication).collect::<Vec<_>>();
    logs.assignments(builds);
    attempts.sort_by_key(|a| a["attempt"]["id"].as_u64());
    let prefix = encode_block(&ula);
    Ok(json!({
        "api":{"scheme":api.scheme,"host":api.host,"port":api.port,"ca_pem":api.ca_pem},
        "proxy":VERSION,
        "network":network,
        "state":{"snapshot":true,"node_id":store.node,"node_version":own.version,
            "block_seq":p.block_seq,"prefix":prefix,"instances":instances,"live":{"live":live},"profile":profile,
            "ingress":ingress,"acme":{"live":true,"attempts":attempts}}
    }))
}

fn peer(id: u64, p: PeerNode, publish: Vec<Value>) -> Value {
    let address = p.underlay_address.map(|v| match v {
        PeerNodeUnderlayAddress::IPv4Address(a) => Ipv4Addr::from(a.octets).to_string(),
        PeerNodeUnderlayAddress::IPv6Address(a) => Ipv6Addr::from(a.octets).to_string(),
    });
    json!({"node_id":id,"wg_public_key":p.wg_public_key,"wg_listen_port":p.wg_listen_port.0,
        "underlay_address":address,"ingress_publish":publish})
}

fn list<T>(items: &[T], f: impl Fn(&T) -> Value) -> Vec<Value> {
    items.iter().map(f).collect()
}

fn assignment(a: Assignment, status: Option<Value>, ula: [u8; 6]) -> Value {
    let d = LogicalDeployment::try_from(a.config).expect("decoded deployment partitions agree");
    let i = a.instance;
    let version = i.deployment.version.0;
    let DeploymentSpec::ContainerSpec(container) = d.spec;
    let SchedulingPlacement::DedicatedNodesScheduling(placement) = d.scheduling.placement;
    let (source, spec_version) = match container.container.source {
        ContainerSource::NixImageBuild(b) => (
            json!({"nix_image_build":{"repo":b.repo.0,"flake":b.flake,
                "target":b.target.map(|t|t.0).unwrap_or_default()}}),
            b.version.map(|v| v.0),
        ),
        ContainerSource::RemoteImage(b) => (
            json!({"remote_image":{"image":b.image.0}}),
            b.version.map(|v| v.0),
        ),
    };
    let (strategy, signal) = match container.upgrade_strategy {
        ContainerSpecUpgradeStrategy::Recreate(_) => (1, None),
        ContainerSpecUpgradeStrategy::Rollover(r) => (2, r.readiness_signal),
    };
    let readiness = signal.map(|v| json!({"timeout_seconds":v.timeout_seconds.map(|n|n.0)}));
    let workload = json!({"value":{"container":{
        "source":{"value":source},"runtime":runtime(container.container.runtime,&d.dependencies,ula,d.space_id.0,d.id,i.instance_ordinal),
        "version":spec_version.unwrap_or_default(),
        "upgrade_strategy":strategy,"readiness_signal":readiness}}});
    let deployment = json!({
        "id":d.id,"name":d.name.0,"space_id":d.space_id.0,"volume_id":d.volume_id,
        "spec":{"workload":workload,"networking":networking(container.networking),"service_account":container.service_account},
        "scheduling":{"running":d.scheduling.running,"restart_generation":d.scheduling.restart_generation,
            "placement":{"value":{"dedicated_nodes":{"nodes":placement.nodes}}}}
    });
    json!({
        "instance":{"id":i.id,"node_id":i.node_id,"instance_ordinal":i.instance_ordinal,"state":i.state as u32 - 1,
            "deployment":{"deployment_id":i.deployment.deployment_id,"version":version},
            "pending_resource":i.pending_resource.map(|s|s as u32),"ending":i.ending.map(|v|v as u32)},
        "config":{"deployment":deployment,"metadata":{"authorship":{"version":version}}},
        "status":status
    })
}

fn secret(s: &SecretRef) -> Value {
    json!({"secret_id":s.secret_id,"version":s.version.0})
}
fn asset(s: &AssetRef) -> Value {
    json!({"asset_id":s.asset_id,"version":s.version.0})
}

// NetProxy stores 16 space bits after the ULA, then 24 deployment bits,
// 12 ordinal bits and 28 zero bits for the inbound placement and run.
fn inbound(ula: [u8; 6], space: u64, deployment: u64, ordinal: u32) -> String {
    let mut addr = [0; 16];
    addr[..6].copy_from_slice(&ula);
    addr[6..8].copy_from_slice(&(space as u16).to_be_bytes());
    addr[8..].copy_from_slice(&((deployment << 40) | (u64::from(ordinal) << 28)).to_be_bytes());
    Ipv6Addr::from(addr).to_string()
}

fn runtime(
    r: ContainerRuntime,
    deps: &DeploymentDependencies,
    ula: [u8; 6],
    space: u64,
    deployment: u64,
    ordinal: u32,
) -> Value {
    let volume = match r.default_volume {
        ContainerRuntimeDefaultVolume::NoVolume(_) => None,
        ContainerRuntimeDefaultVolume::DefaultPath(_) => Some("/data".to_owned()),
        ContainerRuntimeDefaultVolume::AtPath(p) => Some(p.container_path.0),
    };
    let env = r.env_vars.into_iter().map(|(k, v)| {
        use ContainerRuntimeEnvVars::*;
        let variant = match v {
            LiteralEnv(v) => json!({"literal":{"value":v.value}}),
            SecretEnv(v) => json!({"secret":{"secret":secret(&deps.secrets[v.secret_index as usize])}}),
            PlainValueEnv(v) => {
                let pin = &deps.plain_values[v.plain_value_index as usize];
                json!({"plain_value":{"plain_value":{"plain_value_id":pin.plain_value_id,"version":pin.version.0}}})
            }
            AssetEnv(v) => json!({"asset":{"asset":asset(&deps.assets[v.asset_index as usize])}}),
            OwnAddressEnv(_) => json!({"literal":{"value":inbound(ula,space,deployment,ordinal)}}),
            AddressEnv(v) => {
                let peer = &deps.addresses[v.address_index as usize];
                json!({"address":{"deployment_id":peer.deployment_id,"space_id":peer.space_id.0}})
            }
        };
        (k.0, json!({"value":variant}))
    }).collect::<BTreeMap<_,_>>();
    let resources = r.resources.map(|v| {
        json!({"memory_bytes":v.memory_bytes.map(|n|n.0),
        "cpu_millis":v.cpu_millis.map(|n|n.0),"cpu_limit_millis":v.cpu_limit_millis.map(|n|n.0),
        "devices":list(&v.devices,|d|json!({"kind":d.kind as u32,"count":d.count.0}))})
    });
    json!({
        "user":r.user.map(|v|v.0).unwrap_or_default(),"env_vars":env,"override_command":r.override_command,
        "override_working_dir":r.override_working_dir.map(|v|v.0).unwrap_or_default(),
        "default_volume":{"container_path":volume.as_deref().unwrap_or_default(),"disabled":volume.is_none()},
        "mounts":list(&r.host_mounts,|m|json!({"host_path":m.host_path.0,"container_path":m.container_path.0,"permission":m.permission as u32})),
        "cross_deployment_mounts":list(&r.cross_deployment_mounts,|m|json!({"deployment_id":deps.volumes[m.volume_index as usize].deployment_id,"container_path":m.container_path.0,"permission":m.permission as u32})),
        "asset_mounts":list(&r.asset_mounts,|m|json!({"asset":asset(&deps.assets[m.asset_index as usize]),"container_path":m.container_path.0,"permission":m.permission as u32})),
        "dev_shm_size_kb":r.dev_shm_size_bytes.map(|n|n.0.div_ceil(1024)),"file_descriptor_limit":r.file_descriptor_limit.map(|n|n.0),
        "resources":resources
    })
}

fn prefix(a: &[u8], len: u8) -> Value {
    let kind = if a.len() == 4 { "ipv4" } else { "ipv6" };
    json!({"value":{(kind):{"address":{"octets":encode_block(a)},"prefix_length":len}}})
}

fn networking(n: NetworkingConfig) -> Value {
    let forwarding = list(&n.port_forwarding, |f| {
        let filters = list(&f.ip_filter, |i| {
            let cidr = match &i.prefix {
                IpFilterPrefix::IPv4Prefix(a) => prefix(&a.address.octets, a.prefix_length),
                IpFilterPrefix::IPv6Prefix(a) => prefix(&a.address.octets, a.prefix_length),
            };
            json!({"mode":i.mode as u32,"prefix":cidr})
        });
        json!({"protocol":f.protocol as u32,"host_port":f.host_port.0,"container_port":f.container_port.0,"ip_filter":filters})
    });
    json!({"mode":n.mode as u32,"port_forwarding":forwarding})
}

fn listener_address(listener: &IngressPublish) -> Option<IpAddr> {
    listener.address.as_ref().map(|address| match address {
        IngressPublishAddress::IPv4Address(a) => IpAddr::from(a.octets),
        IngressPublishAddress::IPv6Address(a) => IpAddr::from(a.octets),
    })
}

// Host forwarding combines every address on a port into a single proxy
// listener. Each hostname must therefore allow the complete set on that port.
fn check_listeners(
    host: &Node,
    ingress: &[NodeIngress],
    listeners: &[IngressPublish],
) -> Result<()> {
    let mut bindings = BTreeMap::<Port, BTreeSet<Option<IpAddr>>>::new();
    for listener in listeners {
        bindings
            .entry(listener.port)
            .or_default()
            .insert(listener_address(listener));
    }
    let mut used = BTreeSet::new();
    for held in ingress {
        let addresses: BTreeSet<_> = engine::publish_addresses(&held.ingress, &host.unredacted)
            .into_iter()
            .collect();
        for port in held.ingress.host_ports() {
            if bindings.get(&port) != Some(&addresses) {
                return Err("published addresses differ from the ingress selectors".into());
            }
            used.insert(port);
        }
    }
    if used.len() != bindings.len() {
        return Err("published port has no matching ingress".into());
    }
    Ok(())
}

fn publication(held: NodeIngress) -> Value {
    let i = held.ingress;
    let target = |t: &IngressTarget| {
        json!({
            "deployment_id": t.deployment_id, "container_port": t.container_port.0
        })
    };
    let listen = list(&i.listen, |l| {
        let node = l.node.as_ref().map(|v| match v {
            IngressListenNode::AnyNode(_) => json!({"value":{"any":{}}}),
            IngressListenNode::SpecificNode(n) => {
                json!({"value":{"specific":{"node_id":n.node_id}}})
            }
        });
        let addresses = list(&l.addresses, |v| match v {
            IngressListenAddresses::IPv4Prefix(a) => prefix(&a.address.octets, a.prefix_length),
            IngressListenAddresses::IPv6Prefix(a) => prefix(&a.address.octets, a.prefix_length),
        });
        json!({"node":node,"addresses":addresses})
    });
    let config = match &i.config {
        IngressConfig::TlsPassthroughConfig(c) => json!({"tls_passthrough":{
                "host_port":c.host_port.map(|p|p.0),"target":target(&c.target)}}),
        IngressConfig::HttpsConfig(c) => {
            let source = c.cert_source.as_ref().map(|s| match s {
                HttpsConfigCertSource::AcmeCertSource(v) => {
                    json!({"value":{"acme":{"challenge":v.challenge as u32}}})
                }
                HttpsConfigCertSource::SecretCertSource(v) => {
                    json!({"value":{"secret":{"secret":secret(&v.secret)}}})
                }
            });
            let routes = list(&c.routes, |r| {
                json!({
                    "path_prefix":r.path_prefix,"target":target(&r.target),
                    "strip_prefix":r.strip_prefix,"backend_protocol":r.backend_protocol as u32,
                    "max_request_body_bytes":r.max_request_body_bytes.map(|n|n.0),
                    "flush_interval_ms":r.flush_interval_ms.map(|n|n.0)
                })
            });
            json!({"https":{"cert_source":source,"routes":routes}})
        }
    };
    json!({"version":held.version,"ingress":{
        "id":i.id,"hostname":i.hostname.0,"listen":listen,"config":config
    }})
}

fn timestamp(ms: i64) -> Result<String> {
    Ok(OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)?.format(&Rfc3339)?)
}

fn attempt(a: NodeAcmeAttempt) -> Result<Value> {
    let x = a.attempt;
    let challenge = x
        .challenge
        .map(|c| json!({"token":c.token.0,"key_authorization":c.key_authorization.0}));
    let cert = if let Some(c) = x.certificate {
        json!({"secret":secret(&c.secret),"not_before":timestamp(c.not_before)?,"not_after":timestamp(c.not_after)?})
    } else {
        Value::Null
    };
    let failure = if let Some(f) = x.failure {
        json!({"reason":f.reason,"retry_after":timestamp(f.retry_after)?})
    } else {
        Value::Null
    };
    let mut reports = vec![];
    for r in x.ready_reports {
        reports.push(json!({"node":r.node,"time":timestamp(r.time)?}));
    }
    Ok(json!({"version":a.version,"attempt":{
        "id":x.id,"hostname":x.hostname.0,"attempt":x.attempt.0,"method":x.method as u32,
        "initiator":x.initiator,"answering_nodes":x.answering_nodes,"state":x.state as u32,
        "challenge":challenge,"certificate":cert,"failure":failure,"ready_reports":reports
    }}))
}

#[test]
fn own_address_uses_the_instances_ordinal() {
    let ula = [0xfd, 1, 2, 3, 4, 5];
    assert_eq!(
        inbound(ula, 2, 0x123456, 0xabc),
        "fd01:203:405:2:1234:56ab:c000:0"
    );
    assert_eq!(inbound(ula, 2, 0x123456, 0), "fd01:203:405:2:1234:5600::");
}

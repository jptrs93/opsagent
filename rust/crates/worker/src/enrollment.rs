use crate::{Config, PROTOCOL, Result, VERSION, now};
use application::{
    Credential,
    pki::{Certificate, Secondary},
};
use client::{http2, msg, payload as p};
use datamodel::{block::AuthorKind, entities::core::*, operations::Mutation};
use sha2::{Digest, Sha256};
use std::{env, fs, io, net::IpAddr, path::Path, process::Command, sync::Arc, time::Duration};
use tokio_rustls::rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use url::Url;
use worker::persist;

pub(crate) struct Identity {
    pub(crate) id: u64,
    pub(crate) identifier: String,
}

pub(crate) fn tls(cfg: &Config) -> io::Result<Arc<ClientConfig>> {
    let dir = cfg.data.join("member");
    http2::identity(
        &fs::read(dir.join("ca.pem"))?,
        &fs::read(dir.join("cert.pem"))?,
        &fs::read(dir.join("key.pem"))?,
    )
}

pub(crate) fn update(cfg: &Config, certificate: Certificate) -> Result<()> {
    let dir = cfg.data.join("member");
    let key = Secondary::from_key(Credential(fs::read(dir.join("key.pem"))?))
        .ok_or("invalid member key")?;
    let pin = application::pki::fingerprint(&fs::read(dir.join("ca.pem"))?)
        .ok_or("invalid cluster CA")?;
    if !key.accepts(pin, &certificate, now()) {
        return Err("invalid renewed worker certificate".into());
    }
    persist(&dir.join("cert.pem"), &certificate.certificate_pem)?;
    Ok(())
}

struct Invite {
    endpoint: Url,
    id: u64,
    token: String,
    pin: [u8; 32],
}

impl Invite {
    fn parse(input: &str) -> Result<Self> {
        let mut url = Url::parse(input)?;
        let scheme = match url.scheme() {
            "https" => "wss",
            "http" => "ws",
            _ => return Err("invalid node invite scheme".into()),
        };
        let token = url
            .path()
            .strip_prefix("/node-invite/")
            .ok_or("invalid invite path")?
            .to_owned();
        let (id, key) = token
            .strip_prefix("n_")
            .and_then(|t| t.split_once('.'))
            .ok_or("invalid invite token")?;
        if key.is_empty() || key.contains('/') {
            return Err("invalid invite key".into());
        }
        let id: u64 = id.parse()?;
        let mut pin = [0; 32];
        let ca = url
            .query_pairs()
            .find(|(k, _)| k == "ca")
            .ok_or("missing cluster CA pin")?
            .1;
        hex::decode_to_slice(
            ca.strip_prefix("sha256:").ok_or("invalid CA pin")?,
            &mut pin,
        )?;
        url.set_scheme(scheme).map_err(|_| "invalid web origin")?;
        url.set_path("/tunnel");
        url.set_query(None);
        url.set_fragment(None);
        Ok(Self {
            endpoint: url,
            id,
            token,
            pin,
        })
    }
}

pub(crate) fn binary_hash(path: &Path) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(hash.finalize().into())
}

pub(crate) fn release() -> Result<RunningRelease> {
    Ok(RunningRelease {
        version: NonEmptyString(VERSION.to_string()),
        sha256: binary_hash(&env::current_exe()?)?,
    })
}

fn capacity(dir: &Path) -> Result<NodeCapacity> {
    #[cfg(target_os = "macos")]
    let memory_bytes = String::from_utf8(
        Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()?
            .stdout,
    )?
    .trim()
    .parse()?;
    #[cfg(not(target_os = "macos"))]
    let memory_bytes = fs::read_to_string("/proc/meminfo")?
        .lines()
        .find_map(|s| s.strip_prefix("MemTotal:"))
        .and_then(|s| s.split_whitespace().next())
        .ok_or("no memory total")?
        .parse::<u64>()?
        * 1024;
    let disk = String::from_utf8(Command::new("df").arg("-Pk").arg(dir).output()?.stdout)?;
    let disk_bytes = disk
        .lines()
        .nth(1)
        .and_then(|s| s.split_whitespace().nth(1))
        .ok_or("no disk total")?
        .parse::<u64>()?
        * 1024;
    Ok(NodeCapacity {
        cpu_count: PositiveU32(std::thread::available_parallelism()?.get() as u32),
        memory_bytes: PositiveU64(memory_bytes),
        disk_bytes: PositiveU64(disk_bytes),
        devices: vec![],
    })
}

pub(crate) fn underlay(addr: IpAddr) -> NodeReportedUnderlayAddress {
    match addr {
        IpAddr::V4(a) => {
            NodeReportedUnderlayAddress::IPv4Address(IPv4Address { octets: a.octets() })
        }
        IpAddr::V6(a) => {
            NodeReportedUnderlayAddress::IPv6Address(IPv6Address { octets: a.octets() })
        }
    }
}

async fn node(cfg: &Config, identifier: String, id: u64) -> Result<Node> {
    let addr = if let Ok(address) = env::var("OPENDEPLOY_UNDERLAY_ADDRESS") {
        address.parse()?
    } else {
        let target = tokio::net::lookup_host(&cfg.cluster)
            .await?
            .next()
            .ok_or("no primary address")?;
        let socket = std::net::UdpSocket::bind(if target.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })?;
        socket.connect(target)?;
        socket.local_addr()?.ip()
    };
    Ok(Node {
        id: 0,
        status: NodeLifecycleStatus::EnrollmentRequested,
        operator: NodeOperator {
            name: Label(identifier.clone()),
            roles: vec![NodeRole::Secondary],
            enrolled_time: None,
        },
        reported: NodeReported {
            identifier,
            underlay_address: underlay(addr),
            wg_public_key: worker::wireguard(&cfg.data)?,
            host_addresses: vec![],
            architecture: Some(match env::consts::ARCH {
                "x86_64" => CpuArchitecture::Amd64,
                "aarch64" => CpuArchitecture::Arm64,
                _ => return Err("unsupported architecture".into()),
            }),
            capacity: Some(capacity(&cfg.data)?),
            agent: Some(release()?),
        },
        invite: Some(id),
        software: None,
        profile: None,
    })
}

async fn enroll(cfg: &Config, link: &Invite, key: &Secondary) -> Result<p::NodeCertificate> {
    let mut roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = env::var_os("OPENDEPLOY_WEB_CA") {
        for ca in CertificateDer::pem_slice_iter(&fs::read(path)?) {
            roots.add(ca?)?;
        }
    }
    #[expect(
        deprecated,
        reason = "ring is the provider linked by the native client"
    )]
    let tls = ClientConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let (socket, _) = tokio_tungstenite::connect_async_tls_with_config(
        link.endpoint.as_str(),
        None,
        true,
        Some(tokio_tungstenite::Connector::Rustls(Arc::new(tls))),
    )
    .await?;
    let (client, driver) = client::websocket::attach(socket);
    let poll = async {
        loop {
            let mut status = client.enrollment_status(p::CertificateRequest {
                certificate_request: key.request.clone(),
                cluster_protocol_version: PROTOCOL,
                software_version: VERSION.to_owned(),
            })?;
            use msg::EnrollmentStatus::*;
            match status.next().await? {
                Accepted(cert) => return Ok(cert),
                Pending(_) => (),
                Rejected(_) => return Err("enrollment rejected".into()),
                Refused(e) => return Err(client::Error::from(e).into()),
                Unknown(_) => {
                    let n = node(cfg, key.identifier.clone(), link.id).await?;
                    let write = p::AuthoredWrite {
                        author_kind: AuthorKind::NodeInvite,
                        author: link.id,
                        session: None,
                        author_time: now(),
                        mutations: vec![Mutation::Create(n.into()).into()],
                        signature: None,
                    };
                    client
                        .enrollment_request(p::Enrollment {
                            invite: link.token.clone(),
                            write,
                            certificate_request: key.request.clone(),
                            cluster_protocol_version: PROTOCOL,
                        })
                        .await?;
                    println!("Enrollment requested");
                }
                Request(_) => unreachable!(),
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    };
    tokio::select! {
        result = poll => result,
        _ = driver => Err("enrollment connection closed".into()),
    }
}

pub(crate) async fn acquire(cfg: &Config) -> Result<Identity> {
    let dir = cfg.data.join("member");
    if cfg.primary {
        let key = Secondary::from_key(Credential(fs::read(dir.join("key.pem"))?))
            .ok_or("invalid primary member key")?;
        return Ok(Identity {
            id: 1,
            identifier: key.identifier,
        });
    }
    let key_path = dir.join("key.pem");
    let key = match fs::read(&key_path) {
        Ok(key) => Secondary::from_key(Credential(key)).ok_or("invalid existing worker key")?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let key = Secondary::generate().ok_or("cannot generate worker identity")?;
            persist(&key_path, &key.key.0)?;
            key
        }
        Err(e) => return Err(e.into()),
    };
    println!("Worker identity {}", key.identifier);
    let id_path = dir.join("node.id");
    if id_path.try_exists()? {
        let cert = Certificate {
            ca_pem: fs::read(dir.join("ca.pem"))?,
            certificate_pem: fs::read(dir.join("cert.pem"))?,
            not_after: 0,
        };
        let pin = application::pki::fingerprint(&cert.ca_pem).ok_or("invalid cluster CA")?;
        if key.accepts(pin, &cert, now()) {
            return Ok(Identity {
                id: fs::read_to_string(id_path)?.trim().parse()?,
                identifier: key.identifier,
            });
        }
    }
    let link = Invite::parse(cfg.invite.as_deref().ok_or("missing node invite")?)?;
    let accepted = enroll(cfg, &link, &key).await?;
    let cert = Certificate {
        ca_pem: accepted.ca_certificate,
        certificate_pem: accepted.node_certificate,
        not_after: 0,
    };
    if !key.accepts(link.pin, &cert, now()) {
        return Err("enrollment certificate or cluster CA pin mismatch".into());
    }
    persist(&dir.join("ca.pem"), &cert.ca_pem)?;
    persist(&dir.join("cert.pem"), &cert.certificate_pem)?;
    persist(&id_path, accepted.node_id.to_string().as_bytes())?;
    println!("Enrolled node {}", accepted.node_id);
    Ok(Identity {
        id: accepted.node_id,
        identifier: key.identifier,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invite_authentication_stays_inside_the_tunnel() -> Result<()> {
        let pin = hex::encode([4; 32]);
        let url = format!("https://primary:8040/node-invite/n_45.secret?ca=sha256:{pin}");
        let invite = Invite::parse(&url)?;
        assert_eq!(invite.id, 45);
        assert_eq!(invite.pin, [4; 32]);
        assert_eq!(invite.endpoint.as_str(), "wss://primary:8040/tunnel");
        assert!(Invite::parse("https://example.org/node-invite/n_2.x").is_err());
        Ok(())
    }
}

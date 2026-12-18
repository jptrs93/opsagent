use crate::{Config, PROTOCOL, Result, VERSION, now};
use application::local::persist;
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

/// Installed workers and first-run foreground workers use the same files.
pub fn initialize_identity(data: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = data.join("member");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let tls = dir.join("key.pem");
    let signing = dir.join("signing.key");
    if dir.join("evicted").try_exists()? {
        return Err("this node was evicted, reinstall to create a new identity".into());
    }
    if dir.join("node.id").try_exists()? || dir.join("cert.pem").try_exists()? {
        if !tls.is_file() || !signing.is_file() || !data.join("wireguard.key").is_file() {
            return Err("missing installed worker key".into());
        }
        return Ok(());
    }
    if !tls.try_exists()? {
        let key = Secondary::generate().ok_or("cannot generate worker identity")?;
        persist(&tls, &key.key.0)?;
    }
    if !signing.try_exists()? {
        let seed = Credential::generate().map_err(|_| "generating worker signing key")?;
        persist(&signing, &seed.0)?;
    }
    application::local::wireguard(data)?;
    Ok(())
}

enum Link {
    Bearer(String),
    Signed {
        tenant: [u8; 32],
        origin: String,
        fragment: Credential,
        create: p::AuthoredWrite,
    },
}

struct Invite {
    endpoint: Url,
    id: u64,
    link: Link,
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
        let (id, link) = if token == "signed" {
            if url.domain().is_none()
                || (url.scheme() != "https" && url.domain() != Some("localhost"))
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err("signed node invites require an HTTPS DNS origin or localhost".into());
            }
            let origin = url.origin().ascii_serialization();
            let genesis = url
                .query_pairs()
                .find(|(k, _)| k == "genesis")
                .ok_or("missing genesis pin")?
                .1;
            let mut tenant = [0; 32];
            hex::decode_to_slice(genesis.as_ref(), &mut tenant)?;
            let fragment = Credential(
                url.fragment()
                    .ok_or("missing signed node invite")?
                    .as_bytes()
                    .to_vec(),
            );
            let create = auth::authority::key_create(&fragment).ok_or("invalid node link")?;
            use datamodel::authority::CopyKey;
            let Ok(CopyKey::Node(key)) = CopyKey::from_create(&create) else {
                return Err("expected a node invitation".into());
            };
            if key.ca_fingerprint != pin {
                return Err("signed invite CA pin mismatch".into());
            }
            (
                key.invite_id,
                Link::Signed {
                    tenant,
                    origin,
                    fragment,
                    create,
                },
            )
        } else {
            let (id, key) = token
                .strip_prefix("n_")
                .and_then(|t| t.split_once('.'))
                .ok_or("invalid invite token")?;
            if key.is_empty() || key.contains('/') || url.fragment().is_some() {
                return Err("invalid invite key".into());
            }
            (id.parse()?, Link::Bearer(token))
        };
        url.set_scheme(scheme).map_err(|_| "invalid web origin")?;
        url.set_path("/tunnel");
        url.set_query(None);
        url.set_fragment(None);
        Ok(Self {
            endpoint: url,
            id,
            link,
            pin,
        })
    }
}

pub(crate) fn binary_hash(path: &Path) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(hash.finalize().into())
}

/// What the node runs, as it states it before any state reaches it.
pub(crate) fn release(data: &Path) -> Result<RunningRelease> {
    let external_time = match fs::read(data.join(installer::EXTERNAL)) {
        Ok(bytes) => Some(serde_json::from_slice::<installer::External>(&bytes)?.time),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    Ok(RunningRelease {
        version: NonEmptyString(VERSION.to_string()),
        sha256: binary_hash(&env::current_exe()?)?,
        external_time,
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

async fn node(cfg: &Config, identifier: String, id: u64, seed: &Credential) -> Result<Node> {
    let addr = if let Some(address) = cfg.underlay_address {
        address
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
    Ok(Node::from(LogicalNode {
        signing_public_key: auth::vault::node_public_key(seed),
        id: 0,
        status: NodeLifecycleStatus::EnrollmentRequested,
        operator: NodeOperator {
            name: Label(identifier.clone()),
            enrolled_time: None,
        },
        reported: NodeReported {
            key_material: None,
            identifier,
            underlay_address: underlay(addr),
            wg_public_key: application::local::wireguard(&cfg.data)?,
            host_addresses: vec![],
            architecture: Some(match env::consts::ARCH {
                "x86_64" => CpuArchitecture::Amd64,
                "aarch64" => CpuArchitecture::Arm64,
                _ => return Err("unsupported architecture".into()),
            }),
            capacity: Some(capacity(&cfg.data)?),
            release: Some(release(&cfg.data)?),
        },
        invite: Some(id),
        release: None,
        profile: None,
        capabilities: NodeCapabilities {
            containers: Some(ContainerCapability { proxy: None }),
        },
    }))
}

async fn enrollment_request(
    cfg: &Config,
    link: &Invite,
    key: &Secondary,
    client: &client::Client,
) -> Result<p::Enrollment> {
    let seed = Credential(fs::read(cfg.data.join("member/signing.key"))?);
    if seed.0.len() != 32 {
        return Err("invalid worker signing key".into());
    }
    let n = node(cfg, key.identifier.clone(), link.id, &seed).await?;
    let mut write = p::AuthoredWrite {
        author_kind: AuthorKind::NodeInvite,
        author: link.id,
        session: None,
        author_time: now(),
        mutations: vec![Mutation::Create(n.into()).into()],
        signature: None,
    };
    let (invite, certificate_request, worker_signature) = match &link.link {
        Link::Bearer(token) => (token.clone(), key.request.clone(), None),
        Link::Signed {
            tenant,
            fragment,
            create,
            ..
        } => {
            let ctx = client.check_signed_link(create.clone()).await?;
            if &ctx.tenant != tenant
                || Some(ctx.relying_party_id.as_str()) != link.endpoint.domain()
            {
                return Err("invite cluster or origin mismatch".into());
            }
            let id = client.register_link_key(create.clone()).await?;
            write.author_time = ctx.issued_at;
            let operation = datamodel::operation_id::client::ENROLLMENT_REQUEST;
            let mut event = datamodel::block::WriteEvent {
                header: write
                    .signing_event(operation, None)
                    .map_err(|_| "invalid enrollment")?
                    .header,
                mutations: write.mutations.clone(),
                signature: None,
            };
            auth::authority::redeem(tenant, &ctx.issuer_key, fragment, id, &mut event)
                .ok_or("invalid node invite signature")?;
            let signature = auth::authority::sign_enrollment(tenant, &event, &seed)
                .ok_or("cannot sign enrollment")?;
            write.signature = event.signature;
            let csr = key
                .enrollment_request(&auth::vault::node_public_key(&seed).0)
                .ok_or("cannot sign worker CSR")?;
            (String::new(), csr, Some(signature))
        }
    };
    Ok(p::Enrollment {
        invite,
        write,
        worker_signature,
        certificate_request,
        cluster_protocol_version: PROTOCOL,
    })
}

async fn enroll(cfg: &Config, link: &Invite, key: &Secondary) -> Result<p::NodeCertificate> {
    let mut roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = &cfg.web_ca {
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
                    let request = enrollment_request(cfg, link, key, &client).await?;
                    client.enrollment_request(request).await?;
                    log::info!(target: "opendeploy", "Enrollment requested");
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
    let key_path = dir.join("key.pem");
    let key = Secondary::from_key(Credential(fs::read(&key_path)?))
        .ok_or("invalid existing worker key")?;
    log::info!(target: "opendeploy", "Worker identity {}", key.identifier);
    let id_path = dir.join("node.id");
    if id_path.try_exists()? {
        let mut cert = Certificate {
            ca_pem: fs::read(dir.join("ca.pem"))?,
            certificate_pem: fs::read(dir.join("cert.pem"))?,
            not_after: 0,
        };
        if cfg.invite.is_none() && key.holds_go_certificate(&cert, now()) {
            let v = http2::renew_certificate(&cfg.cluster, "primary", tls(cfg)?).await?;
            cert.certificate_pem = v.certificate_pem.clone();
            update(
                cfg,
                Certificate {
                    ca_pem: v.ca_pem,
                    certificate_pem: v.certificate_pem,
                    not_after: v.not_after,
                },
            )?;
            log::info!(
                target: "opendeploy",
                "Took a certificate named by the node key for the one the Go primary issued"
            );
        }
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
    if let Link::Signed { tenant, origin, .. } = &link.link {
        let pins = format!("{}\n{origin}", hex::encode(tenant));
        persist(&dir.join("authority"), pins.as_bytes())?;
    }
    persist(&dir.join("ca.pem"), &cert.ca_pem)?;
    persist(&dir.join("cert.pem"), &cert.certificate_pem)?;
    persist(&id_path, accepted.node_id.to_string().as_bytes())?;
    log::info!(target: "opendeploy", "Enrolled node {}", accepted.node_id);
    Ok(Identity {
        id: accepted.node_id,
        identifier: key.identifier,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use application::pki::{Authority, Material, NodeKey};
    use client::{Frame, protocol::framing};
    use tokio::net::TcpListener;
    use tokio_rustls::{
        TlsAcceptor,
        rustls::{
            ServerConfig, crypto::ring, pki_types::PrivateKeyDer, server::WebPkiClientVerifier,
        },
    };

    fn go_certificate(ca: &Authority, name: &str, key: &Credential) -> Vec<u8> {
        use openssl::{
            asn1::Asn1Time,
            bn::BigNum,
            hash::MessageDigest,
            pkey::PKey,
            x509::{
                X509, X509Builder, X509NameBuilder,
                extension::{ExtendedKeyUsage, KeyUsage},
            },
        };
        let issuer = X509::from_pem(&ca.certificate).unwrap();
        let mut subject = X509NameBuilder::new().unwrap();
        subject.append_entry_by_text("CN", name).unwrap();
        let mut b = X509Builder::new().unwrap();
        b.set_version(2).unwrap();
        let serial = BigNum::from_u32(7).unwrap().to_asn1_integer().unwrap();
        b.set_serial_number(&serial).unwrap();
        b.set_subject_name(&subject.build()).unwrap();
        b.set_issuer_name(issuer.subject_name()).unwrap();
        b.set_pubkey(&PKey::private_key_from_pem(&key.0).unwrap())
            .unwrap();
        b.set_not_before(&Asn1Time::from_unix(now() / 1000 - 60).unwrap())
            .unwrap();
        b.set_not_after(&Asn1Time::days_from_now(365).unwrap())
            .unwrap();
        let usage = KeyUsage::new().critical().digital_signature().build();
        b.append_extension(usage.unwrap()).unwrap();
        let purpose = ExtendedKeyUsage::new().client_auth().build();
        b.append_extension(purpose.unwrap()).unwrap();
        let ca_key = PKey::private_key_from_pem(&ca.key.0).unwrap();
        b.sign(&ca_key, MessageDigest::null()).unwrap();
        b.build().to_pem().unwrap()
    }

    async fn renewal(listener: &TcpListener, primary: &Material, reply: &Certificate) {
        #[expect(deprecated, reason = "ring is the provider this workspace links")]
        let provider = Arc::new(ring::default_provider());
        let mut roots = RootCertStore::empty();
        let ca = CertificateDer::from_pem_slice(&primary.ca.certificate).unwrap();
        roots.add(ca).unwrap();
        let verifier = WebPkiClientVerifier::builder_with_provider(roots.into(), provider.clone())
            .build()
            .unwrap();
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_client_cert_verifier(verifier)
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(&primary.primary_certificate).unwrap()],
                PrivateKeyDer::from_pem_slice(&primary.primary_key.0).unwrap(),
            )
            .unwrap();
        config.alpn_protocols = vec![b"h2".to_vec()];
        let (socket, _) = listener.accept().await.unwrap();
        let stream = TlsAcceptor::from(Arc::new(config))
            .accept(socket)
            .await
            .unwrap();
        let mut h2 = h2::server::handshake(stream).await.unwrap();
        let (request, mut respond) = h2.accept().await.unwrap().unwrap();
        assert_eq!(request.uri().path(), "/renewal");
        let mut output = respond
            .send_response(http::Response::new(()), false)
            .unwrap();
        tokio::spawn(async move { while h2.accept().await.is_some() {} });
        let mut input = request.into_body();
        let mut decoder = framing::StreamDecoder::default();
        let frame = loop {
            if let Some(body) = decoder.next(framing::SESSION_LIMIT).unwrap() {
                break Frame::decode(&body).unwrap();
            }
            let bytes = input.data().await.unwrap().unwrap();
            input.flow_control().release_capacity(bytes.len()).unwrap();
            decoder.push(&bytes);
        };
        assert!(matches!(
            frame.message,
            client::Message::RenewCertificate(msg::RenewCertificate::Request(_))
        ));
        let answer = Frame {
            id: frame.id,
            message: msg::RenewCertificate::Result(p::RenewedCertificate {
                ca_pem: reply.ca_pem.clone(),
                certificate_pem: reply.certificate_pem.clone(),
                not_after: reply.not_after,
            })
            .into(),
        }
        .encode();
        let mut wire = framing::prefix(&answer).unwrap().to_vec();
        wire.extend_from_slice(&answer);
        output.send_data(bytes::Bytes::from(wire), false).unwrap();
        input.data().await;
    }

    #[tokio::test]
    async fn a_member_adopted_from_a_go_worker_exchanges_its_certificate_once() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let primary = Material::generate("first", now()).unwrap();
        let machine = Secondary::generate().unwrap();
        let old = go_certificate(&primary.ca, "coflip-prod", &machine.key);
        let (key, name) = NodeKey::from_go_peer(&primary.ca.certificate, &old, now()).unwrap();
        assert_eq!(name, "coflip-prod");
        let member = tmp.path().join("member");
        fs::create_dir(&member)?;
        fs::write(member.join("key.pem"), &machine.key.0)?;
        fs::write(member.join("ca.pem"), &primary.ca.certificate)?;
        fs::write(member.join("cert.pem"), &old)?;
        fs::write(member.join("node.id"), "1")?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let cfg = Config {
            data: tmp.path().to_owned(),
            cluster: listener.local_addr()?.to_string(),
            primary: None,
            underlay_address: None,
            web_ca: None,
            releases: None,
            invite: None,
            reconciler: "opendeploy-reconciler".into(),
            enroll_only: false,
            observe_only: false,
        };
        let wait = Duration::from_secs(5);

        let other = Secondary::generate().unwrap();
        let other = NodeKey::from_request(&other.request).unwrap();
        let wrong = primary.ca.issue(&other, now()).unwrap();
        let (_, refused) = tokio::time::timeout(wait, async {
            tokio::join!(renewal(&listener, &primary, &wrong), acquire(&cfg))
        })
        .await?;
        assert!(refused.is_err());
        assert_eq!(fs::read(member.join("cert.pem"))?, old);

        let issued = primary.ca.issue(&key, now()).unwrap();
        let (_, identity) = tokio::time::timeout(wait, async {
            tokio::join!(renewal(&listener, &primary, &issued), acquire(&cfg))
        })
        .await?;
        let identity = identity?;
        assert_eq!(
            (identity.id, &identity.identifier),
            (1, &machine.identifier)
        );
        assert_eq!(fs::read(member.join("cert.pem"))?, issued.certificate_pem);

        drop(listener);
        let identity = acquire(&cfg).await?;
        assert_eq!(
            (identity.id, &identity.identifier),
            (1, &machine.identifier)
        );
        Ok(())
    }
    #[test]
    fn installation_preserves_the_identity_and_rejects_missing_member_keys() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let data = tmp.path();
        initialize_identity(data)?;
        let files = ["member/key.pem", "member/signing.key", "wireguard.key"];
        let before = files.map(|name| fs::read(data.join(name)).unwrap());
        initialize_identity(data)?;
        assert_eq!(before, files.map(|name| fs::read(data.join(name)).unwrap()));
        fs::write(data.join("member/node.id"), "2")?;
        fs::remove_file(data.join("member/signing.key"))?;
        assert!(initialize_identity(data).is_err());
        Ok(())
    }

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

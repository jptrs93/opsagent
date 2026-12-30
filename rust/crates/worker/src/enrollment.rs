use crate::{Config, PROTOCOL, Result, VERSION, now};
use application::local::persist;
use application::{Credential, pki::Secondary};
use auth::node::MachineKeys;
use client::{http2, msg, payload as p};
use datamodel::{block::AuthorKind, entities::core::*, operations::Mutation, wire::CheckpointPin};
use sha2::{Digest, Sha256};
use std::{env, fs, io, net::IpAddr, path::Path, process::Command, sync::Arc, time::Duration};
use tokio_rustls::rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use url::Url;

pub(crate) struct Identity {
    pub(crate) id: u64,
    pub(crate) key: Secondary,
}

pub(crate) fn tls_key(machine_keys: &MachineKeys) -> Secondary {
    Secondary::of(machine_keys).expect("validated TLS scalar")
}

pub(crate) fn participant_tls(pins: Vec<[u8; 32]>, key: &Secondary) -> Result<Arc<ClientConfig>> {
    let leaf = key
        .local_certificate(now())
        .ok_or("missing local TLS identity")?;
    Ok(http2::participant_identity(pins, &leaf, &key.key.0)?)
}

pub fn initialize_identity(data: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = data.join("member");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    if dir.join("evicted").try_exists()? {
        return Err("this node was evicted, reinstall to create a new identity".into());
    }
    // Never generate fresh keys for an existing membership.
    if (dir.join("node.id").try_exists()?
        || dir.join("cert.pem").try_exists()?
        || data.join("principal.id").try_exists()?)
        && !data.join(MachineKeys::FILE).is_file()
    {
        return Err("missing installed worker keys".into());
    }
    application::local::machine_keys(data)?;
    Ok(())
}

pub(crate) struct Invite {
    endpoint: Url,
    id: u64,
    fragment: Credential,
    tenant: [u8; 32],
}

impl Invite {
    /// `tenant` is the cluster ID that the worker pinned. A worker that
    /// pinned a checkpoint alone takes the cluster of the link and compares
    /// it with the cluster of the checkpoint once that is verified.
    fn parse(input: &str, tenant: Option<[u8; 32]>) -> Result<Self> {
        let mut url = Url::parse(input)?;
        let scheme = match url.scheme() {
            "https" => "wss",
            "http" if url.domain() == Some("localhost") => "ws",
            _ => return Err("node invitations require HTTPS or localhost".into()),
        };
        if url.path() != "/node-invite/"
            || url.query().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("invalid node invite URL".into());
        }
        let fragment = Credential(
            url.fragment()
                .ok_or("missing signed node invite")?
                .as_bytes()
                .to_vec(),
        );
        let (cluster, id, _) = auth::authority::node_link(&fragment).ok_or("invalid node link")?;
        if tenant.is_some_and(|tenant| tenant != cluster) {
            return Err("invite cluster mismatch".into());
        }
        url.set_scheme(scheme).map_err(|_| "invalid web origin")?;
        url.set_path("/tunnel");
        url.set_fragment(None);
        Ok(Self {
            endpoint: url,
            id,
            fragment,
            tenant: cluster,
        })
    }
}

/// A pin authenticates enrolment and the control decisions that follow: the
/// cluster ID, or the digest of a checkpoint, which the worker never moves.
/// Only an explicit replay policy asks the worker to follow core history.
pub fn configure_trust(
    data: &Path,
    invite: Option<&str>,
    genesis: Option<&str>,
    checkpoint: Option<&str>,
    verify_history: bool,
) -> Result<()> {
    let saved = crate::store::trust(data)?;
    let supplied = genesis
        .map(hex::decode)
        .transpose()?
        .map(|bytes| <[u8; 32]>::try_from(bytes).map_err(|_| "expected a 32-byte genesis digest"))
        .transpose()?;
    if saved.genesis.is_some() && supplied.is_some() && saved.genesis != supplied {
        return Err("configured genesis conflicts with installed worker".into());
    }
    let checkpoint = checkpoint
        .map(crate::store::checkpoint_pin)
        .transpose()?
        .filter(|pin| saved.checkpoint.as_ref() != Some(pin));
    // The store of an enrolled worker holds its decisions from its anchor.
    if checkpoint.is_some()
        && (saved.checkpoint.is_some() || data.join("member/node.id").try_exists()?)
    {
        return Err("configured checkpoint conflicts with installed worker".into());
    }
    let pinned = checkpoint.is_some() || saved.checkpoint.is_some();
    if pinned && (verify_history || saved.verify_history) {
        return Err(
            "--trusted-checkpoint excludes --verify-history, which verifies from block 1".into(),
        );
    }
    let cluster = supplied.or(saved.genesis);
    if cluster.is_none() && verify_history {
        return Err("provide --trusted-genesis for history verification".into());
    }
    if cluster.is_none() && invite.is_some() && !pinned {
        return Err("provide --trusted-genesis or --trusted-checkpoint for enrolment".into());
    }
    if let Some(url) = invite {
        Invite::parse(url, cluster)?;
    }
    if let Some(pin) = checkpoint {
        let line = format!("{}:{}", pin.control_seq.0, hex::encode(pin.digest));
        persist(&data.join("member/checkpoint"), line.as_bytes())?;
    }
    let authority = data.join("member/authority");
    let genesis = data.join("member/genesis");
    if let Some(pin) = cluster
        && !authority.try_exists()?
    {
        if verify_history {
            persist(&authority, hex::encode(pin).as_bytes())?;
        } else if !genesis.try_exists()? && (invite.is_some() || supplied.is_some()) {
            persist(&genesis, hex::encode(pin).as_bytes())?;
        }
    }
    Ok(())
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
        version: crate::running_version(),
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

async fn node(
    cfg: &Config,
    link: &Invite,
    key: &Secondary,
    machine_keys: &MachineKeys,
) -> Result<Node> {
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
        signing_key: machine_keys.signing_key(),
        enrollment_signature: Some(machine_keys.sign_enrollment(
            &link.tenant,
            link.id,
            &key.fingerprint,
        )),
        id: 0,
        status: NodeLifecycleStatus::EnrollmentRequested,
        operator: NodeOperator {
            name: Label(machine_keys.signing_key().fingerprint()),
            enrolled_time: None,
        },
        reported: NodeReported {
            tls_key_fingerprint: key.fingerprint,
            underlay_address: underlay(addr),
            wg_public_key: machine_keys.wireguard_public_key(),
            host_addresses: vec![],
            architecture: Some(match env::consts::ARCH {
                "x86_64" => CpuArchitecture::Amd64,
                "aarch64" => CpuArchitecture::Arm64,
                _ => return Err("unsupported architecture".into()),
            }),
            capacity: Some(capacity(&cfg.data)?),
            release: Some(release(&cfg.data)?),
        },
        invite: Some(link.id),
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
    machine_keys: &MachineKeys,
    client: &client::Client,
) -> Result<p::Enrollment> {
    let n = node(cfg, link, key, machine_keys).await?;
    let mut write = p::ProposedWrite {
        signing_context_hint: None,
        header: p::ProposalHeader {
            author_kind: AuthorKind::NodeInvite,
            author: link.id,
            session: None,
            author_time: now(),
            operation_id: datamodel::operation_id::client::ENROLLMENT_REQUEST,
            nonce: p::ProposedWrite::fresh_nonce(),
        },
        mutations: vec![Mutation::Create(n.into()).into()],
        signature: None,
    };
    let request = auth::authority::signed_link_check(&link.fragment, write.header.operation_id)
        .ok_or("invalid node invite")?;
    let ctx = client.check_signed_link(request).await?;
    if ctx.tenant != link.tenant {
        return Err("invite cluster mismatch".into());
    }
    write.header.author_time = ctx.issued_at;
    let mut event = datamodel::block::WriteEvent {
        header: write.header.clone().into(),
        mutations: write.mutations.clone(),
        signature: None,
    };
    auth::authority::redeem(&link.tenant, &ctx.copy_key, &link.fragment, &mut event)
        .ok_or("invalid node invite signature")?;
    write.signature = event.signature;
    Ok(p::Enrollment {
        write,
        certificate_request: key.request.clone(),
        cluster_protocol_version: PROTOCOL,
    })
}

pub(crate) async fn public_client(
    endpoint: &Url,
    web_ca: Option<&Path>,
) -> Result<(client::Client, impl Future<Output = ()> + use<>)> {
    let mut roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = web_ca {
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
        endpoint.as_str(),
        None,
        true,
        Some(tokio_tungstenite::Connector::Rustls(Arc::new(tls))),
    )
    .await?;
    let (client, driver) = client::websocket::attach(socket);
    Ok((client, async move {
        let _ = driver.await;
    }))
}

pub(crate) async fn collect(
    endpoint: &Url,
    web_ca: Option<&Path>,
    key: &Secondary,
    checkpoint: Option<&CheckpointPin>,
    enrollment: Option<(&Config, &Invite, &MachineKeys)>,
) -> Result<p::EnrollmentAccepted> {
    let (client, driver) = public_client(endpoint, web_ca).await?;
    let poll = async {
        loop {
            let mut status = client.enrollment_status(p::CertificateRequest {
                certificate_request: key.request.clone(),
                cluster_protocol_version: PROTOCOL,
                software_version: VERSION.to_owned(),
                checkpoint: checkpoint.cloned(),
            })?;
            use msg::EnrollmentStatus::*;
            match status.next().await? {
                Accepted(accepted) => return Ok(*accepted),
                Pending(_) if enrollment.is_some() => (),
                Pending(_) => return Err("member is awaiting approval".into()),
                Rejected(_) => return Err("enrollment rejected".into()),
                Refused(e) => return Err(client::Error::from(e).into()),
                Unknown(_) => {
                    let (cfg, link, machine_keys) = enrollment.ok_or("unknown installed member")?;
                    let request = enrollment_request(cfg, link, key, machine_keys, &client).await?;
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

pub fn configure_principal(data: &Path, id: u32) -> Result<()> {
    if id == 0 || data.join("member/node.id").try_exists()? {
        return Err("expected a standalone principal".into());
    }
    let path = data.join("principal.id");
    if path.try_exists()? && fs::read_to_string(&path)?.trim() != id.to_string() {
        return Err("different installed principal".into());
    }
    persist(&path, id.to_string().as_bytes())?;
    Ok(())
}

pub(crate) async fn acquire(cfg: &Config) -> Result<Identity> {
    let dir = cfg.data.join("member");
    let machine_keys = application::local::machine_keys(&cfg.data)?;
    let key = tls_key(&machine_keys);
    log::info!(
        target: "opendeploy",
        "Worker identity {} signing key {}",
        machine_keys.signing_key().fingerprint(),
        hex::encode(&machine_keys.signing_key().public_key.0)
    );
    let principal = cfg.data.join("principal.id");
    if principal.try_exists()? {
        if cfg.invite.is_some() || dir.join("node.id").try_exists()? {
            return Err("conflicting worker and standalone identities".into());
        }
        let id = fs::read_to_string(principal)?.trim().parse()?;
        return Ok(Identity {
            id: engine::hosting::principal_route(id),
            key,
        });
    }
    let id_path = dir.join("node.id");
    if id_path.try_exists()? {
        let id = fs::read_to_string(&id_path)?.trim().parse()?;
        return Ok(Identity { id, key });
    }
    let invite = cfg.invite.as_deref().ok_or("missing node invite")?;
    let trust = crate::store::trust(&cfg.data)?;
    if trust.genesis.is_none() && trust.checkpoint.is_none() {
        return Err("missing trusted genesis or checkpoint".into());
    }
    let link = Invite::parse(invite, trust.genesis)?;
    let accepted = collect(
        &link.endpoint,
        cfg.web_ca.as_deref(),
        &key,
        trust.checkpoint.as_ref(),
        Some((cfg, &link, &machine_keys)),
    )
    .await?;
    persist(
        &dir.join("recovery-endpoint"),
        link.endpoint.as_str().as_bytes(),
    )?;
    accept(cfg, link.tenant, trust.checkpoint.as_ref(), key, accepted)
}

fn accept(
    cfg: &Config,
    tenant: [u8; 32],
    checkpoint: Option<&CheckpointPin>,
    key: Secondary,
    accepted: p::EnrollmentAccepted,
) -> Result<Identity> {
    validate(&tenant, checkpoint, &accepted, |_| ())?;
    let mut store = crate::store::Store::open(cfg, accepted.node_id)?;
    store.save_control(Some(&accepted.control), true)?;
    store.remember_routes(&accepted.connectivity)?;
    persist(
        &cfg.data.join("member/node.id"),
        accepted.node_id.to_string().as_bytes(),
    )?;
    log::info!(target: "opendeploy", "Enrolled node {}", accepted.node_id);
    Ok(Identity {
        id: accepted.node_id,
        key,
    })
}

/// `reached` sees each position of the control of the answer.
pub(crate) fn validate(
    tenant: &[u8; 32],
    checkpoint: Option<&CheckpointPin>,
    accepted: &p::EnrollmentAccepted,
    reached: impl FnMut(&control::Verified),
) -> Result<()> {
    let position = crate::store::verify(Some(tenant), checkpoint, &accepted.control, reached)?;
    if accepted.node_id == 0
        || control::leader(&position.state)
            .keys
            .tls_key_fingerprint
            .is_none()
    {
        return Err("missing leader identity or invalid node ID".into());
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use application::pki::NodeKey;
    fn keys(data: &Path) -> (NodeSigningKey, [u8; 32], [u8; 32]) {
        let machine_keys = application::local::machine_keys(data).unwrap();
        (
            machine_keys.signing_key(),
            tls_key(&machine_keys).fingerprint,
            machine_keys.wireguard_public_key(),
        )
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_restart_preserves_the_key_file_and_all_public_keys() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let data = tmp.path();
        initialize_identity(data)?;
        assert_eq!(files(data), ["member", "node.keys"]);
        assert!(files(&data.join("member")).is_empty());
        let machine_keys = fs::read(data.join("node.keys"))?;
        let before = keys(data);
        initialize_identity(data)?;
        assert_eq!(fs::read(data.join("node.keys"))?, machine_keys);
        assert_eq!(keys(data), before);
        assert_eq!(files(data), ["member", "node.keys"]);
        assert!(files(&data.join("member")).is_empty());

        fs::write(data.join("member/node.id"), "2")?;
        initialize_identity(data)?;
        fs::remove_file(data.join("node.keys"))?;
        assert!(initialize_identity(data).is_err());
        assert_eq!(files(data), ["member"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_node_signs_its_public_keys_at_enrolment() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut cfg = crate::tests::config(&tmp);
        cfg.underlay_address = Some([10, 0, 0, 2].into());
        initialize_identity(&cfg.data)?;
        let machine_keys = application::local::machine_keys(&cfg.data)?;
        let key = tls_key(&machine_keys);
        let link = Invite {
            endpoint: Url::parse("wss://192.0.2.1:8040/tunnel")?,
            id: 45,
            fragment: Credential(vec![]),
            tenant: [2; 32],
        };
        let node = node(&cfg, &link, &key, &machine_keys).await?.unredacted;
        assert_eq!(
            (
                node.signing_key.clone(),
                node.reported.tls_key_fingerprint,
                node.reported.wg_public_key
            ),
            keys(&cfg.data)
        );
        assert_eq!(
            node.operator.name.0,
            machine_keys.signing_key().fingerprint()
        );
        assert_eq!(
            NodeKey::from_request(&key.request).unwrap().fingerprint(),
            &node.reported.tls_key_fingerprint
        );
        assert!(auth::node::verify_enrollment(&link.tenant, &node));
        assert!(!auth::node::verify_enrollment(&[3; 32], &node));
        let mut other = node.clone();
        other.invite = Some(46);
        assert!(!auth::node::verify_enrollment(&link.tenant, &other));
        let mut other = node;
        other.reported.wg_public_key[0] ^= 1;
        assert!(!auth::node::verify_enrollment(&link.tenant, &other));
        Ok(())
    }

    #[test]
    fn collection_verifies_and_saves_control_before_membership() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let cfg = crate::tests::config(&tmp);
        initialize_identity(&cfg.data)?;
        let dir = cfg.data.join("member");
        let key = || tls_key(&application::local::machine_keys(&cfg.data).unwrap());
        let founding = control::Founding {
            ..crate::tests::founding(
                1,
                datamodel::control::WriteTrust::TrustedLeader,
                crate::tests::root().bundle(),
            )
        };
        let (write, genesis) = crate::tests::founded(&founding);
        let tenant = genesis.cluster_id;
        fs::write(dir.join("genesis"), hex::encode(tenant))?;
        let reply = || p::EnrollmentAccepted {
            control: crate::tests::sequence(1, std::slice::from_ref(&write)),
            node_id: 2,
            node_name: "worker".into(),
            connectivity: Default::default(),
        };
        assert!(accept(&cfg, [9; 32], None, key(), reply()).is_err());
        let mut missing = reply();
        missing.control.writes.clear();
        assert!(accept(&cfg, tenant, None, key(), missing).is_err());
        assert!(!dir.join("node.id").exists() && !dir.join("ca.pem").exists());
        assert_eq!(accept(&cfg, tenant, None, key(), reply())?.id, 2);
        let store = crate::store::Store::open(&cfg, 2)?;
        assert_eq!(store.control()?, &genesis);
        assert!(
            store
                .db
                .get(worker_store::series::CONTROL, &1u64.to_be_bytes())?
                .is_some()
        );
        drop(store);
        assert!(!dir.join("ca.pem").exists());
        Ok(())
    }

    #[test]
    fn invite_authentication_stays_inside_the_tunnel() -> Result<()> {
        let tenant = [2; 32];
        let machine_keys = MachineKeys::from_file(&[3; 128]).unwrap();
        let issuer = machine_keys.signer();
        let key = UserSigningKey {
            id: 1,
            user_key_id: 1,
            user_id: 1,
            status: UserSigningKeyStatus::Active,
            lifetime: 1000,
            public_key: machine_keys.signing_key().public_key.0.try_into().unwrap(),
        };
        let copy = auth::authority::copy_node_link(&tenant, &issuer, &key, 1, 45).unwrap();
        let copy = copy.fragment(99);
        let fragment = std::str::from_utf8(&copy.0)?;
        let url = format!("https://192.0.2.1:8040/node-invite/#{fragment}");
        assert_eq!(fragment.len(), 107); // 80 bytes, unpadded base64url.
        let invite = Invite::parse(&url, Some(tenant))?;
        assert_eq!(invite.id, 45);
        let check = auth::authority::signed_link_check(
            &invite.fragment,
            datamodel::operation_id::client::ENROLLMENT_REQUEST,
        )
        .unwrap();
        assert_eq!(check.key_id, 99);
        assert!(Invite::parse(&url, Some([99; 32])).is_err());
        assert_eq!(Invite::parse(&url, None)?.tenant, tenant);
        assert_eq!(invite.endpoint.as_str(), "wss://192.0.2.1:8040/tunnel");
        let pinned = Some(tenant);
        assert!(Invite::parse("https://example.org/node-invite/n_2.x", pinned).is_err());
        assert!(Invite::parse(&url.replace("https:", "http:"), pinned).is_err());
        assert!(Invite::parse(&url.replace('#', "?ca=other#"), pinned).is_err());
        let trust = |genesis, checkpoint, verify_history| crate::store::Trust {
            genesis,
            checkpoint,
            verify_history,
        };
        let cluster = hex::encode(tenant);
        let checkpoint = format!("3:{}", hex::encode([9; 32]));
        let other = format!("4:{}", hex::encode([9; 32]));
        let pin = CheckpointPin {
            control_seq: datamodel::control::EntityVersion(3),
            digest: [9; 32],
        };
        let tmp = tempfile::tempdir()?;
        let data = tmp.path();
        initialize_identity(data)?;
        assert!(configure_trust(data, Some(&url), None, None, false).is_err());
        assert!(configure_trust(data, None, None, None, true).is_err());
        assert!(configure_trust(data, None, Some(&cluster), Some("3"), false).is_err());
        assert!(configure_trust(data, None, Some(&cluster), Some(&checkpoint), true).is_err());
        configure_trust(data, Some(&url), Some(&cluster), None, false)?;
        assert_eq!(crate::store::trust(data)?, trust(pinned, None, false));
        assert!(configure_trust(data, None, Some(&hex::encode([7; 32])), None, true).is_err());
        configure_trust(data, None, None, None, true)?;
        configure_trust(data, None, None, None, false)?;
        assert_eq!(crate::store::trust(data)?, trust(pinned, None, true));
        assert!(configure_trust(data, None, None, Some(&checkpoint), false).is_err());
        assert_eq!(crate::store::trust(data)?, trust(pinned, None, true));

        // A checkpoint alone admits the link and stays the pin of the worker.
        let tmp = tempfile::tempdir()?;
        let data = tmp.path();
        initialize_identity(data)?;
        configure_trust(data, Some(&url), None, Some(&checkpoint), false)?;
        assert_eq!(
            crate::store::trust(data)?,
            trust(None, Some(pin.clone()), false)
        );
        configure_trust(data, None, None, Some(&checkpoint), false)?;
        assert!(configure_trust(data, None, None, Some(&other), false).is_err());
        assert!(configure_trust(data, None, Some(&cluster), None, true).is_err());
        configure_trust(data, None, Some(&cluster), None, false)?;
        assert_eq!(crate::store::trust(data)?, trust(pinned, Some(pin), false));

        // An enrolled worker keeps the anchor that its store was filled from.
        let tmp = tempfile::tempdir()?;
        let data = tmp.path();
        initialize_identity(data)?;
        configure_trust(data, None, Some(&cluster), None, false)?;
        fs::write(data.join("member/node.id"), "2")?;
        assert!(configure_trust(data, None, None, Some(&checkpoint), false).is_err());
        assert_eq!(crate::store::trust(data)?, trust(pinned, None, false));
        Ok(())
    }
}

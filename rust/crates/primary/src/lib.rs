//! Self-hosted, single-tenant primary.
mod archive;
mod genesis;
mod storage;

use anyhow::{Context, Result, ensure};
use blocklog::TenantId;
use datamodel::{
    block::Block,
    entities::core::{CustodySuite, NonEmptyBytes, PublicListenerTls},
};
use edge::{certificates, cluster, listeners::Watch, names::Names, web};
use engine::{Engine, EntityChanges, Proposal};
use runtime::{Host, Runtime, Services, assets, passkey, vault::Vault};
use std::{
    fs, io,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};
use tokio::{net::TcpListener, task::JoinSet};
use tokio_rustls::{TlsAcceptor, rustls::ServerConfig};

fn custody_suite(name: &str) -> Result<CustodySuite, String> {
    match name {
        "standard" => Ok(CustodySuite::Standard),
        "tdh2a" => Ok(CustodySuite::Tdh2a),
        _ => Err("expected standard or tdh2a".into()),
    }
}

fn parse_trust(name: &str) -> Result<datamodel::entities::core::WriteTrust, String> {
    use datamodel::entities::core::WriteTrust::*;
    match name {
        "trusted-primary" => Ok(TrustedPrimary),
        "verified-writes" => Ok(VerifiedWrites),
        _ => Err("expected trusted-primary or verified-writes".into()),
    }
}

pub use engine::control::ControlVerification;
pub fn parse_verification(name: &str) -> Result<ControlVerification, String> {
    use engine::control::ControlVerification::*;
    match name {
        "required" => Ok(Required),
        "warn" => Ok(Warn),
        "disabled" => Ok(Disabled),
        _ => Err("expected required, warn or disabled".into()),
    }
}

fn enabled() -> bool {
    true
}

#[derive(clap::Args, Debug, serde::Serialize, serde::Deserialize)]
pub struct Options {
    #[arg(long, default_value = "/var/lib/opendeploy")]
    #[serde(skip)]
    pub data: PathBuf,
    /// Immutable inner encryption suite at creation (standard or tdh2a).
    #[arg(long,value_parser=custody_suite)]
    #[serde(skip)]
    pub custody: Option<CustodySuite>,
    /// Initial policy only. Subsequent changes require a control decision.
    #[arg(long, value_parser = parse_trust)]
    #[serde(skip)]
    pub write_trust: Option<datamodel::entities::core::WriteTrust>,
    /// Check control signatures in local history. Live decisions always require proof.
    #[arg(long, value_parser = parse_verification, default_value = "required")]
    #[serde(skip)]
    pub control_verification: ControlVerification,
    #[arg(long)]
    pub web: Option<PathBuf>,
    #[arg(long)]
    pub releases: Option<PathBuf>,
    /// Initial listener addresses. Subsequent starts follow committed settings.
    #[arg(long)]
    #[serde(skip)]
    pub http: Option<String>,
    #[arg(long)]
    #[serde(skip)]
    pub https: Option<String>,
    #[arg(long)]
    #[serde(skip)]
    pub cluster: Option<String>,
    #[arg(long)]
    pub cert: Option<PathBuf>,
    #[arg(long)]
    pub key: Option<PathBuf>,
    /// Optional public CA for workloads using a privately issued HTTPS certificate.
    #[arg(long)]
    pub web_ca: Option<PathBuf>,
    /// Public WebAuthn origin, including the port when nonstandard.
    #[arg(long)]
    pub origin: Option<String>,
    #[arg(long, default_value = "127.0.0.1")]
    pub underlay_address: IpAddr,
    /// Recover the local master from the current root key after a restore.
    #[arg(long)]
    #[serde(skip)]
    pub root_key_file: Option<PathBuf>,
    #[arg(long)]
    pub backup_directory: Option<PathBuf>,
    /// Found the cluster with a node that has no containers capability.
    /// The capabilities of a node are fixed, so later starts read them from
    /// the node.
    #[arg(long = "no-local-worker", action = clap::ArgAction::SetFalse)]
    #[serde(skip, default = "enabled")]
    pub local_worker: bool,
}

#[derive(Default)]
struct LocalHost {
    trusted_anchor: Option<datamodel::entities::core::BlockReference>,
    signing_origin: Option<(String, String)>,
    vault: Vault,
    archive: Arc<archive::Archive>,
    directory: Arc<cluster::Directory>,
    watch: Option<Watch>,
}

impl Host for LocalHost {
    fn signing_origin(&self, _: TenantId) -> Option<(&str, &str)> {
        self.signing_origin
            .as_ref()
            .map(|(rp, origin)| (rp.as_str(), origin.as_str()))
    }

    fn vault(&self, _: TenantId) -> Option<&Vault> {
        Some(&self.vault)
    }
    fn published(
        &self,
        id: TenantId,
        engine: &Engine,
        changes: &EntityChanges,
    ) -> engine::Result<()> {
        if changes.contains_key(&engine::series::SYSTEM_CONFIG) {
            self.archive.refresh(engine, id, self);
        }
        self.directory.refresh(id, engine, Some(changes), self)?;
        self.watch.as_ref().unwrap().published(engine, changes)
    }
    fn sign(&self, id: TenantId, proposal: &Proposal) -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(
            self.vault
                .current()
                .unwrap()
                .signer()
                .sign(&proposal.seal_digest(&id))
                .as_ref()
                .to_vec(),
        ))
    }
    fn verify(&self, id: &TenantId, block: &Block) -> engine::Result<()> {
        let master = self.vault.current().unwrap();
        let reference = engine::control::reference(block.epoch, block.block_seq, &block.seal);
        if block.seal.signature.is_empty() && self.trusted_anchor.as_ref() == Some(&reference) {
            return Ok(());
        }
        engine::control::verify(
            &master.signing_public_key(),
            &engine::control::seal_digest(id, &reference),
            &NonEmptyBytes(block.seal.signature.clone()),
        )
    }
}

fn configured_tls(options: &Options) -> Result<TlsAcceptor> {
    let mut pem = fs::read(options.cert.as_ref().context("HTTPS requires --cert")?)?;
    pem.push(b'\n');
    pem.extend(fs::read(
        options.key.as_ref().context("HTTPS requires --key")?,
    )?);
    tls(&pem)
}

fn tls(pem: &[u8]) -> Result<TlsAcceptor> {
    let certs = Arc::new(certificates::Certificates::default());
    certs.set_fallback(Some(
        certificates::certified(pem).context("invalid HTTPS certificate or key")?,
    ));
    #[expect(deprecated, reason = "ring is the provider linked in this workspace")]
    let mut provider = tokio_rustls::rustls::crypto::ring::default_provider();
    // rustls takes P-384 whenever both sides hold it, whatever the order
    // here. A browser sends a key share for X25519 alone, so with P-384
    // every handshake takes a second round trip.
    provider.kx_groups = {
        use tokio_rustls::rustls::crypto::ring::kx_group::{SECP256R1, X25519};
        vec![X25519, SECP256R1]
    };
    let mut config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(certs);
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

async fn bind(address: &str) -> Result<TcpListener> {
    let address = if address.starts_with(':') {
        format!("0.0.0.0{address}")
    } else {
        address.to_string()
    };
    TcpListener::bind(&address)
        .await
        .with_context(|| format!("bind {address}"))
}

/// Prepare a new cluster or verify a restored log before starting the service.
pub fn initialize(options: &Options) -> Result<()> {
    if options.https.is_some() {
        configured_tls(options)?;
    }
    let (log, writer) = storage::open_log(options)?;
    let result = storage::attach(options, &log, &mut LocalHost::default(), true)
        .and_then(|(tenant, _)| Ok(tenant.engine.close()?));
    drop(log);
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("log appender failed"))?;
    result
}

/// Start the companion role only after all listeners are bound. Either
/// role finishing shuts down the node, including the shared appender.
pub async fn run<F: Future<Output = Result<()>>>(
    options: Options,
    companion: impl FnOnce(SocketAddr, runtime::NodeSigner) -> F,
) -> Result<()> {
    let (log, writer) = storage::open_log(&options)?;
    let result = serve(options, log, companion).await;
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("log appender failed"))?;
    result
}

async fn serve<F: Future<Output = Result<()>>>(
    options: Options,
    log: blocklog::Appender,
    companion: impl FnOnce(SocketAddr, runtime::NodeSigner) -> F,
) -> Result<()> {
    let mut host = LocalHost::default();
    let (tenant, renew_in) = storage::attach(&options, &log, &mut host, false)?;
    let id = tenant.id;
    host.directory.refresh(id, &tenant.engine, None, &host)?;
    let directory = host.directory.clone();
    let watch = Watch::new(&tenant.engine)?;
    let addresses = watch.bound.clone().context("missing primary settings")?;
    let changed = watch.changed.clone();
    host.watch = Some(watch);
    let names = Arc::new(Names::default());
    names.set_default(Some(id));
    let cluster = bind(&addresses.cluster).await?;
    let listener = bind(&addresses.public).await?;
    let tls = match addresses.tls {
        PublicListenerTls::PlainHttp(_) => None,
        PublicListenerTls::CertificateSecret(cert) => {
            let secret = tenant.engine.setting_secret(&cert.bundle)?;
            let pem = host.unseal(id, cert.bundle.secret_id, &secret)?;
            Some(tls(&pem)?)
        }
        PublicListenerTls::LocalCa(_) | PublicListenerTls::Acme(_) => {
            Some(configured_tls(&options)?)
        }
    };
    let mut services = Services {
        releases: options.releases.clone(),
        assets: Arc::new(assets::Directory(options.data.join("assets"))),
        network: Some(
            application::discovery::Network::new(16.try_into().unwrap())
                .map_err(|e| anyhow::anyhow!("source discovery: {e:?}"))?,
        ),
        ..Services::default()
    };
    host.archive.refresh(&tenant.engine, id, &host);
    services.archives.insert(id, host.archive.clone());
    if let Some(dir) = options.backup_directory {
        services.backup = Some(runtime::backup::Config::Enabled(Arc::new(
            runtime::backup::Directory(dir),
        )));
    }
    let address = listener.local_addr()?;
    let scheme = if tls.is_some() { "https" } else { "http" };
    let inferred = format!("{scheme}://{address}");
    let url = passkey::Url::parse(options.origin.as_deref().unwrap_or(&inferred))?;
    let rp = url.host_str().context("origin must include a hostname")?;
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "invalid HTTP origin"
    );
    services.member_api = Some(datamodel::wire::ApiEndpoint {
        scheme: url.scheme().into(),
        host: rp.into(),
        port: url.port_or_known_default().unwrap().into(),
        ca_pem: options
            .web_ca
            .map(fs::read_to_string)
            .transpose()?
            .unwrap_or_default(),
    });
    if url.domain().is_some() && (url.scheme() == "https" || rp == "localhost") {
        let party = passkey::WebauthnBuilder::new(rp, &url)?.build()?;
        host.signing_origin = Some((rp.to_owned(), url.origin().ascii_serialization()));
        services.passkeys.insert(id, Arc::new(party));
    }
    // The local worker has the leader's node identity. Keep the signing
    // key in process and avoid writing a second secret to the member directory.
    let signer =
        runtime::NodeSigner::local(id, host.vault.current().context("locked primary")?.as_ref());
    let mut host = Some(host);
    let runtime = Runtime::start_with_services(
        log,
        2.try_into().unwrap(),
        vec![vec![tenant]],
        64.try_into().unwrap(),
        Arc::new(services),
        || host.take().unwrap(),
    )?;
    let site = Arc::new(web::Site {
        web: options.web.or_else(|| {
            web::EMBEDDED
                .is_empty()
                .then(|| "frontend-rust/dist".into())
        }),
        releases: options.releases,
        published: installer::PUBLISHED,
    });
    let mut tasks = JoinSet::new();
    let mut endpoint = cluster.local_addr()?;
    log::info!(target: "opendeploy", "Cluster listening on {endpoint}");
    if endpoint.ip().is_unspecified() {
        endpoint.set_ip(if endpoint.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    tasks.spawn(cluster::serve(cluster, names, directory, runtime.gateway()));
    log::info!(target: "opendeploy", "Listening on {scheme}://{address}");
    tasks.spawn(web::serve(listener, tls, runtime.gateway(), id, site));
    let result = tokio::select! {
        result = companion(endpoint,signer) => result,
        _ = changed.notified() => {
            log::info!(target: "opendeploy", "Listener addresses changed, restarting");
            Ok(())
        }
        _ = tokio::time::sleep(renew_in) => {
            log::info!(target: "opendeploy", "Cluster certificate renewal due, restarting");
            Ok(())
        }
        done = tasks.join_next() => done.unwrap().map_err(anyhow::Error::from).and_then(|r| Ok(r?)),
    };
    tasks.shutdown().await;
    runtime.shutdown()?;
    result
}

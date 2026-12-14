//! Self-hosted, single-tenant primary.
mod archive;
mod genesis;
mod storage;

use anyhow::{Context, Result, ensure};
use blocklog::TenantId;
use clap::Parser;
use datamodel::{block::Block, entities::core::NonEmptyBytes};
use edge::{certificates, cluster, listeners::Watch, names::Names, web};
use engine::{Engine, EntityChanges, Proposal};
use runtime::{Host, Runtime, Services, assets, passkey, vault::Vault};
use std::{fs, io, net::IpAddr, path::PathBuf, sync::Arc};
use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
    task::JoinSet,
};
use tokio_rustls::{TlsAcceptor, rustls::ServerConfig};

#[derive(Parser, Debug)]
#[command(version, about)]
struct Options {
    #[arg(long, default_value = "/var/lib/opendeploy")]
    data: PathBuf,
    #[arg(long, default_value = "frontend-rust/dist")]
    web: PathBuf,
    #[arg(long)]
    releases: Option<PathBuf>,
    /// Initial listener addresses. Subsequent starts follow committed settings.
    #[arg(long)]
    http: Option<String>,
    #[arg(long)]
    https: Option<String>,
    #[arg(long)]
    cluster: Option<String>,
    #[arg(long)]
    cert: Option<PathBuf>,
    #[arg(long)]
    key: Option<PathBuf>,
    /// Optional public CA for workloads using a privately issued HTTPS certificate.
    #[arg(long)]
    web_ca: Option<PathBuf>,
    /// Public WebAuthn origin, including the port when nonstandard.
    #[arg(long)]
    origin: Option<String>,
    #[arg(long, default_value = "127.0.0.1")]
    underlay_address: IpAddr,
    /// Recover the local master from the current root key after a restore.
    #[arg(long)]
    root_key_file: Option<PathBuf>,
    #[arg(long)]
    backup_directory: Option<PathBuf>,
    /// Provision the data directory and exit before opening listeners.
    #[arg(long)]
    init_only: bool,
}

#[derive(Default)]
struct LocalHost {
    vault: Vault,
    archive: Arc<archive::Archive>,
    directory: Arc<cluster::Directory>,
    watch: Option<Watch>,
    renew_in: Option<std::time::Duration>,
}

impl Host for LocalHost {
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
    // The block format currently requires a nonempty signature field.
    fn sign(&self, _: TenantId, _: &Proposal) -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(vec![0]))
    }
    fn verify(&self, _: &TenantId, _: &Block) -> engine::Result<()> {
        Ok(())
    }
}

fn tls(options: &Options) -> Result<TlsAcceptor> {
    let mut pem = fs::read(options.cert.as_ref().context("HTTPS requires --cert")?)?;
    pem.push(b'\n');
    pem.extend(fs::read(
        options.key.as_ref().context("HTTPS requires --key")?,
    )?);
    let certs = Arc::new(certificates::Certificates::default());
    certs.set_fallback(Some(
        certificates::certified(&pem).context("invalid HTTPS certificate or key")?,
    ));
    #[expect(deprecated, reason = "ring is the provider linked in this workspace")]
    let provider = tokio_rustls::rustls::crypto::ring::default_provider();
    let mut config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(certs);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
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

#[tokio::main]
async fn main() -> Result<()> {
    let options = Options::parse();
    let (log, writer) = storage::open_log(&options)?;
    let result = serve(options, log).await;
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("log appender failed"))?;
    result
}

async fn serve(options: Options, log: blocklog::Appender) -> Result<()> {
    let mut host = LocalHost::default();
    let tenant = storage::attach(&options, &log, &mut host)?;
    let id = tenant.id;
    if options.init_only {
        tenant.engine.close()?;
        return Ok(());
    }
    host.directory.refresh(id, &tenant.engine, None, &host)?;
    let directory = host.directory.clone();
    let watch = Watch::new(&tenant.engine)?;
    let addresses = watch.bound.clone().context("missing primary settings")?;
    let changed = watch.changed.clone();
    host.watch = Some(watch);
    let names = Arc::new(Names::default());
    names.set_default(Some(id));
    let cluster = bind(&addresses.cluster).await?;
    let mut public = vec![];
    if let Some(address) = addresses.http {
        public.push((bind(&address).await?, None));
    }
    if let Some(address) = addresses.https {
        public.push((bind(&address).await?, Some(tls(&options)?)));
    }
    ensure!(!public.is_empty(), "enable at least one web listener");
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
    let (listener, tls) = public.last().unwrap();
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
        services.passkeys.insert(id, Arc::new(party));
    }
    let renew_in = host.renew_in.unwrap();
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
        web: options.web,
        releases: options.releases,
    });
    let mut tasks = JoinSet::new();
    println!("Cluster listening on {}", cluster.local_addr()?);
    tasks.spawn(cluster::serve(cluster, names, directory, runtime.gateway()));
    for (listener, tls) in public {
        let scheme = if tls.is_some() { "https" } else { "http" };
        println!("Listening on {scheme}://{}", listener.local_addr()?);
        tasks.spawn(web::serve(
            listener,
            tls,
            runtime.gateway(),
            id,
            site.clone(),
        ));
    }
    let mut term = signal(SignalKind::terminate())?;
    let result = tokio::select! {
        _=term.recv()=>Ok(()),
        r=tokio::signal::ctrl_c()=>r,
        _=changed.notified()=>{println!("Listener addresses changed, restarting");Ok(())},
        _=tokio::time::sleep(renew_in)=>{println!("Cluster certificate renewal due, restarting");Ok(())},
        done=tasks.join_next()=>done.unwrap()?,
    };
    tasks.shutdown().await;
    runtime.shutdown()?;
    Ok(result?)
}

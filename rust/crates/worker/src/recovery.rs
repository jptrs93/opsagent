//! Recovery uses a CSR for the installed key. The following mTLS handshake
//! proves possession of that key.
//! The public transport supplies certificates, never a new trust anchor.
use crate::{Config, Result, enrollment, store::Store};
use application::pki::Secondary;
use client::payload::EnrollmentAccepted;
use datamodel::wire::CheckpointPin;
use std::{fs, io, path::Path, time::Duration};
use tokio::time::Instant;
use url::Url;

fn tunnel(input: &str) -> Result<Url> {
    let url = Url::parse(input)?;
    if !(url.scheme() == "wss" || url.scheme() == "ws" && url.domain() == Some("localhost"))
        || url.path() != "/tunnel"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("expected a public wss://host/tunnel endpoint".into());
    }
    Ok(url)
}

/// Validate an operator override before the installer saves it.
pub fn parse_recovery_endpoint(input: &str) -> Result<String> {
    Ok(tunnel(input)?.into())
}

fn endpoint(cfg: &Config) -> Result<Url> {
    if let Some(explicit) = &cfg.recovery_endpoint {
        return tunnel(explicit);
    }
    let path = cfg.data.join("member/recovery-endpoint");
    if path.try_exists()? {
        return tunnel(&fs::read_to_string(path)?);
    }
    // Older signed invitations saved the public origin alongside genesis.
    let authority = cfg.data.join("member/authority");
    if authority.try_exists()?
        && let Some(origin) = fs::read_to_string(authority)?.lines().nth(1)
    {
        return from_origin(origin);
    }
    let Some(installer::Source::Server { url, .. }) = &cfg.releases else {
        return Err("configure --recovery-endpoint for this worker".into());
    };
    from_origin(url)
}

fn from_origin(origin: &str) -> Result<Url> {
    let mut url = Url::parse(origin)?;
    let scheme = match url.scheme() {
        "https" => "wss",
        "http" if url.domain() == Some("localhost") => "ws",
        _ => return Err("certificate recovery requires HTTPS or localhost".into()),
    };
    url.set_scheme(scheme)
        .map_err(|_| "invalid recovery origin")?;
    url.set_path("/tunnel");
    tunnel(url.as_str())
}

/// `known` is the position that the worker accepted before. The control
/// of the answer passes through it.
fn check_reply(
    accepted: &EnrollmentAccepted,
    key: &Secondary,
    tenant: &[u8; 32],
    checkpoint: Option<&CheckpointPin>,
    node: u64,
    known: Option<&control::Verified>,
) -> Result<()> {
    let mut passed = known.is_none();
    enrollment::validate(tenant, checkpoint, key, accepted, |position| {
        passed |= Some(position) == known
    })?;
    if accepted.certificate.node_id != node {
        return Err("certificate recovery names another node".into());
    }
    if !passed {
        return Err("certificate recovery omits accepted control history".into());
    }
    Ok(())
}

async fn request(
    endpoint: &Url,
    web_ca: Option<&Path>,
    key: &Secondary,
    tenant: &[u8; 32],
    checkpoint: Option<&CheckpointPin>,
    node: u64,
    known: Option<&control::Verified>,
) -> Result<EnrollmentAccepted> {
    let accepted = tokio::time::timeout(
        Duration::from_secs(10),
        enrollment::collect(endpoint, web_ca, key, checkpoint, None),
    )
    .await??;
    check_reply(&accepted, key, tenant, checkpoint, node, known)?;
    Ok(accepted)
}

pub(crate) async fn recover(cfg: &Config, store: &mut Store) -> Result<()> {
    let endpoint = endpoint(cfg)?;
    let known = store.control().ok().cloned();
    // A worker with no pinned cluster ID learnt it over its authenticated
    // member tunnel.
    let tenant = store
        .trust
        .genesis
        .or(known.as_ref().map(|known| known.cluster_id))
        .ok_or("certificate recovery requires a trusted genesis")?;
    let key = enrollment::tls_key(&store.seed);
    let accepted = request(
        &endpoint,
        cfg.web_ca.as_deref(),
        &key,
        &tenant,
        store.trust.checkpoint.as_ref(),
        store.node,
        known.as_ref(),
    )
    .await?;
    store.install_certificate(&accepted.control, &accepted.certificate)?;
    enrollment::publish(cfg, &accepted.certificate)?;
    log::info!(target: "opendeploy", "Recovered the member certificate for node {}", store.node);
    Ok(())
}

// The normal reconnect loop stays responsive even while public recovery
// backs off. TCP outages and authenticated evictions do not request certificates.
pub(crate) struct Recovery {
    expired: bool,
    next: Instant,
    delay: Duration,
}

pub(crate) fn retryable(error: &io::Error) -> bool {
    !client::http2::is_evicted(error)
        && matches!(
            error.kind(),
            io::ErrorKind::InvalidData | io::ErrorKind::PermissionDenied
        )
}

impl Recovery {
    pub(crate) fn new(expired: bool) -> Self {
        Self {
            expired,
            next: Instant::now(),
            delay: Duration::from_secs(5),
        }
    }

    async fn attempt(&mut self, cfg: &Config, store: &mut Store) -> Result<()> {
        self.next = Instant::now() + self.delay;
        self.delay = (self.delay * 2).min(Duration::from_secs(300));
        recover(cfg, store).await?;
        self.expired = false;
        Ok(())
    }

    pub(crate) async fn before_connect(&mut self, cfg: &Config, store: &mut Store) -> Result<()> {
        if cfg.primary.is_some() {
            return store.refresh_local_ca(cfg);
        }
        if self.expired || store.ca_changed() {
            if Instant::now() < self.next {
                return Err("waiting to retry certificate recovery".into());
            }
            self.attempt(cfg, store).await?;
        }
        Ok(())
    }

    pub(crate) async fn failed(
        &mut self,
        cfg: &Config,
        store: &mut Store,
        error: &io::Error,
    ) -> Result<()> {
        if cfg.primary.is_none() && retryable(error) && Instant::now() >= self.next {
            self.attempt(cfg, store).await?;
        }
        Ok(())
    }

    pub(crate) fn connected(&mut self) {
        self.delay = Duration::from_secs(5);
        self.next = Instant::now();
    }
}

#[cfg(test)]
mod tests;

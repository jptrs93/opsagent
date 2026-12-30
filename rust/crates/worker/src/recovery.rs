//! Refresh signed control evidence over the public route before redialling.
use crate::{Config, Result, enrollment, store::Store};
use std::{fs, time::Duration};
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
        _ => return Err("control refresh requires HTTPS or localhost".into()),
    };
    url.set_scheme(scheme)
        .map_err(|_| "invalid recovery origin")?;
    url.set_path("/tunnel");
    tunnel(url.as_str())
}

async fn refresh_from(url: &Url, cfg: &Config, store: &mut Store) -> Result<()> {
    let (client, driver) = enrollment::public_client(url, cfg.web_ca.as_deref()).await?;
    tokio::pin!(driver);
    loop {
        let query = store.control_query();
        let response = tokio::select! {
            result = client.read_control(query.clone()) => result?,
            _ = &mut driver => return Err("public connection closed".into()),
        };
        control::sequence::check_page(&query, &response)?;
        store.save_control(Some(&response.control), true)?;
        if !response.more {
            let mut routes = store.routes()?;
            routes.public = response.connectivity.public;
            return store.remember_routes(&routes);
        }
    }
}

pub(crate) async fn recover(cfg: &Config, store: &mut Store) -> Result<()> {
    if store.control().is_err() && store.trust.genesis.is_none() && store.trust.checkpoint.is_none()
    {
        return Err("control refresh requires a trusted genesis or checkpoint".into());
    }
    let before = store.control().ok().map(|c| c.control_head);
    let mut endpoints: Vec<_> = endpoint(cfg).into_iter().collect();
    for route in store.routes()?.public {
        if let Ok(url) = from_origin(&route.address)
            && !endpoints.contains(&url)
        {
            endpoints.push(url);
        }
    }
    let mut last: crate::Result<()> = Err("no public endpoint for control refresh".into());
    for url in endpoints {
        last = tokio::time::timeout(Duration::from_secs(10), refresh_from(&url, cfg, store))
            .await
            .unwrap_or_else(|e| Err(e.into()));
        if last.is_ok() && store.control().ok().map(|c| c.control_head) != before {
            return Ok(());
        }
    }
    last
}

pub(crate) struct Recovery {
    next: Instant,
    delay: Duration,
}

impl Recovery {
    pub(crate) fn new() -> Self {
        Self {
            next: Instant::now(),
            delay: Duration::from_secs(5),
        }
    }

    async fn attempt(&mut self, cfg: &Config, store: &mut Store) -> Result<()> {
        self.next = Instant::now() + self.delay;
        self.delay = (self.delay * 2).min(Duration::from_secs(300));
        recover(cfg, store).await?;
        Ok(())
    }

    pub(crate) async fn before_connect(&mut self, cfg: &Config, store: &mut Store) -> Result<()> {
        if cfg.primary.is_none() && store.control().is_err() {
            if Instant::now() < self.next {
                return Err("waiting to retry control refresh".into());
            }
            self.attempt(cfg, store).await?;
        }
        Ok(())
    }

    pub(crate) async fn refresh(&mut self, cfg: &Config, store: &mut Store) -> bool {
        if cfg.primary.is_some() || Instant::now() < self.next {
            return false;
        }
        let before = store.control().ok().map(|v| v.control_head);
        self.attempt(cfg, store).await.is_ok()
            && store.control().ok().map(|v| v.control_head) != before
    }

    pub(crate) fn connected(&mut self) {
        self.delay = Duration::from_secs(5);
        self.next = Instant::now();
    }
}

#[cfg(test)]
mod tests;

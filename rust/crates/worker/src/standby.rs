//! The Full follower owns a separate log. Its member transport uses the
//! same installation, certificate cache and public recovery as a worker.
use crate::{
    Config, Result, enrollment, recovery,
    store::{self, Store},
};
use application::pki::Secondary;
use client::http2;
use engine::replica::Standby;
use std::io;

#[derive(Debug)]
pub struct Connection {
    pub client: client::ClusterClient,
    /// Full replay must reach this position before synchronising key material.
    pub control: control::Verified,
    driver: tokio::task::JoinHandle<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

async fn dial(cfg: &Config, key: &Secondary, store: &Store) -> Result<Connection> {
    let control = store.control()?.clone();
    store.check_active_ca()?;
    let tls = enrollment::tls(cfg, key, Some(&store.db))?;
    let (member, pump) = http2::connect(cfg.cluster.clone(), "primary", tls, |_| {}).await?;
    let driver = tokio::spawn(async move {
        if let Err(error) = pump.await {
            log::debug!("Standby tunnel closed: {error:?}");
        }
    });
    Ok(Connection {
        client: member.client,
        control,
        driver,
    })
}

/// Open a tunnel for one Full subscription. Call again when it ends.
pub async fn connect(cfg: &Config, standby: &Standby) -> Result<Connection> {
    if cfg.primary.is_some() || store::trust(&cfg.data)?.genesis != Some(standby.tenant) {
        return Err("standby requires its installed cluster ID".into());
    }
    let member = enrollment::acquire(cfg).await?;
    if member.id != standby.node {
        return Err("standby certificate names another node".into());
    }
    let mut store = Store::open(cfg, standby.node)?;
    store.merge_standby_control(&standby.engine().control_sequence(0)?)?;
    if !member.expired && !store.ca_changed() && store.control().is_ok() {
        match dial(cfg, &member.key, &store).await {
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(recovery::retryable) => {}
            result => return result,
        }
    }
    recovery::recover(cfg, &mut store).await?;
    dial(cfg, &member.key, &store).await
}

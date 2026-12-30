//! The Full follower owns a separate log. Its member transport uses the
//! same installation, pin verification and discovery as a worker.
use crate::{
    Config, Result, enrollment, recovery,
    store::{self, Store},
};
use engine::replica::Standby;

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

/// Open a tunnel for one Full subscription. Call again when it ends.
pub async fn connect(cfg: &Config, standby: &Standby) -> Result<Connection> {
    if cfg.primary.is_some() || cluster(&cfg.data)? != standby.tenant {
        return Err("standby requires its installed cluster ID".into());
    }
    let member = enrollment::acquire(cfg).await?;
    if member.id != standby.node {
        return Err("standby certificate names another node".into());
    }
    let mut store = Store::open(cfg, standby.node)?;
    store.merge_standby_control(&standby.engine().control_sequence(0)?)?;
    let connection = crate::connector::connect(
        cfg,
        &member.key,
        &mut store,
        &mut recovery::Recovery::new(),
        |_| {},
    )
    .await?;
    let driver = tokio::spawn(async move {
        if let Err(error) = connection.driver.await {
            log::debug!("Standby tunnel closed: {error:?}");
        }
    });
    Ok(Connection {
        client: connection.member.client,
        control: store.control()?.clone(),
        driver,
    })
}

/// Full history starts at the independently pinned genesis.
pub fn cluster(data: &std::path::Path) -> Result<[u8; 32]> {
    let trust = store::trust(data)?;
    if trust.checkpoint.is_some() {
        return Err("full replication cannot start at a checkpoint".into());
    }
    trust
        .genesis
        .ok_or_else(|| "a standby needs a pinned cluster ID".into())
}

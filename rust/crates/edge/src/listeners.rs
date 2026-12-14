//! A self-hosted primary binds the addresses in the settings of its one
//! tenant. The process binds them once. When a committed write changes
//! them, the host exits and its supervisor starts it again.
use engine::{Engine, EntityChanges, Result, hosting::Listeners, series::SYSTEM_CONFIG};
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Debug, Clone)]
pub struct Watch {
    pub bound: Option<Listeners>,
    pub changed: Arc<Notify>,
}

impl Watch {
    /// Trusted host startup, after log catch-up.
    pub fn new(engine: &Engine) -> Result<Self> {
        Ok(Self {
            bound: engine.listeners()?,
            changed: Arc::default(),
        })
    }

    /// Call from `Host::published`. The host awaits `changed`, shuts the
    /// runtime down and exits.
    pub fn published(&self, engine: &Engine, changes: &EntityChanges) -> Result<()> {
        if changes.contains_key(&SYSTEM_CONFIG) && engine.listeners()? != self.bound {
            self.changed.notify_one();
        }
        Ok(())
    }
}

#![doc = include_str!("../README.md")]

pub mod access;
mod admission;
mod application;
pub mod archive;
mod decisions;
mod dispatch;
mod drains;
mod engine_thread;
pub mod enrollment;
mod exchange;
mod limiter;
mod members;
pub mod node;
pub mod node_subscription;
pub mod observability;
pub mod participant_tls;
mod secrets;
pub use engine::resources::InputRefs;
pub use engine::{EntityChanges, hosting};
pub use node::NodeRequest;
pub use observability::{NodeQuery, NodeReply, Observation, ServerRequest};

mod protocol;
pub mod replication;
mod restore;
pub mod root;
mod router;
mod scheduler;
mod services;
mod session;
mod settings;
mod subscriptions;

pub use ::application::{
    Credential, Services, assets, backup, git, github, limits, passkey, pki, registry,
};
pub use admission::{Accepted, Charge, Listener, Queued};
pub use application::transfer::{Download, Upload};
pub use application::{Application, Peer, Runtime, wire};
pub use auth::{authority::NodeSigner, vault};
pub use engine::{
    DeletedDeployment, DeletedFilter, DeletedPage, DeploymentChange, DeploymentChanges, Identity,
    Query,
};
pub use engine_thread::{EngineRuntime, Host, Primary, TenantConfig};
pub use exchange::{Continuation, Exchange, ExchangeId};
pub use protocol::{
    ConnectionId, Incoming, Input, Message, Output, Reply, Request, RequestId, Versions,
};
pub use restore::restore;
pub use secrets::{leader, report_inventory};
pub use session::authenticate;
pub mod tunnel;

#[cfg(test)]
#[global_allocator]
static COUNTING: alloc_count::Counting = alloc_count::Counting;

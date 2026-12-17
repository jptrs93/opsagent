//! What a node is told of itself: its entity at one version, with the
//! sections of the profile it applies. Every component watches the latest.
use crate::Result;
use datamodel::{
    Record,
    entities::core::*,
    partitions::{redacted, unredacted},
    projections::{ClusterULA, NodeEntityLeaf, NodeProfileLeaf},
};
use openssl::base64::encode_block;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The projection leaves a node keeps of itself, as it received them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Leaves {
    pub(crate) prefix: Vec<u8>,
    pub(crate) node: Vec<u8>,
    pub(crate) profile: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelfState {
    pub(crate) node: unredacted::Node,
    pub(crate) version: u32,
    pub(crate) prefix: [u8; 6],
    pub(crate) profile: Option<InlineNodeProfile>,
    /// Read from the store of the node, and not yet from the feed.
    pub(crate) stored: bool,
}

impl SelfState {
    pub(crate) fn resolve(leaves: &Leaves, stored: bool) -> Result<Self> {
        let prefix = ClusterULA::decode(&leaves.prefix)
            .map_err(|_| "invalid cluster prefix")?
            .ula_prefix;
        let own = NodeEntityLeaf::decode(&leaves.node).map_err(|_| "invalid node entity")?;
        let profile = match own.node.redacted.profile {
            Some(redacted::NodeProfileChoice::InlineNodeProfile(inline)) => Some(inline),
            Some(redacted::NodeProfileChoice::NodeProfileReference(_)) => {
                let bytes = leaves.profile.as_ref().ok_or("missing node profile")?;
                let held = NodeProfileLeaf::decode(bytes).map_err(|_| "invalid node profile")?;
                Some(InlineNodeProfile {
                    ssh: held.profile.redacted.ssh,
                    sudo: held.profile.redacted.sudo,
                })
            }
            None => None,
        };
        Ok(Self {
            node: own.node.unredacted,
            version: own.version,
            prefix,
            profile,
            stored,
        })
    }

    pub(crate) fn containers(&self) -> bool {
        self.node.worker()
    }

    /// What the host half of the reconciler is told.
    pub(crate) fn host(&self) -> Value {
        let profile = self.profile.as_ref();
        let ssh = profile.and_then(|p| p.ssh.as_ref()).map(|s| {
            let access = s.access.iter().map(|a| {
                let keys = a
                    .authorized_keys
                    .iter()
                    .map(|k| json!({"key":k.key.0,"comment":k.comment}));
                json!({"users":a.users.iter().map(|u|&u.0).collect::<Vec<_>>(),
                    "authorized_keys":keys.collect::<Vec<_>>()})
            });
            json!({"mode":s.mode as u32,"password_authentication":s.password_authentication,
                "access":access.collect::<Vec<_>>()})
        });
        let sudo = profile.and_then(|p| p.sudo.as_ref()).map(|s| {
            json!({"passwordless_users":s.passwordless_users.iter().map(|u|&u.0).collect::<Vec<_>>()})
        });
        json!({"node_version":self.version,"prefix":encode_block(&self.prefix),
            "ssh":ssh,"sudo":sudo,"containers":self.containers()})
    }
}

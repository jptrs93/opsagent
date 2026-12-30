//! The steps of the rewrite, in the order they apply to a payload.
use datamodel::operations::Entity;

mod acme_failure_reason;
mod instance_status_network_diagnostics;
mod node_status_failures;
mod node_status_proxy_network_diagnostics;
mod node_status_runtime_versions;
mod node_wg_public_key_bytes;

pub(crate) const STEPS: &[Step] = &[
    node_wg_public_key_bytes::STEP,
    node_status_failures::STEP,
    node_status_runtime_versions::STEP,
    node_status_proxy_network_diagnostics::STEP,
    instance_status_network_diagnostics::STEP,
    acme_failure_reason::STEP,
    Step {
        name: "node-invite-key-remove-ca",
        entity_type: datamodel::operations::EntityType::NodeInviteKey as u32,
        path: &[5],
        leaf: |v| {
            if v.len() == 32 {
                Ok(None)
            } else {
                Err("invalid invite CA fingerprint")
            }
        },
        unknown: None,
        names_absent: false,
        unique: None,
    },
];

/// The new bytes of a field. No bytes leave the field out. An error says
/// why the old bytes are not in the old form, and it never quotes them.
pub(crate) type Leaf = Result<Option<Vec<u8>>, &'static str>;

/// The key an entity holds in an index, or none.
pub(crate) type Key = fn(&Entity) -> Option<Vec<u8>>;

/// One change of the form of one field of one entity type.
#[derive(Debug)]
pub(crate) struct Step {
    pub(crate) name: &'static str,
    pub(crate) entity_type: u32,
    /// The tags from the payload of the entity down to the field.
    pub(crate) path: &'static [u32],
    pub(crate) leaf: fn(&[u8]) -> Leaf,
    /// Whether the old bytes hold a text of no value of the new form, which
    /// the leaf states as Unknown. The dry run counts such a payload.
    pub(crate) unknown: Option<fn(&[u8]) -> bool>,
    /// Whether the dry run names each entity whose payloads do not hold the
    /// field. A field most payloads leave out is counted alone.
    pub(crate) names_absent: bool,
    /// The key an entity holds in an index the engine keeps over the new
    /// form. The engine does not check a law on replay and stops on a key
    /// two entities hold, so the dry run finds such a pair first.
    pub(crate) unique: Option<Key>,
}

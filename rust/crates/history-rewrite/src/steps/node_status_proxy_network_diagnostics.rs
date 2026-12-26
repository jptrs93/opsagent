//! The runner of the proxy in `NodeReportedStatus.proxy` held
//! `network_diagnostics`, a list of texts. The field is gone.
use super::Step;
use datamodel::operations::EntityType;

pub(super) const STEP: Step = Step {
    name: "node-status-proxy-network-diagnostics",
    entity_type: EntityType::NodeReportedStatus as u32,
    path: &[2, 5, 3, 6],
    leaf: |_| Ok(None),
    unknown: None,
    names_absent: false,
    unique: None,
};

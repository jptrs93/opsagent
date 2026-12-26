//! `InstanceStatus.runner` held `network_diagnostics`, a list of texts. The
//! field is gone.
use super::Step;
use datamodel::operations::EntityType;

pub(super) const STEP: Step = Step {
    name: "instance-status-network-diagnostics",
    entity_type: EntityType::InstanceStatus as u32,
    path: &[2, 4, 6],
    leaf: |_| Ok(None),
    unknown: None,
    names_absent: false,
    unique: None,
};

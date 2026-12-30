// @generated from datamodel/entities/core/control_write.dm. Do not edit.

use crate::generated::control;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlWrite {
    pub changes: control::ControlChanges,
    pub signatures: Vec<control::ControlSignature>,
}

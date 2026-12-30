// @generated from datamodel/entities/core/participant_connectivity.dm. Do not edit.

use super::PublicEndpoint;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParticipantConnectivity {
    pub id: u64,
    pub principal_id: u32,
    pub public: Vec<PublicEndpoint>,
    pub member: Vec<String>,
}

// @generated from datamodel/entities/core/acme_issuance_attempt.dm. Do not edit.

use super::{AcmeChallenge, Hostname, NonEmptyString, PositiveU32, SecretRef};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeIssuanceAttempt {
    pub id: u64,
    pub hostname: Hostname,
    pub attempt: PositiveU32,
    pub method: AcmeChallenge,
    pub initiator: u64,
    pub answering_nodes: Vec<u64>,
    pub state: AcmeIssuanceState,
    pub challenge: Option<AcmeChallengeAnswer>,
    pub certificate: Option<AcmeIssuedCertificate>,
    pub failure: Option<AcmeIssuanceFailure>,
    pub ready_reports: Vec<AcmeChallengeReadyReport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum AcmeIssuanceState {
    Requested = 1,
    ChallengePosted = 2,
    ChallengeReady = 3,
    Issued = 4,
    Failed = 5,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeChallengeAnswer {
    pub token: NonEmptyString,
    pub key_authorization: NonEmptyString,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeIssuedCertificate {
    pub secret: SecretRef,
    pub not_after: i64,
    pub not_before: i64,
    pub certificate_chain: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeIssuanceFailure {
    pub reason: String,
    pub retry_after: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeChallengeReadyReport {
    pub node: u64,
    pub time: i64,
}

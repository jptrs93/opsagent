//! Recovery reads are authenticated on their own exchange. The engine
//! checks a decision and a write of the root against the control state at
//! the boundary where it applies them.
pub mod ca;
use crate::{Host, Identity, Reply, decisions::Decisions};
use blocklog::TenantId;
use datamodel::{
    authority::{recovery_copies_digest, root_admins_digest, root_recovery_digest},
    control::ControlState,
    entities::core::*,
    operation_id::client,
    protocols as p,
};
use engine::{Engine, Error, Result, control::ControlInput};

/// Publish whether this leader holds the current guard key, without
/// disclosing any key.
pub(super) fn status(
    engine: &Engine,
    host: &impl Host,
    tenant: TenantId,
) -> Result<datamodel::wire::SecretsStatus> {
    let guard = engine.guard_key().ok();
    let unlocked = match (&guard, host.vault(tenant).and_then(|v| v.current())) {
        (Some(key), Some(node_keys)) => node_keys.holds_guard(key),
        _ => false,
    };
    Ok(datamodel::wire::SecretsStatus {
        unlocked,
        guard_version: guard.map(|key| key.version),
        cluster_ca_fingerprint: engine
            .control()
            .map(|control| control.state.cluster_identity.value.cluster_ca_fingerprint),
    })
}

/// One signer of the root of the control state signed the digest.
pub(super) fn signed_by_root(
    state: &ControlState,
    signer: u32,
    digest: &[u8; 32],
    signature: &[u8; 64],
) -> Result<()> {
    let signer = ::control::root_signers(state)
        .find(|principal| principal.id == signer)
        .ok_or(Error::Denied)?;
    if auth::vault::verify_control_key(&signer.signing_key, digest, signature) {
        Ok(())
    } else {
        Err(Error::Denied)
    }
}

#[derive(Debug)]
pub enum Call {
    Begin,
    OfferCa(p::ClusterCaRequest),
    CommitCa(Box<p::ControlSubmission>),
    List(p::KeyChallenge, p::RootSignerAnswer),
    Inventory(p::KeyChallenge, p::RootSignerAnswer),
    RestoreCustody(p::CustodyRestoreRequest),
    Submit(Box<p::ControlSubmission>),
    Status,
    Copies(p::KeyChallenge, Box<p::RecoveryCopiesRequest>),
    Rewrap(p::ProposedWrite),
    Retire(p::ProposedWrite),
}

impl Call {
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::OfferCa(_) | Self::CommitCa(_) => client::ROTATE_CLUSTER_CA,
            Self::Begin => client::ROOT_RECOVERY,
            Self::List(..) => client::ROOT_ADMINS,
            Self::Inventory(..) => client::ROOT_RECOVERY,
            Self::RestoreCustody(_) => client::RESTORE_CUSTODY,
            Self::Submit(_) => client::SUBMIT_CONTROL,
            Self::Status => client::CONTROL_STATUS,
            Self::Copies(..) => client::RECOVERY_COPIES,
            Self::Rewrap(_) => client::REWRAP_RECOVERY,
            Self::Retire(_) => client::RETIRE_RECOVERY_COPIES,
        }
    }

    pub(super) fn writes(&self) -> bool {
        matches!(
            self,
            Self::Submit(_) | Self::CommitCa(_) | Self::Rewrap(_) | Self::Retire(_)
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute(
        self,
        engine: &mut Engine,
        now: i64,
        tenant: TenantId,
        host: &impl Host,
        binding: Option<&Identity>,
        decisions: &Decisions,
        ca: &mut Option<ca::Candidate>,
    ) -> Result<Reply> {
        match self {
            Self::OfferCa(request) => ca::offer(ca, engine, host, tenant, now, request),
            Self::CommitCa(submission) => ca::commit(ca, engine, host, tenant, now, *submission),
            Self::Begin => Ok(Reply::Done),
            Self::Submit(submission) => {
                let p::ControlSubmission {
                    control_seq,
                    write,
                    nodes,
                } = *submission;
                let input = ControlInput {
                    nodes,
                    leader: None,
                    seal: None,
                };
                engine.apply_control(now, control_seq.0, write, input)?;
                Ok(Reply::Done)
            }
            Self::Status => {
                let session = binding.ok_or(Error::Denied)?;
                if !engine
                    .permissions(session.caller, now)?
                    .cluster(AuthzClusterPermission::View)
                {
                    return Err(Error::Denied);
                }
                Ok(Reply::ControlStatus(Box::new(engine.control_status()?)))
            }
            Self::RestoreCustody(_) => unreachable!("runs with the acquisitions"),
            Self::List(challenge, answer) => {
                proved(
                    engine,
                    tenant,
                    &challenge,
                    &answer,
                    root_admins_digest(&challenge),
                )?;
                engine.root_admins().map(Reply::RootAdmins)
            }
            Self::Inventory(challenge, answer) => {
                proved(
                    engine,
                    tenant,
                    &challenge,
                    &answer,
                    root_recovery_digest(&challenge),
                )?;
                let mut keys = engine.records::<CustodialKey>()?;
                keys.retain(|k| k.public_key().is_some());
                keys.sort_by_key(|k| k.id);
                let mut guard_keys = engine.records::<GuardKey>()?;
                guard_keys.sort_by_key(|k| k.version);
                let (work, coverage) = engine.key_work()?;
                Ok(Reply::RecoveryInventory(Box::new(p::RecoveryInventory {
                    control: decisions.sequence(engine, answer.checkpoint.as_ref())?,
                    head: engine.block_reference().ok_or(Error::Unavailable)?,
                    seal_signature: engine.head().unwrap().seal.signature.clone(),
                    suite: engine.custody_suite()?,
                    keys,
                    guard_keys,
                    coverage,
                    work,
                })))
            }
            Self::Copies(challenge, request) => {
                proved(
                    engine,
                    tenant,
                    &challenge,
                    &request.proof,
                    recovery_copies_digest(&challenge),
                )?;
                let copies = engine.recovery_copies(
                    &request.recipient,
                    &request.keys,
                    &request.guard_keys,
                )?;
                Ok(Reply::RecoveryCopies(Box::new(copies)))
            }
            Self::Rewrap(write) => {
                engine.rewrap_recovery(now, write)?;
                Ok(Reply::Done)
            }
            Self::Retire(write) => {
                engine.retire_recovery_copies(now, write)?;
                Ok(Reply::Done)
            }
        }
    }
}

/// A signer of the root answered the challenge of this exchange.
fn proved(
    engine: &Engine,
    tenant: TenantId,
    challenge: &p::KeyChallenge,
    answer: &p::RootSignerAnswer,
    digest: [u8; 32],
) -> Result<()> {
    if challenge.tenant != tenant {
        return Err(Error::Denied);
    }
    let control = engine.control().ok_or(Error::Denied)?;
    signed_by_root(&control.state, answer.signer_id, &digest, &answer.signature)
}

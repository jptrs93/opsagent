//! A holder of root keys verifies the control sequence on its own device
//! before it signs anything for the cluster. It uses of the control state
//! only what that verification gives it.
use super::{Client, Error, msg};
use anyhow::{Context, Result, bail, ensure};
use auth::vault;
use datamodel::{
    control::{BlockReference, ControlCheckpoint, SignatureScheme, SigningKey, WriteTrust},
    entities::core::{CustodialKey, CustodySuite, GuardKey, WrappingKeyRef},
    protocols::{
        AdminContext, ControlStatusReport, KeyChallenge, KeyWork, Reason, RecoveryCoverage,
        RootAdmin,
    },
    wire::{CheckpointPin, ControlSequence},
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::{sync::Arc, time::Duration};

pub use auth::vault::{Phrase, RootKeys, RootSigner};
pub use control::{Candidate, Outstanding, Verified};

mod bundle;
#[cfg(not(target_arch = "wasm32"))]
mod custodian;
mod decision;
mod file;
mod recovery;
pub mod report;
mod rotation;
#[cfg(test)]
mod tests;
mod write;

pub use bundle::{bundle, bundle_digest, bundle_of, sign_bundle, verify_bundle};
pub use decision::{
    DecisionStatus, Proposal, authorised, decision_status, sign_decision, submit_decision,
};
pub use file::{SignerFile, decision_file, read_file, write_file};
pub use recovery::{
    Material, Purpose, RecoveryCheck, Rewrap, Stranded, recovery_key, stranded, unrecovered,
};
pub use rotation::CaRotation;
pub use write::{
    Submitted, WriteStatus, sign_write, sign_writes, submit_write, submit_writes, write_status,
    writes_status,
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug)]
pub struct Operator {
    pub client: Client,
    /// The cluster ID as the operator holds it apart from the leader.
    pub cluster: [u8; 32],
    /// The control checkpoint that the operator pinned. With it the
    /// operator verifies from the checkpoint in place of genesis.
    pub checkpoint: Option<CheckpointPin>,
    /// The keys of one phrase of the root.
    pub keys: vault::RootKeys,
}

/// What one signer of the root read from the leader. `position` is verified
/// from the pin of the operator. The keys, the copies that exist and the
/// pending work are as the leader states them.
#[derive(Debug, Clone)]
pub struct Inventory {
    pub position: Verified,
    /// The control sequence as the leader sent it. Another signer verifies
    /// it from the same pin with `verify`.
    pub control: ControlSequence,
    /// The head block of the leader. Under verified writes its seal is
    /// checked under the leader of `position`.
    pub head: BlockReference,
    /// The clock of the leader, which dates a write of the root.
    pub leader_time: i64,
    pub suite: CustodySuite,
    pub keys: Vec<CustodialKey>,
    pub guard_keys: Vec<GuardKey>,
    pub coverage: RecoveryCoverage,
    pub work: Vec<KeyWork>,
}

/// The position that a control sequence leads to from the pin of its
/// reader: genesis under the cluster ID, or the checkpoint beside the
/// sequence under the pinned digest.
pub fn verify(
    cluster: &[u8; 32],
    checkpoint: Option<&CheckpointPin>,
    sequence: &ControlSequence,
) -> Result<Verified> {
    let mut writes = (sequence.first.0..).zip(&sequence.writes);
    let mut position = match (checkpoint, &sequence.checkpoint) {
        (None, None) => {
            let (first, founding) = writes.next().context("the control sequence is empty")?;
            ensure!(first == 1, "the control sequence does not start at genesis");
            control::genesis_pinned(&founding.changes, &founding.signatures, cluster)?
        }
        (Some(pin), Some(stated)) => {
            let position = control::resume(stated.clone(), &pin.digest)?;
            ensure!(
                position.cluster_id == *cluster,
                "the pinned checkpoint is of another cluster"
            );
            position
        }
        (Some(_), None) => bail!("the control sequence does not start at the pinned checkpoint"),
        (None, Some(_)) => bail!("the control sequence starts at a checkpoint that is not pinned"),
    };
    for (control_seq, write) in writes {
        position = control::accept(
            &position,
            control_seq,
            &write.changes,
            &write.signatures,
            vault::verify_control_key,
        )?;
    }
    Ok(position)
}

pub fn checkpoint_pin(checkpoint: &ControlCheckpoint) -> CheckpointPin {
    CheckpointPin {
        control_seq: checkpoint.control_seq,
        digest: control::checkpoint_digest(checkpoint),
    }
}

/// The Ed25519 key of a principal from its 32-byte seed, as a grantee
/// holds it.
pub fn signing_key(seed: &[u8]) -> Result<Arc<Ed25519KeyPair>> {
    let seed = auth::credentials::Credential(seed.to_vec());
    let key = vault::authority_signer(&seed).context("not the seed of an Ed25519 key")?;
    Ok(Arc::new(key))
}

pub fn principal_key(key: &Ed25519KeyPair) -> SigningKey {
    SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: key.public_key().as_ref().to_vec(),
    }
}

/// True for a refusal that another attempt on the current control head
/// answers: the leader refused a request as stale, or a file was prepared
/// on another head than the verified one.
pub fn is_stale(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(Error::Refused(f)) if f.reason == Reason::Stale)
        || matches!(error.downcast_ref(), Some(control::Error::Stale))
}

/// Compares what the leader states to a read session with a verified
/// position. The coverage and the work of the report stay as stated.
pub fn check_status(position: &Verified, report: &ControlStatusReport) -> Result<()> {
    ensure!(
        report.control_seq.0 == position.control_seq,
        "the leader reports control_seq {}, the verified position is {}",
        report.control_seq.0,
        position.control_seq
    );
    ensure!(
        report.control_head == position.control_head && report.state == position.state,
        "the leader reports another control state than the verified one"
    );
    Ok(())
}

/// How often a request asks for its turn, and the pause in between.
const TURNS: usize = 60;
const TURN: Duration = Duration::from_secs(1);

/// The leader verifies only so many signatures from one address in a time
/// and turns the rest away as busy, before it reads them. Asks again after
/// each pause until the leader answers.
async fn in_turn<T, A, P>(pause: impl Fn() -> P, ask: impl Fn() -> A) -> Result<T>
where
    A: Future<Output = Result<T>>,
    P: Future<Output = ()>,
{
    for _ in 1..TURNS {
        match ask().await {
            Err(error) if is_busy(&error) => pause().await,
            result => return result,
        }
    }
    ask().await
}

/// `in_turn` by the clock of tokio, which a browser does not have. There
/// the page shows the refusal.
async fn patiently<T, A>(ask: impl Fn() -> A) -> Result<T>
where
    A: Future<Output = Result<T>>,
{
    if cfg!(target_arch = "wasm32") {
        return ask().await;
    }
    in_turn(|| tokio::time::sleep(TURN), ask).await
}

fn is_busy(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(Error::Refused(f)) if f.reason == Reason::Busy)
}

const ATTEMPTS: usize = 4;

/// A lost receipt is ambiguous, so only an explicit stale refusal permits
/// another attempt. Each attempt starts from a fresh inventory.
async fn on_current_head<T>(attempt: impl AsyncFn() -> Result<T>) -> Result<T> {
    let mut left = ATTEMPTS;
    loop {
        left -= 1;
        match attempt().await {
            Err(error) if is_stale(&error) && left > 0 => {}
            result => return result,
        }
    }
}

impl Operator {
    /// The signer of the root that this phrase is at a verified position.
    pub fn signer(&self, position: &Verified) -> Result<RootSigner> {
        self.keys
            .signer(&position.state)
            .context("the phrase is not a signer of the root of this cluster")
    }

    /// The signer names itself before the control sequence is known. The
    /// leader refuses a wrong name, and `inventory` compares the name with
    /// the verified state.
    async fn named(&self) -> Result<(AdminContext, RootSigner)> {
        let context = self.client.auth_methods().await?.admin;
        let context = context.context("the cluster has no control state")?;
        ensure!(
            context.tenant == self.cluster,
            "cluster ID differs from the trusted one"
        );
        let signer = RootSigner::of(&context.signers, self.keys.signing.clone())
            .context("the phrase is not a signer of the root of this cluster")?;
        Ok((context, signer))
    }

    fn challenged(&self, challenge: KeyChallenge) -> Result<KeyChallenge> {
        ensure!(
            challenge.tenant == self.cluster,
            "cluster ID differs from the trusted one"
        );
        Ok(challenge)
    }

    pub async fn inventory(&self) -> Result<Inventory> {
        patiently(|| self.read_inventory()).await
    }

    async fn read_inventory(&self) -> Result<Inventory> {
        use msg::RootRecovery as Step;
        let (context, signer) = self.named().await?;
        let mut exchange = self.client.root_recovery()?;
        let challenge = match exchange.next().await? {
            Step::Challenge(v) => self.challenged(v)?,
            Step::Refused(e) => return Err(Error::from(e).into()),
            _ => bail!("expected inventory challenge"),
        };
        let digest = datamodel::authority::root_recovery_digest(&challenge);
        exchange.send(Step::Proof(signer.answer(&digest, self.checkpoint.clone())))?;
        let stated = match exchange.next().await? {
            Step::Result(v) => *v,
            Step::Refused(e) => return Err(Error::from(e).into()),
            _ => bail!("expected recovery inventory"),
        };
        let position = verify(&self.cluster, self.checkpoint.as_ref(), &stated.control)?;
        let state = &position.state;
        ensure!(
            self.signer(&position)?.id == signer.id,
            "signer differs from the verified control state"
        );
        let head = stated.head;
        if state.verification.value.write_trust == WriteTrust::VerifiedWrites
            || !stated.seal_signature.is_empty()
        {
            let digest = datamodel::redacted::seal_digest(
                &self.cluster,
                control::leadership_epoch(state).into(),
                head.block_seq,
                head.write_seq,
                &head.core_head_hash,
                &head.reported_head_hash,
            );
            ensure!(
                vault::verify_control_key(
                    &control::leader(state).signing_key,
                    &digest,
                    &stated.seal_signature
                ),
                "invalid head signature"
            );
        }
        let coverage = stated.coverage;
        ensure!(
            coverage.custody == WrappingKeyRef::from(control::custody_recipient(state))
                && coverage.guard == WrappingKeyRef::from(control::guard_recipient(state)),
            "the recovery coverage names other recipients than the verified recovery policy"
        );
        Ok(Inventory {
            position,
            control: stated.control,
            head,
            leader_time: context.issued_at,
            suite: stated.suite,
            keys: stated.keys,
            guard_keys: stated.guard_keys,
            coverage,
            work: stated.work,
        })
    }

    /// The cluster admins as the leader states them.
    pub async fn root_admins(&self) -> Result<Vec<RootAdmin>> {
        let signer = self.signer(&self.inventory().await?.position)?;
        patiently(|| self.read_admins(&signer)).await
    }

    async fn read_admins(&self, signer: &RootSigner) -> Result<Vec<RootAdmin>> {
        use msg::RootAdmins as Step;
        let mut exchange = self.client.root_admins()?;
        let challenge = match exchange.next().await? {
            Step::Challenge(v) => self.challenged(v)?,
            Step::Refused(e) => return Err(Error::from(e).into()),
            _ => bail!("expected administrator challenge"),
        };
        let digest = datamodel::authority::root_admins_digest(&challenge);
        exchange.send(Step::Proof(signer.answer(&digest, None)))?;
        match exchange.next().await? {
            Step::Result(admins) => Ok(admins),
            Step::Refused(e) => Err(Error::from(e).into()),
            _ => bail!("expected administrator list"),
        }
    }
}

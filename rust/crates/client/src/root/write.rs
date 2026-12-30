//! A write of the root: the threshold of the root signs a proposed write
//! over the control head it was prepared on. The signers pass it around as
//! a file as they do a decision.
use super::*;
use datamodel::{
    Record,
    block::{AuthorKind, Mutation},
    entities::core::{RootWriteProof, UserKeyMaterial},
    laws,
    operation_id::client as operation,
    operations,
    protocols::{ProposalHeader, ProposedWrite},
};
use protocol::framing::GUEST_LIMIT;

/// The header of a write and the message around it at most.
const ENVELOPE: usize = 1024;
/// One signature in the proof of a write at most.
const SIGNATURE: usize = 96;
/// A mutation beside its payload at most. It also keeps a write of deletes
/// below the number of mutations that the leader takes in one write.
const MUTATION: usize = 64;

impl Inventory {
    fn root_context(&self, operation_id: u32) -> Option<[u8; 32]> {
        match operation_id {
            operation::ADMIT_ADMIN | operation::RECOVER_ROOT_ADMIN => {
                datamodel::authorisation::predecessors(
                    &self.position.cluster_id,
                    &std::collections::BTreeMap::from([(0, self.cluster_authorisation)]),
                )
            }
            _ => None,
        }
    }

    pub(super) fn header(&self, operation_id: u32) -> ProposalHeader {
        ProposalHeader {
            author_kind: AuthorKind::Root,
            author: self.position.control_seq.into(),
            session: None,
            // The leader refuses a write dated ahead of its own clock.
            author_time: self.leader_time,
            operation_id,
            nonce: ProposedWrite::fresh_nonce(),
        }
    }

    /// The write that admits a cluster admin with one sign-in key.
    pub fn admit_admin(
        &self,
        name: String,
        handle: Vec<u8>,
        material: impl Into<UserKeyMaterial>,
    ) -> ProposedWrite {
        let header = self.header(operation::ADMIT_ADMIN);
        let mut write = datamodel::authority::admin_proposal(
            header.author,
            header.author_time,
            header.nonce,
            name,
            handle,
            material,
        );
        write.signing_context_hint = self.root_context(header.operation_id);
        write.header = header;
        write
    }

    /// The write that replaces the sign-in keys of a cluster admin, as
    /// `Operator::root_admins` lists it.
    pub fn recover_admin(
        &self,
        admin: &RootAdmin,
        material: UserKeyMaterial,
    ) -> Result<ProposedWrite> {
        let header = self.header(operation::RECOVER_ROOT_ADMIN);
        let mut write = datamodel::authority::root_recovery(
            header.author,
            header.author_time,
            header.nonce,
            admin,
            material,
        )
        .ok()
        .context("the administrator is not one that the root recovers")?;
        write.signing_context_hint = self.root_context(header.operation_id);
        write.header = header;
        Ok(write)
    }

    /// The writes that make the mutations. The signers of the root submit
    /// them with no session, so each stays within the message that a guest
    /// may send once every signer has signed it.
    pub(super) fn writes(
        &self,
        operation_id: u32,
        mutations: impl IntoIterator<Item = operations::Mutation>,
    ) -> Vec<ProposedWrite> {
        let signers = self.position.state.root_signing.value.signers.len();
        let room = GUEST_LIMIT.saturating_sub(ENVELOPE + SIGNATURE * signers);
        let mut writes: Vec<ProposedWrite> = vec![];
        let mut left = 0;
        for mutation in mutations {
            let mutation = Mutation::from(mutation);
            let size = MUTATION + mutation.body.payload.as_ref().map_or(0, Vec::len);
            if size > left {
                left = room;
                writes.push(ProposedWrite {
                    signing_context_hint: None,
                    header: self.header(operation_id),
                    mutations: vec![],
                    signature: None,
                });
            }
            left = left.saturating_sub(size);
            writes.last_mut().unwrap().mutations.push(mutation);
        }
        writes
    }

    /// The mutations of a write that the leader refused as stale, on the
    /// control head of this inventory, with no signature.
    pub fn rebuilt(&self, write: &ProposedWrite) -> ProposedWrite {
        ProposedWrite {
            signing_context_hint: self.root_context(write.header.operation_id),
            header: self.header(write.header.operation_id),
            mutations: write.mutations.clone(),
            signature: None,
        }
    }
}

/// What the file of a write of the root holds and what it still takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteStatus {
    pub operation_id: u32,
    /// The signers of the root whose signature the write holds.
    pub signed: Vec<u32>,
    /// The signatures that the threshold of the root still takes.
    pub missing: u64,
    /// The signers of the root that have not signed.
    pub unsigned: Vec<u32>,
}

/// Checks the file of a write of the root against a verified position,
/// with every signature it holds.
pub fn write_status(position: &Verified, write: &ProposedWrite) -> Result<WriteStatus> {
    let header = &write.header;
    ensure!(
        header.author_kind == AuthorKind::Root
            && matches!(
                header.operation_id,
                operation::ADMIT_ADMIN
                    | operation::RECOVER_ROOT_ADMIN
                    | operation::REWRAP_RECOVERY
                    | operation::RETIRE_RECOVERY_COPIES
            ),
        "not a write of the root"
    );
    if header.author != u64::from(position.control_seq) {
        return Err(control::Error::Stale.into());
    }
    let proof = match &write.signature {
        Some(encoded) => RootWriteProof::decode(&encoded.0).ok(),
        None => Some(RootWriteProof { signatures: vec![] }),
    };
    let challenge = write.signing_event(None).ok().and_then(|event| {
        RootWriteProof::challenge(
            &position.cluster_id,
            &position.control_head,
            &event,
            write.signing_context_hint,
        )
        .ok()
    });
    let (proof, challenge) = proof
        .zip(challenge)
        .context("malformed write of the root")?;
    let signed: Vec<u32> = proof.signatures.iter().map(|s| s.signer_id).collect();
    ensure!(
        signed.windows(2).all(|pair| pair[0] < pair[1]),
        "the signatures of the write are not in increasing order of signer"
    );
    for signature in &proof.signatures {
        let id = signature.signer_id;
        let signer = control::root_signers(&position.state).find(|signer| signer.id == id);
        ensure!(
            signer.is_some_and(|signer| vault::verify_control_key(
                &signer.keys.signing_key,
                &challenge,
                &signature.signature
            )),
            "the write holds no valid signature of signer {id} of the root"
        );
    }
    let signing = &position.state.root_signing.value;
    Ok(WriteStatus {
        operation_id: header.operation_id,
        missing: signing.threshold.saturating_sub(signed.len() as u64),
        unsigned: signing
            .signers
            .iter()
            .copied()
            .filter(|id| !signed.contains(id))
            .collect(),
        signed,
    })
}

/// As `write_status` for the writes of one file, which are of one operation
/// and hold the signatures of the same signers.
pub fn writes_status(position: &Verified, writes: &[ProposedWrite]) -> Result<WriteStatus> {
    let mut statuses = writes.iter().map(|write| write_status(position, write));
    let first = statuses.next().context("the file holds no write")??;
    for status in statuses {
        ensure!(
            status? == first,
            "the writes of the file are of several operations or signed by different signers"
        );
    }
    Ok(first)
}

/// Adds the signature of one signer of the root. Returns its ID.
pub fn sign_write(
    position: &Verified,
    write: &mut ProposedWrite,
    key: &Arc<Ed25519KeyPair>,
) -> Result<u32> {
    let status = write_status(position, write)?;
    let signer = RootSigner::of(control::root_signers(&position.state), key.clone())
        .context("this key is no signer of the root")?;
    ensure!(
        !status.signed.contains(&signer.id),
        "signer {} has signed the write already",
        signer.id
    );
    auth::authority::sign_root_proposal(
        &position.cluster_id,
        position.control_seq,
        &position.control_head,
        write,
        &signer,
    )
    .expect("a checked write of the root takes the signature of a signer that has not signed");
    Ok(signer.id)
}

/// Adds the signature of one signer of the root to every write of a file.
pub fn sign_writes(
    position: &Verified,
    writes: &mut [ProposedWrite],
    key: &Arc<Ed25519KeyPair>,
) -> Result<()> {
    writes_status(position, writes)?;
    for write in writes {
        sign_write(position, write, key)?;
    }
    Ok(())
}

/// Sends a write of the root to the leader under its operation.
pub async fn submit_write(client: &Client, write: ProposedWrite) -> Result<()> {
    match write.header.operation_id {
        operation::ADMIT_ADMIN => client.admit_admin(write).await,
        operation::RECOVER_ROOT_ADMIN => client.recover_root_admin(write).await,
        operation::REWRAP_RECOVERY => client.rewrap_recovery(write).await,
        operation::RETIRE_RECOVERY_COPIES => client.retire_recovery_copies(write).await,
        _ => bail!("not a write of the root"),
    }?;
    Ok(())
}

/// What the leader answered to the writes of a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Submitted {
    pub accepted: usize,
    /// The writes that the leader refused because it holds a copy that they
    /// create, or no longer holds one that they delete.
    pub repeated: usize,
}

fn repeats(operation_id: u32, error: &anyhow::Error) -> bool {
    let Some(Error::Refused(refusal)) = error.downcast_ref() else {
        return false;
    };
    match operation_id {
        operation::REWRAP_RECOVERY => [
            laws::CUSTODIAL_KEY_RECOVERY_ONE_PER_KEY,
            laws::GUARD_KEY_RECOVERY_ONE_PER_KEY,
        ]
        .iter()
        .any(|law| refusal.detail == law.name),
        operation::RETIRE_RECOVERY_COPIES => refusal.reason == Reason::Conflict,
        _ => false,
    }
}

/// Sends the writes of a file in order. A submission that stopped halfway
/// can be repeated: the writes that the leader took before count as
/// repeated, and the rest go out. `pause` waits about a second, before a
/// write that the leader was too busy for goes out again.
pub async fn submit_writes<P: Future<Output = ()>>(
    client: &Client,
    writes: Vec<ProposedWrite>,
    pause: impl Fn() -> P,
) -> Result<Submitted> {
    let total = writes.len();
    let mut done = Submitted::default();
    for write in writes {
        let operation_id = write.header.operation_id;
        let sent = in_turn(&pause, || submit_write(client, write.clone()));
        match sent.await {
            Ok(()) => done.accepted += 1,
            Err(error) if repeats(operation_id, &error) => done.repeated += 1,
            Err(error) if total == 1 => return Err(error),
            Err(error) => {
                return Err(error.context(format!(
                    "the leader took {} of the {total} writes of the file, and the submission \
                     can be repeated",
                    done.accepted + done.repeated
                )));
            }
        }
    }
    Ok(done)
}

impl Operator {
    /// Signs a write alone, for a root whose threshold is one.
    fn signed_alone(
        &self,
        inventory: &Inventory,
        mut write: ProposedWrite,
    ) -> Result<ProposedWrite> {
        let position = &inventory.position;
        sign_write(position, &mut write, &self.keys.signing)?;
        let missing = write_status(position, &write)?.missing;
        ensure!(
            missing == 0,
            "the write takes {missing} more signatures of the root. Collect them through a file"
        );
        Ok(write)
    }

    pub(super) async fn commit(&self, inventory: &Inventory, write: ProposedWrite) -> Result<()> {
        let write = self.signed_alone(inventory, write)?;
        patiently(|| submit_write(&self.client, write.clone())).await
    }

    // A fresh control position can resolve a stale refusal. Changing the
    // authority reviewed for admission or recovery needs fresh approval.
    async fn write_admin(
        &self,
        prepare: impl Fn(&Inventory) -> Result<ProposedWrite>,
    ) -> Result<()> {
        let mut reviewed = None;
        on_current_head(async || {
            let inventory = self.inventory().await?;
            ensure!(
                *reviewed.get_or_insert(inventory.cluster_authorisation)
                    == inventory.cluster_authorisation,
                "cluster authorisation changed. Review the administrator write again"
            );
            self.commit(&inventory, prepare(&inventory)?).await
        })
        .await
    }

    /// Admits a cluster admin in one call, for a root whose threshold is
    /// one.
    pub async fn admit_admin(
        &self,
        name: &str,
        handle: &[u8],
        material: &UserKeyMaterial,
    ) -> Result<()> {
        self.write_admin(|inventory| {
            Ok(inventory.admit_admin(name.into(), handle.into(), material.clone()))
        })
        .await
    }

    /// Replaces the sign-in keys of a cluster admin in one call, for a
    /// root whose threshold is one.
    pub async fn recover_admin(&self, admin: &RootAdmin, material: &UserKeyMaterial) -> Result<()> {
        self.write_admin(|inventory| inventory.recover_admin(admin, material.clone()))
            .await
    }
}

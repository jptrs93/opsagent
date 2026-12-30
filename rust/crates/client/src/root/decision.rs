//! A control decision from its proposal to the leader. The proposer builds
//! it on a verified position, the signers pass it around as a file and
//! each adds its signature, and anyone relays it.
use super::*;
use datamodel::{
    control::{
        ControlPermission, ControlSignature, ControlState, CustodyEntitlementSelectors,
        RecoveryPolicy, RootSigning, SignatureRole, VerificationPolicy, WrappingKey,
    },
    entities::core::{Node, NodeLifecycleStatus},
    protocols::ControlSubmission,
};
use zeroize::Zeroizing;

/// A decision in preparation. The policies are the ones the decision
/// results in: change a field and `finish` states the update. An entity
/// with an ID changes through a method, once in a decision.
#[derive(Debug)]
pub struct Proposal<'a> {
    position: &'a Verified,
    decision: control::Decision<'a>,
    pub root: RootSigning,
    pub recovery: RecoveryPolicy,
    pub verification: VerificationPolicy,
    nodes: Vec<Node>,
}

impl<'a> Proposal<'a> {
    pub fn new(position: &'a Verified) -> Self {
        let state = &position.state;
        Self {
            position,
            decision: control::Decision::new(state),
            root: state.root_signing.value.clone(),
            recovery: state.recovery_policy.value.clone(),
            verification: state.verification.value.clone(),
            nodes: vec![],
        }
    }

    fn state(&self) -> &'a ControlState {
        &self.position.state
    }

    fn live(&self, principal_id: u32) -> Result<()> {
        ensure!(
            control::principal(self.state(), principal_id).is_some(),
            "principal {principal_id} is not in the control state"
        );
        Ok(())
    }

    fn recipient(&self, id: u32) -> Result<()> {
        let recipients = &self.state().wrapping_recipients;
        ensure!(
            recipients.iter().any(|entry| entry.value.id == id),
            "wrapping recipient {id} is not in the control state"
        );
        Ok(())
    }

    /// Returns the ID of the principal, for the changes that follow.
    pub fn create_principal(&mut self, signing_key: SigningKey) -> u32 {
        self.decision.create_principal(signing_key)
    }

    pub fn create_participant(&mut self, keys: datamodel::control::ParticipantKeys) -> u32 {
        self.decision.create_participant(keys)
    }

    pub fn replace_participant(
        &mut self,
        id: u32,
        keys: datamodel::control::ParticipantKeys,
    ) -> Result<()> {
        self.live(id)?;
        anyhow::ensure!(
            control::leader(self.state()).id != id,
            "use replace-leader-identity for the leader"
        );
        self.decision.replace_keys(id, keys);
        Ok(())
    }

    pub fn replace_transport_key(&mut self, id: u32, pin: [u8; 32]) -> Result<()> {
        self.live(id)?;
        let mut keys = control::principal(self.state(), id).unwrap().keys.clone();
        keys.tls_key_fingerprint = Some(pin);
        self.decision.replace_keys(id, keys);
        Ok(())
    }

    pub fn replace_principal_key(&mut self, id: u32, signing_key: SigningKey) -> Result<()> {
        self.live(id)?;
        self.decision.replace_principal_key(id, signing_key);
        Ok(())
    }

    pub fn delete_principal(&mut self, id: u32) -> Result<()> {
        self.live(id)?;
        self.decision.delete_principal(id);
        Ok(())
    }

    /// The permissions that the principal holds after the decision. None
    /// revokes its grant.
    pub fn set_grant(&mut self, principal_id: u32, permissions: Vec<ControlPermission>) {
        match control::grant(self.state(), principal_id) {
            None if permissions.is_empty() => {}
            None => {
                self.decision.create_grant(principal_id, permissions);
            }
            Some(_) if permissions.is_empty() => self.decision.delete_grant(principal_id),
            Some(grant) if grant.permissions == permissions => {}
            Some(_) => self.decision.update_grant(principal_id, permissions),
        }
    }

    /// The scopes that the principal may hold keys of after the decision.
    /// None deletes its entitlement.
    pub fn set_entitlement(
        &mut self,
        principal_id: u32,
        selectors: Vec<CustodyEntitlementSelectors>,
    ) {
        match control::entitlement(self.state(), principal_id) {
            None if selectors.is_empty() => {}
            None => {
                self.decision.create_entitlement(principal_id, selectors);
            }
            Some(_) if selectors.is_empty() => self.decision.delete_entitlement(principal_id),
            Some(entry) if entry.value.selectors == selectors => {}
            Some(_) => self.decision.update_entitlement(principal_id, selectors),
        }
    }

    pub fn appoint_standby(&mut self, principal_id: u32) {
        self.decision.create_standby(principal_id);
    }

    pub fn remove_standby(&mut self, principal_id: u32) -> Result<()> {
        ensure!(
            control::standby_assignment(self.state(), principal_id).is_some(),
            "principal {principal_id} is not a standby"
        );
        self.decision.delete_standby(principal_id);
        Ok(())
    }

    pub fn appoint_distributor(&mut self, principal_id: u32) {
        self.decision.create_distributor(principal_id);
    }

    pub fn remove_distributor(&mut self, principal_id: u32) -> Result<()> {
        ensure!(
            control::is_distributor(self.state(), principal_id),
            "principal {principal_id} is not a distributor"
        );
        self.decision.delete_distributor(principal_id);
        Ok(())
    }

    /// The standby leads and the outgoing leader becomes a standby.
    /// `resume_from` is the head of an inventory.
    pub fn promote(&mut self, principal_id: u32, resume_from: BlockReference) -> Result<()> {
        ensure!(
            control::standby_assignment(self.state(), principal_id).is_some(),
            "principal {principal_id} is not a standby"
        );
        self.decision.promote(principal_id, resume_from);
        Ok(())
    }

    /// The principal leads and the outgoing leader holds no assignment. A
    /// standby that takes over gives up its standby assignment.
    pub fn set_leader(&mut self, principal_id: u32, resume_from: BlockReference) {
        self.decision.set_leader(principal_id, resume_from);
        if control::standby_assignment(self.state(), principal_id).is_some() {
            self.decision.delete_standby(principal_id);
        }
    }

    /// Returns the ID of the recipient, for `recovery`.
    pub fn create_recipient(&mut self, wrapping_key: WrappingKey) -> u32 {
        self.decision.create_recipient(wrapping_key)
    }

    pub fn replace_recipient_key(&mut self, id: u32, wrapping_key: WrappingKey) -> Result<()> {
        self.recipient(id)?;
        self.decision.replace_recipient_key(id, wrapping_key);
        Ok(())
    }

    pub fn delete_recipient(&mut self, id: u32) -> Result<()> {
        self.recipient(id)?;
        self.decision.delete_recipient(id);
        Ok(())
    }

    /// The recipient of the purpose gets a key that this call generates.
    /// Returns the private half. Keep it before the decision is submitted:
    /// every copy made after acceptance opens only with it.
    pub fn rotate_recipient(&mut self, purpose: Purpose) -> Result<Zeroizing<[u8; 32]>> {
        let (secret, key) = purpose.generate()?;
        let id = purpose.recipient(self.state()).value.id;
        self.decision.replace_recipient_key(id, key);
        Ok(secret)
    }

    /// As `rotate_recipient` with a recipient of its own, which the
    /// recovery policy selects for the purpose from this decision on.
    pub fn select_new_recipient(&mut self, purpose: Purpose) -> Result<Zeroizing<[u8; 32]>> {
        let (secret, key) = purpose.generate()?;
        let id = self.decision.create_recipient(key);
        match purpose {
            Purpose::Custody => self.recovery.custody = id,
            Purpose::Guard => self.recovery.guard = id,
        }
        Ok(secret)
    }

    /// Optionally admit a matching active node for an unbound leader or standby.
    /// Supply a zero ID and no worker capability.
    pub fn admit(&mut self, node: Node) {
        self.decision.bind_transport(
            &node.unredacted.signing_key.public_key.0,
            node.unredacted.reported.tls_key_fingerprint,
        );
        self.nodes.push(node);
    }

    /// The file that the signers pass around, with no signature yet.
    pub fn finish(mut self) -> Result<ControlSubmission> {
        let state = self.state();
        if self.root != state.root_signing.value {
            self.decision.set_root_signing(self.root);
        }
        if self.recovery != state.recovery_policy.value {
            self.decision.set_recovery_policy(self.recovery);
        }
        if self.verification != state.verification.value {
            self.decision.set_verification_policy(self.verification);
        }
        let mut submission = vault::propose(self.position, self.decision.finish())?;
        let after = vault::check_submission(self.position, &submission)?
            .candidate
            .state;
        let joined = control::transition(state, &after).members_joined;
        for node in &self.nodes {
            let node = &node.unredacted;
            let key = SigningKey {
                scheme: SignatureScheme::Ed25519,
                public_key: node.signing_key.public_key.0.clone(),
            };
            ensure!(
                node.id == 0
                    && node.status == NodeLifecycleStatus::MemberActive
                    && node.capabilities.containers.is_none()
                    && control::principal_by_key(&after, &key)
                        .is_some_and(|principal| joined.contains(&principal.id)),
                "the node {} is not the control-only node of a principal that the decision \
                 makes the leader or a standby",
                node.operator.name.0
            );
        }
        submission.nodes = self.nodes;
        Ok(submission)
    }
}

/// What a decision file holds and what it still takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionStatus {
    /// The decision applied to the position: the sequence number it takes,
    /// the head that each signature is over and the state it results in.
    pub candidate: Candidate,
    pub outstanding: Outstanding,
    /// The signatures authorise the decision.
    pub authorised: bool,
}

/// Checks a decision file against a verified position, with every
/// signature it holds. The signatures are in `submission.write.signatures`.
pub fn decision_status(
    position: &Verified,
    submission: &ControlSubmission,
) -> Result<DecisionStatus> {
    let checked = vault::check_submission(position, submission)?;
    let write = &submission.write;
    let outstanding = control::outstanding(
        &position.state,
        &checked.candidate.state,
        &write.changes,
        &write.signatures,
    );
    Ok(DecisionStatus {
        candidate: checked.candidate,
        outstanding,
        authorised: checked.accepted.is_some(),
    })
}

/// Adds every signature that the key may give: as a signer of the root of
/// the position, as a signer of the root that the decision brings in, or
/// as a grantee on a decision with no signature yet. A signer of the
/// current root signs before one that is only of the incoming root.
/// Returns the signatures added.
pub fn sign_decision(
    position: &Verified,
    submission: &mut ControlSubmission,
    key: &Arc<Ed25519KeyPair>,
) -> Result<Vec<ControlSignature>> {
    use SignatureRole::{Grantee, IncomingRoot, Root};
    let checked = vault::check_submission(position, submission)?;
    let (before, after) = (&position.state, &checked.candidate.state);
    let mut signers = vec![];
    if let Some(signer) = RootSigner::of(control::root_signers(before), key.clone()) {
        signers.push((signer, Root));
    }
    if control::changes_root(before, after)
        && let Some(signer) = RootSigner::of(control::root_signers(after), key.clone())
    {
        signers.push((signer, IncomingRoot));
    }
    if signers.is_empty()
        && submission.write.signatures.is_empty()
        && let Some(principal) = control::principal_by_key(before, &principal_key(key))
        && control::outstanding(before, after, &submission.write.changes, &[])
            .grantees
            .contains(&principal.id)
    {
        signers.push((RootSigner::new(principal.id, key.clone()), Grantee));
    }
    let mut added = vec![];
    for (signer, role) in signers {
        let given = |s: &ControlSignature| s.role == role && s.principal_id == signer.id;
        if submission.write.signatures.iter().any(given) {
            continue;
        }
        vault::countersign(position, submission, &signer, role)?;
        added.push(submission.write.signatures.last().unwrap().clone());
    }
    ensure!(
        !added.is_empty(),
        "this key has no signature to add to the decision"
    );
    Ok(added)
}

/// Relays a decision to the leader.
pub async fn submit_decision(client: &Client, submission: ControlSubmission) -> Result<()> {
    patiently(|| async { Ok(client.submit_control(submission.clone()).await?) }).await?;
    Ok(())
}

impl Operator {
    /// Proposes, signs and submits a decision in one call, for a root
    /// whose threshold this phrase reaches. `incoming` holds the other keys
    /// of an incoming root.
    pub async fn decide(
        &self,
        incoming: &[Arc<Ed25519KeyPair>],
        build: impl FnOnce(&mut Proposal<'_>, &Inventory) -> Result<()>,
    ) -> Result<()> {
        let inventory = self.inventory().await?;
        let position = &inventory.position;
        let mut proposal = Proposal::new(position);
        build(&mut proposal, &inventory)?;
        let mut submission = proposal.finish()?;
        for key in std::iter::once(&self.keys.signing).chain(incoming) {
            sign_decision(position, &mut submission, key)?;
        }
        authorised(position, &submission)?;
        submit_decision(&self.client, submission).await
    }
}

/// The status of a decision that its signatures authorise.
pub fn authorised(position: &Verified, submission: &ControlSubmission) -> Result<DecisionStatus> {
    let status = decision_status(position, submission)?;
    let lacks = &status.outstanding;
    ensure!(
        status.authorised,
        "the decision takes {} more signatures of the root and {} of the incoming root. \
         Collect them through a file",
        lacks.root,
        lacks.incoming
    );
    Ok(status)
}

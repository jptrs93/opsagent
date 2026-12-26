//! What a signer of the root does with a control decision on its own
//! device. It applies the decision to a position that it verified itself
//! and signs the control head that results. It never signs a head that
//! another party states.
use super::*;
use ::control::{Candidate, Error, Verified};
use datamodel::{
    control::{
        ControlChanges, ControlPrincipal, EntityVersion, SignatureRole, SignatureScheme, SigningKey,
    },
    laws,
    protocols::{ClusterCaOffer, ControlSubmission},
};
use ring::signature::Ed25519KeyPair;

/// One signature under a signing key of the control state: on a control
/// head, on a root bundle, on a write of the root or on a read that a
/// signer of the root authorises.
pub fn verify_control_key(key: &SigningKey, message: &[u8; 32], signature: &[u8]) -> bool {
    use ring::signature::{
        ECDSA_P256_SHA256_FIXED, ED25519, UnparsedPublicKey, VerificationAlgorithm,
    };
    let algorithm: &dyn VerificationAlgorithm = match key.scheme {
        SignatureScheme::Ed25519 => &ED25519,
        SignatureScheme::EcdsaP256 => &ECDSA_P256_SHA256_FIXED,
    };
    UnparsedPublicKey::new(algorithm, &key.public_key)
        .verify(message, signature)
        .is_ok()
}

/// A grantee holds an independently generated Ed25519 seed.
pub fn authority_signer(credential: &Credential) -> Option<Ed25519KeyPair> {
    Ed25519KeyPair::from_seed_unchecked(&credential.0).ok()
}

/// The offer of a cluster CA that the leader signed for one request of the
/// root.
pub fn valid_ca_offer(
    offer: &ClusterCaOffer,
    request: &[u8; 32],
    leader: &ControlPrincipal,
) -> bool {
    verify_control_key(
        &leader.signing_key,
        &offer.digest(request),
        &offer.signature,
    )
}

/// A decision on a verified position as the file that its signers pass
/// around, with no signature yet. The caller adds the nodes that the
/// submission states.
pub fn propose(previous: &Verified, changes: ControlChanges) -> Result<ControlSubmission, Error> {
    let candidate = ::control::prepare(previous, &changes)?;
    Ok(ControlSubmission {
        control_seq: EntityVersion(candidate.control_seq),
        write: ControlWrite {
            changes,
            signatures: vec![],
        },
        nodes: vec![],
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedSubmission {
    /// The decision applied to the position. Every signature is over its
    /// control head.
    pub candidate: Candidate,
    /// The position after the decision, where its signatures authorise it.
    /// Without it the decision waits for more signatures.
    pub accepted: Option<Verified>,
}

/// Checks a submission and the signatures it holds so far. A signature
/// that does not verify, or that its signer may not give, refuses the
/// whole file. Signatures below a threshold do not. Replay reads the
/// signatures of an incoming root only beside a signature of the current
/// root, so a file with no other signature is refused.
pub fn check_submission(
    previous: &Verified,
    submission: &ControlSubmission,
) -> Result<CheckedSubmission, Error> {
    let control_seq = submission.control_seq.0;
    if previous.control_seq.checked_add(1) != Some(control_seq) {
        return Err(Error::Stale);
    }
    let write = &submission.write;
    let candidate = ::control::prepare(previous, &write.changes)?;
    let short = [
        Error::Law(&laws::CONTROL_WRITE_SIGNED_SUCCESSOR),
        Error::Access(&laws::CONTROL_WRITE_ROOT),
        Error::Access(&laws::CONTROL_WRITE_INCOMING_ROOT),
    ];
    let accepted = match ::control::accept(
        previous,
        control_seq,
        &write.changes,
        &write.signatures,
        verify_control_key,
    ) {
        Ok(next) => Some(next),
        Err(refused) if short.contains(&refused) => None,
        Err(refused) => return Err(refused),
    };
    Ok(CheckedSubmission {
        candidate,
        accepted,
    })
}

/// Add the signature of one signer over the control head of a submission
/// that `check_submission` accepts, and check the submission with it. The
/// role states the root that the signer is of: the root of the position,
/// or the root that the decision brings in. A signer of the current root
/// signs first. A refused signature leaves the submission as it was.
pub fn countersign(
    previous: &Verified,
    submission: &mut ControlSubmission,
    signer: &RootSigner,
    role: SignatureRole,
) -> Result<CheckedSubmission, Error> {
    let head = check_submission(previous, submission)?
        .candidate
        .control_head;
    submission
        .write
        .signatures
        .push(signer.sign_head(&head, role));
    let checked = check_submission(previous, submission);
    if checked.is_err() {
        submission.write.signatures.pop();
    }
    checked
}

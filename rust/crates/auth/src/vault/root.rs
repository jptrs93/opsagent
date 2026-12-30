//! What a holder of root keys has on its own device. The node never holds
//! any of it.
use super::*;
use admin_key::root::Phrase;
use custody::RecoverySecret;
use datamodel::{
    control::{
        ControlPrincipal, ControlSignature, ControlState, RecipientEntry, SignatureRole,
        SignatureScheme, SigningKey, WrappingKey, WrappingRecipient, WrappingScheme,
    },
    laws::{self, Law},
    protocols::RootSignerAnswer,
    wire::CheckpointPin,
};
use ring::signature::{Ed25519KeyPair, KeyPair};

/// One signer of the root and its Ed25519 key. The ID is the ID of its
/// principal.
pub struct RootSigner {
    pub id: u32,
    key: Arc<Ed25519KeyPair>,
}

impl std::fmt::Debug for RootSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RootSigner")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

fn signing_key(key: &Ed25519KeyPair) -> SigningKey {
    SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: key.public_key().as_ref().to_vec(),
    }
}

impl RootSigner {
    pub fn new(id: u32, key: impl Into<Arc<Ed25519KeyPair>>) -> Self {
        Self {
            id,
            key: key.into(),
        }
    }

    pub fn public(&self) -> ControlPrincipal {
        ControlPrincipal {
            id: self.id,
            keys: datamodel::control::ParticipantKeys::signing(signing_key(&self.key)),
        }
    }

    /// The signer among these that holds this key.
    pub fn of<'a>(
        signers: impl IntoIterator<Item = &'a ControlPrincipal>,
        key: impl Into<Arc<Ed25519KeyPair>>,
    ) -> Option<Self> {
        let key = key.into();
        let public = signing_key(&key);
        let signer = signers.into_iter().find(|s| s.keys.signing_key == public)?;
        Some(Self::new(signer.id, key))
    }

    pub fn sign(&self, digest: &[u8; 32]) -> [u8; 64] {
        self.key.sign(digest).as_ref().try_into().unwrap()
    }

    pub fn sign_head(&self, control_head: &[u8; 32], role: SignatureRole) -> ControlSignature {
        ControlSignature {
            principal_id: self.id,
            role,
            signature: self.sign(control_head),
        }
    }

    pub fn answer(&self, digest: &[u8; 32], checkpoint: Option<CheckpointPin>) -> RootSignerAnswer {
        RootSignerAnswer {
            signer_id: self.id,
            signature: self.sign(digest),
            checkpoint,
        }
    }

    pub fn sign_bundle(&self, file: &mut RootBundleFile) -> Option<()> {
        let stated = file.bundle.signers.iter().find(|s| s.id == self.id)?;
        if *stated != self.public() || file.signatures.iter().any(|s| s.signer_id == self.id) {
            return None;
        }
        file.signatures.push(RootSignature {
            signer_id: self.id,
            signature: self.sign(&::control::root_bundle_digest(&file.bundle)),
        });
        file.signatures.sort_by_key(|s| s.signer_id);
        Some(())
    }
}

/// The three keys of one phrase.
#[derive(Debug)]
pub struct RootKeys {
    pub signing: Arc<Ed25519KeyPair>,
    pub custody: RecoverySecret,
    pub guard: RecoverySecret,
}

impl RootKeys {
    pub fn of(phrase: &Phrase) -> Self {
        Self {
            signing: Arc::new(phrase.signer()),
            custody: RecoverySecret::new(WrappingScheme::HpkeX25519, phrase.custody_recovery()),
            guard: RecoverySecret::new(WrappingScheme::MlKem768X25519, phrase.guard_recovery()),
        }
    }

    pub fn signing_key(&self) -> SigningKey {
        signing_key(&self.signing)
    }

    /// The bundle of a cluster whose root is this one phrase.
    pub fn bundle(&self) -> RootBundle {
        root_bundle(
            vec![self.signing_key()],
            1,
            self.custody.wrapping_key(),
            self.guard.wrapping_key(),
        )
    }

    /// The bundle with the signature of its one signer, for the installer.
    pub fn bundle_file(&self) -> RootBundleFile {
        let mut file = RootBundleFile {
            bundle: self.bundle(),
            signatures: vec![],
        };
        RootSigner::new(1, self.signing.clone())
            .sign_bundle(&mut file)
            .unwrap();
        file
    }

    pub fn signer(&self, state: &ControlState) -> Option<RootSigner> {
        RootSigner::of(::control::root_signers(state), self.signing.clone())
    }

    pub fn recovery(&self, recipient: &RecipientEntry) -> Option<&RecoverySecret> {
        [&self.custody, &self.guard]
            .into_iter()
            .find(|secret| secret.wrapping_key() == recipient.value.wrapping_key)
    }

    pub fn rewrap_key_copy(
        &self,
        from: &RecipientEntry,
        to: &RecipientEntry,
        key: &CustodyKeyContext,
        copy: &CustodialKeyRecovery,
    ) -> Option<CustodialKeyRecovery> {
        custody::rewrap_key_copy(self.recovery(from)?, from, to, key, copy)
    }

    pub fn rewrap_guard_copy(
        &self,
        from: &RecipientEntry,
        to: &RecipientEntry,
        cluster: &[u8; 32],
        guard: &GuardKey,
        copy: &GuardKeyRecovery,
    ) -> Option<GuardKeyRecovery> {
        custody::rewrap_guard_copy(self.recovery(from)?, from, to, cluster, guard, copy)
    }
}

/// The IDs are those that the founding decision allocates.
pub fn root_bundle(
    signers: Vec<SigningKey>,
    threshold: u64,
    custody: WrappingKey,
    guard: WrappingKey,
) -> RootBundle {
    let recipient = |id, wrapping_key| WrappingRecipient { id, wrapping_key };
    RootBundle {
        signers: (1..)
            .zip(signers)
            .map(|(id, signing_key)| ControlPrincipal {
                id,
                keys: datamodel::control::ParticipantKeys::signing(signing_key),
            })
            .collect(),
        threshold,
        custody: recipient(1, custody),
        guard: recipient(2, guard),
    }
}

pub fn verify_bundle_file(file: &RootBundleFile) -> Result<&RootBundle, &'static Law> {
    let bundle = &file.bundle;
    let signers = &bundle.signers;
    let hold = |holds: bool, law: &'static Law| if holds { Ok(()) } else { Err(law) };
    hold(
        (1..=signers.len() as u64).contains(&bundle.threshold),
        &laws::ROOT_BUNDLE_REACHABLE,
    )?;
    hold(
        signers.iter().enumerate().all(|(i, signer)| {
            signers[..i]
                .iter()
                .all(|other| other.keys.signing_key != signer.keys.signing_key)
        }),
        &laws::ROOT_BUNDLE_DISTINCT_SIGNERS,
    )?;
    hold(
        bundle.custody.wrapping_key.scheme == WrappingScheme::HpkeX25519
            && bundle.guard.wrapping_key.scheme == WrappingScheme::MlKem768X25519,
        &laws::ROOT_BUNDLE_RECIPIENT_SCHEMES,
    )?;
    hold(
        (1..).zip(signers).all(|(id, signer)| signer.id == id)
            && bundle.custody.id == 1
            && bundle.guard.id == 2,
        &laws::ROOT_BUNDLE_FOUNDING_IDS,
    )?;
    let digest = ::control::root_bundle_digest(bundle);
    hold(
        file.signatures.len() == signers.len()
            && signers.iter().all(|signer| {
                file.signatures
                    .iter()
                    .find(|s| s.signer_id == signer.id)
                    .is_some_and(|s| {
                        verify_control_key(&signer.keys.signing_key, &digest, &s.signature)
                    })
            }),
        &laws::ROOT_BUNDLE_FILE_PROOF_OF_SIGNING_KEYS,
    )?;
    Ok(bundle)
}

pub fn generate_wrapping_key(scheme: WrappingScheme) -> Option<(Zeroizing<[u8; 32]>, WrappingKey)> {
    let mut secret = Zeroizing::new([0; 32]);
    getrandom::fill(&mut *secret).ok()?;
    let key = RecoverySecret::new(scheme, secret.clone()).wrapping_key();
    Some((secret, key))
}

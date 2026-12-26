//! Wrapping recipients of the control state and the copies sealed to them. A
//! copy needs only the public key, so the holder of a recovery key takes no
//! part in making one. The custody recipient is X25519, since the public
//! keys of scope keys are in the log anyway. The guard recipient is
//! ML-KEM-768 with X25519.
use super::{Hash, Hkdf, NonEmptyBytes, Sha256, Share, Zeroizing, encode, point, random};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use datamodel::{
    Record,
    control::{RecipientEntry, WrappingKey, WrappingScheme},
    entities::core::{
        self, CustodialKeyRecovery, CustodialKeyRecoveryMaterial as Material, CustodianPair,
        CustodySuite, GuardKey, GuardKeyRecovery, LogicalCustodialKeyRecovery,
        LogicalGuardKeyRecovery, PositiveU32, SealedCopy, WrappingKeyRef,
    },
    protocols::{CustodyKeyContext, ShareRole},
};
use hpke::{
    Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::ChaCha20Poly1305, kdf::HkdfSha256,
    kem::X25519HkdfSha256 as X25519,
};
use sha2::Digest;
use x_wing::{
    DecapsulationKeyRejectNonContrib, Decapsulator, Encapsulate, EncapsulationKey, KeyExport,
    TryDecapsulate,
};

const HPKE_INFO: &[u8] = b"OpenDeploy/sealed-copy/hpke-x25519/v1";
const HYBRID_SALT: &[u8] = b"OpenDeploy/sealed-copy/mlkem768-x25519/v1";

/// The private half of the key of a wrapping recipient, on the device of
/// its holder.
pub struct RecoverySecret {
    scheme: WrappingScheme,
    secret: Zeroizing<Hash>,
}

impl std::fmt::Debug for RecoverySecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoverySecret")
            .field("scheme", &self.scheme)
            .finish_non_exhaustive()
    }
}

fn cipher(key: &[u8]) -> Option<XChaCha20Poly1305> {
    XChaCha20Poly1305::new_from_slice(key).ok()
}

fn hybrid_key(shared: &[u8], context: &[u8]) -> Zeroizing<Hash> {
    let mut key = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(HYBRID_SALT), shared)
        .expand(&Sha256::digest(context), &mut *key)
        .unwrap();
    key
}

impl RecoverySecret {
    /// HpkeX25519 takes the 32 bytes as the private key. MlKem768X25519
    /// takes them as the seed of the key pair.
    pub fn new(scheme: WrappingScheme, secret: Zeroizing<Hash>) -> Self {
        Self { scheme, secret }
    }

    pub fn generate(scheme: WrappingScheme) -> Option<Self> {
        Some(Self::new(scheme, Zeroizing::new(random()?)))
    }

    pub fn scheme(&self) -> WrappingScheme {
        self.scheme
    }

    pub fn wrapping_key(&self) -> WrappingKey {
        let public_key = match self.scheme {
            WrappingScheme::HpkeX25519 => {
                let private = <X25519 as Kem>::PrivateKey::from_bytes(&*self.secret).unwrap();
                <X25519 as Kem>::sk_to_pk(&private).to_bytes().to_vec()
            }
            WrappingScheme::MlKem768X25519 => DecapsulationKeyRejectNonContrib::from(*self.secret)
                .encapsulation_key()
                .to_bytes()
                .to_vec(),
        };
        WrappingKey {
            scheme: self.scheme,
            public_key,
        }
    }

    fn opens(&self, recipient: &RecipientEntry, copy: &WrappingKeyRef) -> bool {
        *copy == WrappingKeyRef::from(recipient)
            && recipient.value.wrapping_key == self.wrapping_key()
    }

    pub fn open(&self, context: &[u8], copy: &SealedCopy) -> Option<Zeroizing<Vec<u8>>> {
        let key = match self.scheme {
            WrappingScheme::HpkeX25519 => {
                let private = <X25519 as Kem>::PrivateKey::from_bytes(&*self.secret).ok()?;
                let (enc, wrapped) = copy.encapsulation.0.split_at_checked(32)?;
                let enc = <X25519 as Kem>::EncappedKey::from_bytes(enc).ok()?;
                Zeroizing::new(
                    hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, X25519>(
                        &OpModeR::Base,
                        &private,
                        &enc,
                        HPKE_INFO,
                        wrapped,
                        context,
                    )
                    .ok()?,
                )
            }
            WrappingScheme::MlKem768X25519 => {
                let private = DecapsulationKeyRejectNonContrib::from(*self.secret);
                let encapsulation = copy.encapsulation.0.as_slice().try_into().ok()?;
                let shared = Zeroizing::new(private.try_decapsulate(encapsulation).ok()?);
                Zeroizing::new(hybrid_key(shared.as_slice(), context).to_vec())
            }
        };
        let nonce: &[u8; 24] = copy.nonce.0.as_slice().try_into().ok()?;
        cipher(&key)?
            .decrypt(
                nonce.into(),
                Payload {
                    msg: &copy.ciphertext.0,
                    aad: context,
                },
            )
            .ok()
            .map(Zeroizing::new)
    }

    pub fn open_guard_copy(
        &self,
        recipient: &RecipientEntry,
        cluster: &Hash,
        guard: &GuardKey,
        copy: &GuardKeyRecovery,
    ) -> Option<Zeroizing<Vec<u8>>> {
        let reference = &copy.unredacted.recipient;
        if !self.opens(recipient, reference) || copy.unredacted.guard_key_id != guard.id {
            return None;
        }
        let context = guard_copy_context(cluster, guard.version, reference);
        let material = self.open(&context, &copy.redacted.wrap)?;
        (guard.commitment == Some(guard_commitment(&material))).then_some(material)
    }

    /// The private key of a Standard key, or the custodian share and the
    /// leader share of the original pair of a TDH2a key.
    pub fn open_key_copy(
        &self,
        recipient: &RecipientEntry,
        key: &CustodyKeyContext,
        copy: &CustodialKeyRecovery,
    ) -> Option<(Share, Option<Share>)> {
        let copy = LogicalCustodialKeyRecovery::try_from(copy.clone()).ok()?;
        let reference = &copy.recipient;
        if !self.opens(recipient, reference) || copy.key_id != key.key.id {
            return None;
        }
        let unwrap = |copy: &SealedCopy, pair| {
            let material = self.open(&scope_copy_context(key, reference, pair), copy)?;
            Share::restore(key.suite, &material)
        };
        let (custodian, leader) = match (&copy.material, key.suite) {
            (Material::Standard(s), CustodySuite::Standard) => {
                (unwrap(&s.wrapped_private_key, None)?, None)
            }
            (Material::Threshold(t), CustodySuite::Tdh2a) => {
                let pair = |role| Some((role, t.custodian_point, t.leader_point));
                let custodian = unwrap(&t.wrapped_custodian_share, pair(ShareRole::Custodian))?;
                let leader = unwrap(&t.wrapped_leader_share, pair(ShareRole::Leader))?;
                if (custodian.public(), leader.public()) != (t.custodian_point, t.leader_point) {
                    return None;
                }
                (custodian, Some(leader))
            }
            _ => return None,
        };
        let k = &key.key;
        let opened = custodian.context(leader.as_ref(), key.cluster, k.id, k.scope(), k.epoch.0)?;
        (opened == *key).then_some((custodian, leader))
    }
}

/// The public key has the form its scheme states.
pub fn valid_key(key: &WrappingKey) -> bool {
    match key.scheme {
        WrappingScheme::HpkeX25519 => {
            <X25519 as Kem>::PublicKey::from_bytes(&key.public_key).is_ok()
        }
        WrappingScheme::MlKem768X25519 => {
            EncapsulationKey::try_from(key.public_key.as_slice()).is_ok()
        }
    }
}

/// Seal material to a wrapping key. The context authenticates what the copy
/// holds and for whom.
pub fn seal_copy(key: &WrappingKey, context: &[u8], material: &[u8]) -> Option<SealedCopy> {
    let (encapsulation, secret) = match key.scheme {
        WrappingScheme::HpkeX25519 => {
            let public = <X25519 as Kem>::PublicKey::from_bytes(&key.public_key).ok()?;
            let secret = Zeroizing::new(random::<32>()?);
            let (enc, wrapped) = hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, X25519>(
                &OpModeS::Base,
                &public,
                HPKE_INFO,
                &*secret,
                context,
            )
            .ok()?;
            let mut encapsulation = enc.to_bytes().to_vec();
            encapsulation.extend(wrapped);
            (encapsulation, secret)
        }
        WrappingScheme::MlKem768X25519 => {
            let public = EncapsulationKey::try_from(key.public_key.as_slice()).ok()?;
            let (encapsulation, shared) = public.encapsulate();
            let shared = Zeroizing::new(shared);
            (
                encapsulation.to_vec(),
                hybrid_key(shared.as_slice(), context),
            )
        }
    };
    let nonce = random::<24>()?;
    let ciphertext = cipher(&*secret)?
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: material,
                aad: context,
            },
        )
        .ok()?;
    Some(SealedCopy {
        encapsulation: NonEmptyBytes(encapsulation),
        nonce: NonEmptyBytes(nonce.to_vec()),
        ciphertext: NonEmptyBytes(ciphertext),
    })
}

/// What the copy of a guard version authenticates.
pub fn guard_copy_context(
    cluster: &Hash,
    version: PositiveU32,
    recipient: &WrappingKeyRef,
) -> Vec<u8> {
    [
        b"OpenDeploy/guard-recovery/v2".as_slice(),
        cluster,
        &version.0.to_be_bytes(),
        &recipient.recipient_id.to_be_bytes(),
        &recipient.version.0.to_be_bytes(),
    ]
    .concat()
}

/// What the copy of a scope key or of one share of it authenticates. The
/// context of the key covers the cluster, the suite, the scope and the
/// epoch. A share of a pair states its role, the custodian point and the
/// leader point.
pub fn scope_copy_context(
    key: &CustodyKeyContext,
    recipient: &WrappingKeyRef,
    pair: Option<(ShareRole, Hash, Hash)>,
) -> Vec<u8> {
    let role: &[u8] = match pair {
        None => b"private",
        Some((ShareRole::Custodian, ..)) => b"custodian",
        Some((ShareRole::Leader, ..)) => b"leader",
    };
    let mut context = [
        b"OpenDeploy/custodial-recovery/v3".as_slice(),
        &key.encoded(),
        &recipient.recipient_id.to_be_bytes(),
        &recipient.version.0.to_be_bytes(),
        role,
    ]
    .concat();
    if let Some((_, custodian, leader)) = pair {
        context.extend(custodian);
        context.extend(leader);
    }
    context
}

pub fn seal_guard_copy(
    recipient: &RecipientEntry,
    cluster: &Hash,
    version: PositiveU32,
    material: &[u8],
) -> Option<SealedCopy> {
    seal_copy(
        &recipient.value.wrapping_key,
        &guard_copy_context(cluster, version, &recipient.into()),
        material,
    )
}

/// The copy of a private key, or of one share of a pair with its role, the
/// custodian point and the leader point.
pub fn seal_share_copy(
    recipient: &RecipientEntry,
    key: &CustodyKeyContext,
    share: &Share,
    pair: Option<(ShareRole, Hash, Hash)>,
) -> Option<SealedCopy> {
    seal_copy(
        &recipient.value.wrapping_key,
        &scope_copy_context(key, &recipient.into(), pair),
        &share.material(),
    )
}

fn key_copy(
    recipient: &RecipientEntry,
    key: &CustodyKeyContext,
    material: Material,
) -> CustodialKeyRecovery {
    CustodialKeyRecovery::from(LogicalCustodialKeyRecovery {
        id: 0,
        key_id: key.key.id,
        recipient: recipient.into(),
        material,
    })
}

/// The copy that a holder makes of an established key for one version of
/// the custody recipient: its private key under Standard, and under TDH2a
/// its custodian share of a pair beside the leader share of the same pair,
/// which the leader sealed to the same version.
pub fn recovery_copy(
    recipient: &RecipientEntry,
    key: &CustodyKeyContext,
    holder: &Share,
    pair: Option<(&CustodianPair, SealedCopy)>,
) -> Option<CustodialKeyRecovery> {
    let public = key.key.public_key()?;
    let material = match (key.suite, pair) {
        (CustodySuite::Standard, None) if holder.public() == public => {
            Material::Standard(core::Standard {
                wrapped_private_key: seal_share_copy(recipient, key, holder, None)?,
            })
        }
        (CustodySuite::Tdh2a, Some((pair, wrapped_leader_share))) => {
            let (custodian_point, leader_point) = (pair.custodian_point, pair.leader_point);
            if pair.key_id != key.key.id
                || holder.public() != custodian_point
                || encode(point(custodian_point)? + point(leader_point)?) != public
            {
                return None;
            }
            let role = Some((ShareRole::Custodian, custodian_point, leader_point));
            Material::Threshold(core::Threshold {
                custodian_point,
                leader_point,
                wrapped_custodian_share: seal_share_copy(recipient, key, holder, role)?,
                wrapped_leader_share,
            })
        }
        _ => return None,
    };
    Some(key_copy(recipient, key, material))
}

pub fn rewrap_key_copy(
    secret: &RecoverySecret,
    from: &RecipientEntry,
    to: &RecipientEntry,
    key: &CustodyKeyContext,
    copy: &CustodialKeyRecovery,
) -> Option<CustodialKeyRecovery> {
    let (custodian, leader) = secret.open_key_copy(from, key, copy)?;
    let material = match &leader {
        None => Material::Standard(core::Standard {
            wrapped_private_key: seal_share_copy(to, key, &custodian, None)?,
        }),
        Some(leader) => {
            let (custodian_point, leader_point) = (custodian.public(), leader.public());
            let wrap = |share, role| {
                seal_share_copy(to, key, share, Some((role, custodian_point, leader_point)))
            };
            Material::Threshold(core::Threshold {
                custodian_point,
                leader_point,
                wrapped_custodian_share: wrap(&custodian, ShareRole::Custodian)?,
                wrapped_leader_share: wrap(leader, ShareRole::Leader)?,
            })
        }
    };
    Some(key_copy(to, key, material))
}

pub fn rewrap_guard_copy(
    secret: &RecoverySecret,
    from: &RecipientEntry,
    to: &RecipientEntry,
    cluster: &Hash,
    guard: &GuardKey,
    copy: &GuardKeyRecovery,
) -> Option<GuardKeyRecovery> {
    let material = secret.open_guard_copy(from, cluster, guard, copy)?;
    Some(GuardKeyRecovery::from(LogicalGuardKeyRecovery {
        id: 0,
        guard_key_id: guard.id,
        recipient: to.into(),
        wrap: seal_guard_copy(to, cluster, guard.version, &material)?,
    }))
}

/// What GuardKey.commitment holds for a key.
pub fn guard_commitment(key: &[u8]) -> Hash {
    let mut h = Sha256::new();
    h.update(b"OpenDeploy/guard-key/v1");
    h.update(key);
    h.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::{
        control::{EntityVersion, WrappingRecipient},
        custody::{Holder, Scope},
        entities::core::SpaceNumber,
    };

    const CLUSTER: Hash = [7; 32];

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn unhex<const N: usize>(text: &str) -> [u8; N] {
        std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
    }

    fn recipient(secret: &RecoverySecret, id: u32, version: u32) -> RecipientEntry {
        RecipientEntry {
            version: EntityVersion(version),
            value: WrappingRecipient {
                id,
                wrapping_key: secret.wrapping_key(),
            },
        }
    }

    fn key_copy(
        suite: CustodySuite,
        to: &RecipientEntry,
    ) -> (
        CustodyKeyContext,
        Share,
        Option<Share>,
        CustodialKeyRecovery,
    ) {
        let custodian = Share::generate(suite).unwrap();
        let leader = (suite == CustodySuite::Tdh2a).then(|| Share::generate(suite).unwrap());
        let scope = Scope::Space(SpaceNumber(2));
        let key = custodian
            .context(leader.as_ref(), CLUSTER, 4, scope, 1)
            .unwrap();
        let pair = leader.as_ref().map(|leader| {
            leader
                .initial_record(&custodian, &key, Holder::Entitlement(5), [3; 32])
                .unwrap()
        });
        let sealed = pair.as_ref().map(|pair| {
            let role = (ShareRole::Leader, pair.custodian_point, pair.leader_point);
            let leader = leader.as_ref().unwrap();
            (pair, seal_share_copy(to, &key, leader, Some(role)).unwrap())
        });
        let copy = recovery_copy(to, &key, &custodian, sealed).unwrap();
        (key, custodian, leader, copy)
    }

    fn guard_copy(to: &RecipientEntry, material: &[u8]) -> (GuardKey, GuardKeyRecovery) {
        let guard = GuardKey {
            id: 6,
            version: PositiveU32(2),
            commitment: Some(guard_commitment(material)),
        };
        let copy = GuardKeyRecovery::from(LogicalGuardKeyRecovery {
            id: 0,
            guard_key_id: guard.id,
            recipient: to.into(),
            wrap: seal_guard_copy(to, &CLUSTER, guard.version, material).unwrap(),
        });
        (guard, copy)
    }

    // The first vector of draft-connolly-cfrg-xwing-kem, spec/test-vectors.json.
    #[test]
    fn the_hybrid_scheme_matches_the_vectors_of_the_draft() {
        let seed = unhex("7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26");
        let eseed: [u8; 64] = unhex(
            "3cb1eea988004b93103cfb0aeefd2a686e01fa4a58e8a3639ca8a1e3f9ae57e2\
             35b8cc873c23dc62b8d260169afa2f75ab916a58d974918835d25e6a435085b2",
        );
        let secret = RecoverySecret::new(WrappingScheme::MlKem768X25519, Zeroizing::new(seed));
        let public = secret.wrapping_key().public_key;
        assert_eq!(public.len(), x_wing::ENCAPSULATION_KEY_SIZE);
        assert_eq!(
            hex(&Sha256::digest(&public)),
            "2e816deebcd76c5c80d0cd2d174478871658e8e2ff42bc9d4a6e486372e856bb"
        );
        let key = EncapsulationKey::try_from(public.as_slice()).unwrap();
        let (ct, ss) = key.encapsulate_deterministic(&eseed.into());
        assert_eq!(
            hex(&Sha256::digest(ct.as_slice())),
            "17cd532d657e44c897ca6583e548a5424fc70bf54f99515a4d2bcf99e3469f33"
        );
        assert_eq!(
            hex(ss.as_slice()),
            "d2df0522128f09dd8e2c92b1e905c793d8f57a54c3da25861f10bf4ca613e384"
        );
    }

    #[test]
    fn only_the_recovery_key_opens_a_copy_in_its_own_context() {
        for scheme in [WrappingScheme::HpkeX25519, WrappingScheme::MlKem768X25519] {
            let secret = RecoverySecret::generate(scheme).unwrap();
            let key = secret.wrapping_key();
            assert!(valid_key(&key));
            let to = WrappingKeyRef {
                recipient_id: 2,
                version: EntityVersion(3),
            };
            let context = guard_copy_context(&CLUSTER, PositiveU32(2), &to);
            let copy = seal_copy(&key, &context, &[9; 32]).unwrap();
            let copy = SealedCopy::decode(&copy.encoded()).unwrap();
            assert_eq!(secret.open(&context, &copy).unwrap().as_slice(), [9; 32]);
            let other = guard_copy_context(&CLUSTER, PositiveU32(3), &to);
            assert!(secret.open(&other, &copy).is_none());
            let stranger = RecoverySecret::generate(scheme).unwrap();
            assert!(stranger.open(&context, &copy).is_none());
            for change in [
                |c: &mut SealedCopy| c.encapsulation.0[0] ^= 1,
                |c: &mut SealedCopy| c.encapsulation.0.truncate(16),
                |c: &mut SealedCopy| c.nonce.0[0] ^= 1,
                |c: &mut SealedCopy| c.ciphertext.0[0] ^= 1,
            ] {
                let mut changed = copy.clone();
                change(&mut changed);
                assert!(secret.open(&context, &changed).is_none());
            }
            let mut wrong = key.clone();
            wrong.public_key.truncate(8);
            assert!(!valid_key(&wrong));
            assert!(seal_copy(&wrong, &context, &[9; 32]).is_none());
        }
    }

    #[test]
    fn the_schemes_have_public_keys_of_different_forms() {
        let classical = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
        let hybrid = RecoverySecret::generate(WrappingScheme::MlKem768X25519).unwrap();
        assert_eq!(classical.wrapping_key().public_key.len(), 32);
        let mut crossed = hybrid.wrapping_key();
        crossed.scheme = WrappingScheme::HpkeX25519;
        assert!(!valid_key(&crossed));
        assert_ne!(guard_commitment(&[1; 32]), guard_commitment(&[2; 32]));
    }

    #[test]
    fn a_copy_of_a_key_opens_only_under_the_recipient_reference_it_was_sealed_to() {
        for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
            let secret = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
            let to = recipient(&secret, 1, 3);
            let (key, custodian, leader, copy) = key_copy(suite, &to);
            assert_eq!(copy.unredacted.recipient, WrappingKeyRef::from(&to));
            let (c, l) = secret.open_key_copy(&to, &key, &copy).unwrap();
            assert_eq!(c.public(), custodian.public());
            assert_eq!(l.map(|l| l.public()), leader.map(|l| l.public()));
            for other in [recipient(&secret, 2, 3), recipient(&secret, 1, 4)] {
                assert!(secret.open_key_copy(&other, &key, &copy).is_none());
                let mut restated = copy.clone();
                restated.unredacted.recipient = (&other).into();
                assert!(secret.open_key_copy(&other, &key, &restated).is_none());
            }
            let stranger = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
            assert!(stranger.open_key_copy(&to, &key, &copy).is_none());
            let claimed = recipient(&stranger, 1, 3);
            assert!(stranger.open_key_copy(&claimed, &key, &copy).is_none());
            let mut elsewhere = key.clone();
            elsewhere.cluster[0] ^= 1;
            assert!(secret.open_key_copy(&to, &elsewhere, &copy).is_none());
            let mut later = key.clone();
            later.key.epoch.0 += 1;
            assert!(secret.open_key_copy(&to, &later, &copy).is_none());
        }
    }

    #[test]
    fn a_copy_of_a_guard_version_opens_only_under_the_recipient_reference_it_was_sealed_to() {
        let secret = RecoverySecret::generate(WrappingScheme::MlKem768X25519).unwrap();
        let to = recipient(&secret, 2, 1);
        let (guard, copy) = guard_copy(&to, &[9; 32]);
        let open = |to: &RecipientEntry, guard: &GuardKey, copy: &GuardKeyRecovery| {
            secret.open_guard_copy(to, &CLUSTER, guard, copy)
        };
        assert_eq!(open(&to, &guard, &copy).unwrap().as_slice(), [9; 32]);
        for other in [recipient(&secret, 3, 1), recipient(&secret, 2, 2)] {
            assert!(open(&other, &guard, &copy).is_none());
            let mut restated = copy.clone();
            restated.unredacted.recipient = (&other).into();
            assert!(open(&other, &guard, &restated).is_none());
        }
        let next = GuardKey {
            version: PositiveU32(3),
            ..guard.clone()
        };
        assert!(open(&to, &next, &copy).is_none());
        let committed = GuardKey {
            commitment: Some(guard_commitment(&[8; 32])),
            ..guard.clone()
        };
        assert!(open(&to, &committed, &copy).is_none());
        assert!(
            secret
                .open_guard_copy(&to, &[8; 32], &guard, &copy)
                .is_none()
        );
        let stranger = RecoverySecret::generate(WrappingScheme::MlKem768X25519).unwrap();
        assert!(
            stranger
                .open_guard_copy(&recipient(&stranger, 2, 1), &CLUSTER, &guard, &copy)
                .is_none()
        );
    }

    #[test]
    fn an_old_recovery_key_rewraps_a_key_for_the_current_recipient() {
        for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
            let old = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
            let new = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
            let from = recipient(&old, 1, 1);
            let (key, custodian, leader, copy) = key_copy(suite, &from);
            for to in [recipient(&new, 1, 2), recipient(&new, 3, 1)] {
                assert!(rewrap_key_copy(&new, &from, &to, &key, &copy).is_none());
                assert!(rewrap_key_copy(&old, &to, &to, &key, &copy).is_none());
                let rewrapped = rewrap_key_copy(&old, &from, &to, &key, &copy).unwrap();
                assert_eq!(rewrapped.unredacted.recipient, WrappingKeyRef::from(&to));
                assert_eq!(rewrapped.unredacted.key_id, key.key.id);
                assert_eq!(rewrapped.unredacted.material, copy.unredacted.material);
                assert!(old.open_key_copy(&from, &key, &rewrapped).is_none());
                assert!(new.open_key_copy(&from, &key, &rewrapped).is_none());
                let (c, l) = new.open_key_copy(&to, &key, &rewrapped).unwrap();
                assert_eq!(c.material(), custodian.material());
                assert_eq!(
                    l.map(|l| l.material()),
                    leader.as_ref().map(|l| l.material())
                );
            }
        }
    }

    #[test]
    fn an_old_recovery_key_rewraps_a_guard_version_for_the_current_recipient() {
        let old = RecoverySecret::generate(WrappingScheme::MlKem768X25519).unwrap();
        let new = RecoverySecret::generate(WrappingScheme::MlKem768X25519).unwrap();
        let from = recipient(&old, 2, 1);
        let (guard, copy) = guard_copy(&from, &[9; 32]);
        for to in [recipient(&new, 2, 2), recipient(&new, 4, 1)] {
            let rewrap =
                |secret, from| rewrap_guard_copy(secret, from, &to, &CLUSTER, &guard, &copy);
            assert!(rewrap(&new, &from).is_none());
            assert!(rewrap(&old, &to).is_none());
            let rewrapped = rewrap(&old, &from).unwrap();
            assert_eq!(rewrapped.unredacted.recipient, WrappingKeyRef::from(&to));
            assert_eq!(rewrapped.unredacted.guard_key_id, guard.id);
            let open = |secret: &RecoverySecret, recipient| {
                secret.open_guard_copy(recipient, &CLUSTER, &guard, &rewrapped)
            };
            assert!(open(&old, &from).is_none());
            assert_eq!(open(&new, &to).unwrap().as_slice(), [9; 32]);
        }
    }

    #[test]
    fn a_holder_seals_only_the_share_that_its_key_or_its_pair_states() {
        let secret = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
        let to = recipient(&secret, 1, 1);
        let (key, _, _, _) = key_copy(CustodySuite::Standard, &to);
        let other = Share::generate(CustodySuite::Standard).unwrap();
        assert!(recovery_copy(&to, &key, &other, None).is_none());

        let (key, custodian, leader, copy) = key_copy(CustodySuite::Tdh2a, &to);
        let leader = leader.unwrap();
        let pair = leader
            .initial_record(&custodian, &key, Holder::Entitlement(5), [3; 32])
            .unwrap();
        let LogicalCustodialKeyRecovery {
            material: Material::Threshold(sealed),
            ..
        } = copy.try_into().unwrap()
        else {
            panic!()
        };
        let sealed = sealed.wrapped_leader_share;
        assert!(recovery_copy(&to, &key, &custodian, None).is_none());
        assert!(recovery_copy(&to, &key, &leader, Some((&pair, sealed.clone()))).is_none());
        let mut foreign = pair.clone();
        foreign.key_id += 1;
        assert!(recovery_copy(&to, &key, &custodian, Some((&foreign, sealed.clone()))).is_none());
        let mut moved = pair.clone();
        moved.leader_point = custodian.public();
        assert!(recovery_copy(&to, &key, &custodian, Some((&moved, sealed.clone()))).is_none());
        let again = recovery_copy(&to, &key, &custodian, Some((&pair, sealed))).unwrap();
        assert!(secret.open_key_copy(&to, &key, &again).is_some());
    }
}

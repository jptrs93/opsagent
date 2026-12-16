//! Machine and root copies of the two SMKs. A holder can add a scope
//! recovery envelope using only the active root's public key.
use super::*;
use datamodel::partitions::{redacted as private, unredacted as public};
use datamodel::protocols::{MasterVersion, PreparedRoot};
use hpke::{
    Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::ChaCha20Poly1305, kdf::HkdfSha256,
    kem::X25519HkdfSha256 as X25519,
};
use ring::signature::KeyPair;

/// Genesis commits the public record before its digest is available
/// as the tenant context for the two recovery slots.
pub struct UnwrappedRoot {
    pub root: RootKey,
    secret: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for UnwrappedRoot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnwrappedRoot")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl UnwrappedRoot {
    pub fn wrap(self, master: &Master, cluster: Cluster) -> Option<PreparedRoot> {
        let slots = master.slots(cluster, true, self.root.id, &*self.secret)?;
        Some(PreparedRoot {
            root: self.root,
            slots,
            custody: vec![],
        })
    }
}

pub fn administrator(root: &RootKey, code: &Credential) -> Option<ring::signature::Ed25519KeyPair> {
    let (secret, _) = Master::root_keys(root, code)?;
    Some(administrative_key(&secret))
}

type Cluster = [u8; 32];
const INFO: &[u8] = b"OpenDeploy/custodial-recovery/v1";
const PURPOSES: [KeyPurpose; 2] = [KeyPurpose::PrimaryMaster, KeyPurpose::Keeper];

fn asymmetric(root: &WrapKey, aad: &[u8], share: &Share) -> Option<AsymmetricWrap> {
    if root.scheme != RecoveryScheme::HpkeX25519 {
        return None;
    }
    let pk = <X25519 as Kem>::PublicKey::from_bytes(&root.public_key.0).ok()?;
    let secret = Credential::generate().ok()?;
    let (enc, wrapped) = hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, X25519>(
        &OpModeS::Base,
        &pk,
        INFO,
        &secret.0,
        aad,
    )
    .ok()?;
    let (ciphertext, nonce) = seal(
        XChaCha20Poly1305::new_from_slice(&secret.0).ok()?,
        aad,
        &share.material(),
    )?;
    let mut encapsulation = enc.to_bytes().to_vec();
    encapsulation.extend(wrapped);
    Some(AsymmetricWrap {
        encapsulation: NonEmptyBytes(encapsulation),
        nonce,
        ciphertext,
    })
}
fn decrypt(
    sk: &<X25519 as Kem>::PrivateKey,
    suite: CustodySuite,
    aad: &[u8],
    wrap: &AsymmetricWrap,
) -> Option<Share> {
    let (enc, wrapped) = wrap.encapsulation.0.split_at_checked(32)?;
    let enc = <X25519 as Kem>::EncappedKey::from_bytes(enc).ok()?;
    let secret = Zeroizing::new(
        hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, X25519>(
            &OpModeR::Base,
            sk,
            &enc,
            INFO,
            wrapped,
            aad,
        )
        .ok()?,
    );
    let plain = Zeroizing::new(open(
        XChaCha20Poly1305::new_from_slice(&secret).ok()?,
        aad,
        &wrap.nonce.0,
        &wrap.ciphertext.0,
    )?);
    Share::restore(suite, &plain)
}

fn slot_context(
    cluster: Cluster,
    root: bool,
    id: u64,
    purpose: KeyPurpose,
    version: PositiveU32,
) -> Vec<u8> {
    [
        b"OpenDeploy/slot/v1".as_slice(),
        &cluster,
        &[root as u8],
        &id.to_be_bytes(),
        &(purpose as u32).to_be_bytes(),
        &version.0.to_be_bytes(),
    ]
    .concat()
}
fn slot_cipher(secret: &[u8], aad: &[u8]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new((&*derive(secret, aad)).into())
}
fn scope_context(
    ctx: &CustodyKeyContext,
    root: u64,
    points: Option<([u8; 32], [u8; 32])>,
    role: &[u8],
) -> Vec<u8> {
    let mut aad = [INFO, &ctx.encoded(), &root.to_be_bytes(), role].concat();
    if let Some((c, p)) = points {
        aad.extend(c);
        aad.extend(p);
    }
    aad
}

impl Master {
    fn slots(
        &self,
        cluster: Cluster,
        root: bool,
        id: u64,
        secret: &[u8],
    ) -> Option<Vec<SecretKeyslot>> {
        PURPOSES
            .into_iter()
            .map(|purpose| {
                let key = match purpose {
                    KeyPurpose::PrimaryMaster => &self.key,
                    KeyPurpose::Keeper => &self.keeper,
                };
                slot(
                    cluster,
                    root,
                    id,
                    secret,
                    &MasterVersion {
                        purpose,
                        key_version: self.version,
                    },
                    &key.0,
                    &self.identity,
                )
            })
            .collect()
    }
    pub fn machine_slots(&self, cluster: Cluster, node: u64) -> Option<Vec<SecretKeyslot>> {
        self.slots(cluster, false, node, &self.machine.0)
    }
    fn unlock_slots(
        cluster: Cluster,
        suite: CustodySuite,
        root: bool,
        id: u64,
        secret: &[u8],
        slots: &[SecretKeyslot],
    ) -> Option<Self> {
        let read = |purpose| {
            let (slot, wrap) = slots
                .iter()
                .filter(|s| s.unredacted.purpose == purpose)
                .filter_map(|s| match (&s.unredacted.recipient, &s.redacted.recipient) {
                    (
                        public::SecretKeyslotRecipient::Machine(m),
                        private::SecretKeyslotRecipient::Machine(data),
                    ) if !root && m.node_id == id => Some((s, &data.wrap)),
                    (
                        public::SecretKeyslotRecipient::Recovery(r),
                        private::SecretKeyslotRecipient::Recovery(private::Recovery {
                            wrap: RecoveryWrap::SymmetricWrap(w),
                        }),
                    ) if root && r.root_key_id == id => Some((s, w)),
                    _ => None,
                })
                .max_by_key(|(s, _)| s.unredacted.key_version)?;
            let aad = slot_context(cluster, root, id, purpose, slot.unredacted.key_version);
            let key = Credential(open(
                slot_cipher(secret, &aad),
                &aad,
                &wrap.nonce.0,
                &wrap.ciphertext.0,
            )?);
            (key.0.len()
                == if purpose == KeyPurpose::PrimaryMaster {
                    64
                } else {
                    32
                })
            .then_some((slot.unredacted.key_version, key))
        };
        let (version, mut key) = read(KeyPurpose::PrimaryMaster)?;
        let identity = Credential(key.0[32..].to_vec());
        key.0[32..].fill(0);
        key.0.truncate(32);
        let (keeper_version, keeper) = read(KeyPurpose::Keeper)?;
        if version != keeper_version {
            return None;
        }
        let machine = if root {
            Credential::generate().ok()?
        } else {
            Credential(secret.to_vec())
        };
        Some(Self {
            version,
            suite,
            key,
            keeper,
            machine,
            identity,
            local: Mutex::default(),
        })
    }
    pub fn from_machine(
        cluster: Cluster,
        suite: CustodySuite,
        node: u64,
        secret: &Credential,
        slots: &[SecretKeyslot],
    ) -> Option<Self> {
        Self::unlock_slots(cluster, suite, false, node, &secret.0, slots)
    }
    pub fn wrap(&self, cluster: Cluster, id: u64) -> Option<(PreparedRoot, Credential)> {
        let code = Self::generate_code()?;
        Some((self.wrap_with_code(cluster, id, &code)?, code))
    }

    pub fn generate_code() -> Option<Credential> {
        let raw = Credential::generate().ok()?;
        let encoded = Zeroizing::new(data_encoding::BASE32_NOPAD.encode(&raw.0));
        Some(Credential(
            encoded.as_bytes().chunks(5).collect::<Vec<_>>().join(&b'-'),
        ))
    }

    pub fn wrap_with_code(
        &self,
        cluster: Cluster,
        id: u64,
        code: &Credential,
    ) -> Option<PreparedRoot> {
        Self::derive_root(id, code)?.wrap(self, cluster)
    }

    pub fn derive_root(id: u64, code: &Credential) -> Option<UnwrappedRoot> {
        let mut salt = vec![0; 16];
        getrandom::fill(&mut salt).ok()?;
        let secret = root_secret(&code.0, &salt)?;
        let (_, pk) = X25519::derive_keypair(&*derive(&*secret, INFO));
        let root = RootKey {
            signing_public_key: administrative_key(&secret)
                .public_key()
                .as_ref()
                .try_into()
                .unwrap(),
            id,
            kdf_salt: NonEmptyBytes(salt),
            recovery_public_key: WrapKey {
                scheme: RecoveryScheme::HpkeX25519,
                public_key: NonEmptyBytes(pk.to_bytes().to_vec()),
            },
            smk_recovery: SmkRecovery::Symmetric,
            revoked_at: None,
        };
        Some(UnwrappedRoot { root, secret })
    }
    pub fn recovery(
        &self,
        root: &RootKey,
        key: &CustodyKeyContext,
        pair: Option<&CustodianPair>,
    ) -> Option<CustodialKeyRecovery> {
        let points = pair.map(|p| (p.custodian_point, p.primary_point));
        let wrap = |point, role: &[u8]| {
            asymmetric(
                &root.recovery_public_key,
                &scope_context(key, root.id, points, role),
                self.share(point)?.as_ref(),
            )
        };
        let material = match self.suite {
            CustodySuite::Standard => CustodialKeyRecoveryMaterial::Standard(Standard {
                wrapped_private_key: wrap(key.key.public_key()?, b"private")?,
            }),
            CustodySuite::Tdh2a => {
                let p = pair?;
                CustodialKeyRecoveryMaterial::Threshold(Threshold {
                    custodian_point: p.custodian_point,
                    primary_point: p.primary_point,
                    wrapped_custodian_share: wrap(p.custodian_point, b"custodian")?,
                    wrapped_primary_share: wrap(p.primary_point, b"primary")?,
                })
            }
        };
        Some(CustodialKeyRecovery::from(
            datamodel::entities::core::LogicalCustodialKeyRecovery {
                id: 0,
                key_id: key.key.id,
                root_key_id: root.id,
                material,
            },
        ))
    }
    pub fn verifies(root: &RootKey, code: &Credential) -> bool {
        Self::root_keys(root, code).is_some()
    }

    fn root_keys(
        root: &RootKey,
        code: &Credential,
    ) -> Option<(Zeroizing<[u8; 32]>, <X25519 as Kem>::PrivateKey)> {
        if root.revoked_at.is_some()
            || root.smk_recovery != SmkRecovery::Symmetric
            || root.recovery_public_key.scheme != RecoveryScheme::HpkeX25519
        {
            return None;
        }
        let secret = root_secret(&code.0, &root.kdf_salt.0)?;
        let (sk, pk) = X25519::derive_keypair(&*derive(&*secret, INFO));
        if pk.to_bytes().as_slice() != root.recovery_public_key.public_key.0
            || administrative_key(&secret).public_key().as_ref() != root.signing_public_key
        {
            return None;
        }
        Some((secret, sk))
    }

    pub fn restore(
        cluster: Cluster,
        suite: CustodySuite,
        copies: &PreparedRoot,
        code: &Credential,
        keys: &[CustodialKey],
        assignment: &CustodyAssignment,
    ) -> Option<(Self, Vec<CustodianPair>)> {
        let root = &copies.root;
        let (secret, sk) = Self::root_keys(root, code)?;
        let master = Self::unlock_slots(cluster, suite, true, root.id, &*secret, &copies.slots)?;
        let mut pairs = vec![];
        let records: std::collections::BTreeMap<_, _> = copies
            .custody
            .iter()
            .map(|r| (r.unredacted.key_id, r))
            .collect();
        for key in keys.iter().filter(|k| k.public_key().is_some()) {
            if !assignment.covers(key.space_id) {
                return None;
            }
            let record = records.get(&key.id)?;
            if record.unredacted.root_key_id != root.id {
                return None;
            }
            let points = match &record.unredacted.material {
                public::CustodialKeyRecoveryMaterial::Standard(_) => None,
                public::CustodialKeyRecoveryMaterial::Threshold(t) => {
                    Some((t.custodian_point, t.primary_point))
                }
            };
            let ctx = CustodyKeyContext {
                cluster,
                suite,
                key: key.clone(),
            };
            let unwrap = |wrap, role: &[u8]| {
                decrypt(
                    &sk,
                    suite,
                    &scope_context(&ctx, root.id, points, role),
                    wrap,
                )
            };
            let (c, p) = match &record.redacted.material {
                private::CustodialKeyRecoveryMaterial::Standard(s) => {
                    (unwrap(&s.wrapped_private_key, b"private")?, None)
                }
                private::CustodialKeyRecoveryMaterial::Threshold(t) => {
                    let c = unwrap(&t.wrapped_custodian_share, b"custodian")?;
                    let p = unwrap(&t.wrapped_primary_share, b"primary")?;
                    if points != Some((c.public(), p.public())) {
                        return None;
                    }
                    (c, Some(p))
                }
            };
            if c.context(p.as_ref(), cluster, key.id, key.space_id, key.epoch.0)? != ctx {
                return None;
            }
            if let Some(p) = p {
                let (c, p) = c.refresh(p)?;
                pairs.push(p.initial_record(&c, &ctx, assignment.id)?);
                master.keep(c).ok()?;
                master.keep(p).ok()?;
            } else {
                master.keep(c).ok()?
            }
        }
        Some((master, pairs))
    }
}

/// The same participant runs on a remote worker or a colocated custodian.
/// It sees the recovery public key and the primary point, never the primary share.
pub fn accept_mint(
    offer: &MintOffer,
    root: &RootKey,
    node: u64,
    now: i64,
    signer: &ring::signature::Ed25519KeyPair,
) -> Option<(
    Share,
    CustodyKeyContext,
    datamodel::protocols::MintConfirmation,
)> {
    use sha2::{Digest, Sha256};
    let terms = &offer.terms;
    if root.id != terms.root_id
        || root.revoked_at.is_some()
        || terms.recovery_key_hash
            != <[u8; 32]>::from(Sha256::digest(root.recovery_public_key.encoded()))
    {
        return None;
    }
    let (holder, key, confirmation) = Share::mint(offer, terms.assignment_id)?;
    let points = terms.primary_point.map(|p| (holder.public(), p));
    let role: &[u8] = if points.is_some() {
        b"custodian"
    } else {
        b"private"
    };
    let recovery = asymmetric(
        &root.recovery_public_key,
        &scope_context(&key, terms.root_id, points, role),
        &holder,
    )?;
    let evidence = CustodianContribution {
        id: 0,
        offer: offer.clone(),
        custodian_point: holder.public(),
        proof: confirmation.custodian.proof,
        recovery_hash: Sha256::digest(recovery.encoded()).into(),
    };
    let mut write = datamodel::protocols::AuthoredWrite {
        author_kind: datamodel::block::AuthorKind::Node,
        author: node,
        author_time: now,
        session: None,
        mutations: vec![datamodel::operations::Mutation::Create(evidence.into()).into()],
        signature: None,
    };
    write.signature = Some(NonEmptyBytes(
        signer
            .sign(&write.node_digest(
                &terms.cluster,
                datamodel::operation_id::cluster::ACQUIRE_CUSTODY,
            ))
            .as_ref()
            .to_vec(),
    ));
    Some((
        holder,
        key,
        datamodel::protocols::MintConfirmation { write, recovery },
    ))
}

pub fn mint_recovery(
    offer: &MintOffer,
    root: &RootKey,
    key: &CustodyKeyContext,
    holder: AsymmetricWrap,
    pair: Option<&CustodianPair>,
    primary: Option<&Share>,
) -> Option<CustodialKeyRecovery> {
    let material = match pair {
        None => CustodialKeyRecoveryMaterial::Standard(Standard {
            wrapped_private_key: holder,
        }),
        Some(pair) => {
            let points = Some((pair.custodian_point, pair.primary_point));
            let aad = scope_context(key, offer.terms.root_id, points, b"primary");
            CustodialKeyRecoveryMaterial::Threshold(Threshold {
                custodian_point: pair.custodian_point,
                primary_point: pair.primary_point,
                wrapped_custodian_share: holder,
                wrapped_primary_share: asymmetric(&root.recovery_public_key, &aad, primary?)?,
            })
        }
    };
    Some(CustodialKeyRecovery::from(
        datamodel::entities::core::LogicalCustodialKeyRecovery {
            id: 0,
            key_id: key.key.id,
            root_key_id: offer.terms.root_id,
            material,
        },
    ))
}

pub(super) fn slot(
    cluster: Cluster,
    root: bool,
    id: u64,
    secret: &[u8],
    item: &MasterVersion,
    key: &[u8],
    identity: &Credential,
) -> Option<SecretKeyslot> {
    let MasterVersion {
        purpose,
        key_version: version,
    } = *item;
    let aad = slot_context(cluster, root, id, purpose, version);
    // Preserve the machine's independent identity across a self-hosted
    // disaster restore. Replica transfers send only the SMK itself.
    let mut payload = Zeroizing::new(key.to_vec());
    if purpose == KeyPurpose::PrimaryMaster {
        payload.extend(&identity.0);
    }
    let (ciphertext, nonce) = seal(slot_cipher(secret, &aad), &aad, &payload)?;
    let wrap = SymmetricWrap { nonce, ciphertext };
    let recipient = if root {
        SecretKeyslotRecipient::Recovery(Recovery {
            root_key_id: id,
            wrap: RecoveryWrap::SymmetricWrap(wrap),
        })
    } else {
        SecretKeyslotRecipient::Machine(Machine { node_id: id, wrap })
    };
    Some(SecretKeyslot::from(
        datamodel::entities::core::LogicalSecretKeyslot {
            id: 0,
            purpose,
            key_version: version,
            recipient,
        },
    ))
}

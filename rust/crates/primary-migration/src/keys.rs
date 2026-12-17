//! The keys of the new history. The Go primary made the master of the Rust
//! primary before the migration and sealed it under its own master key,
//! which the machine key of its data directory opens. The conversion founds
//! custody under that master, mints the key of each space and seals every
//! secret of the history again.
use crate::{Result, schema as old, source::Source};
use auth::vault::Master;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use datamodel::{
    entities::core::*,
    operations::Entity,
    protocols::{
        CustodialRelease, CustodyKeyContext, CustodySource, ReleaseContext, ReleasePurpose,
        Requester, ShareRole,
    },
};
use std::path::Path;
use zeroize::Zeroizing;

const MACHINE_SLOT: &[u8] = b"opendeploy-keyslot:machine";
const SEALED_MASTER: &[u8] = b"opendeploy-migration:master";
const ACME_CERTIFICATE: &str = "internal.acme.cert.";
/// The assignment of the leader, which holds the key of every space.
pub(crate) const ASSIGNMENT: u64 = 1;
const MACHINE_KEYSLOT: i64 = 1;

fn open(key: &[u8], nonce: &[u8], msg: &[u8], aad: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if nonce.len() != 24 {
        return None;
    }
    XChaCha20Poly1305::new_from_slice(key)
        .ok()?
        .decrypt(XNonce::from_slice(nonce), Payload { aad, msg })
        .ok()
        .map(Zeroizing::new)
}

fn bytes(value: &serde_json::Value, what: &str) -> Result<Vec<u8>> {
    value
        .as_str()
        .and_then(|v| STANDARD.decode(v).ok())
        .ok_or_else(|| format!("the founding record states no {what}").into())
}

pub struct Keys {
    master: Master,
    /// The master key of the Go primary, which opens each secret of the
    /// source.
    source: Zeroizing<Vec<u8>>,
    root: RootKey,
    recovery: Vec<SecretKeyslot>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keys([redacted])")
    }
}

/// A key the conversion minted: the records of its mint, in the order the
/// history holds them.
#[derive(Debug)]
pub(crate) struct Minted {
    pub(crate) pending: CustodialKey,
    pub(crate) context: CustodyKeyContext,
    pub(crate) contribution: CustodianContribution,
    pub(crate) signature: Option<NonEmptyBytes>,
    pub(crate) recovery: CustodialKeyRecovery,
}

impl Keys {
    /// Opens the keys of the store at `source` with the machine key of the
    /// data directory `data` of its Go primary. Both are read alone.
    pub fn open(source: &Path, data: &Path, root: RootKey) -> Result<Self> {
        let source = Source::open(source)?;
        let leader = source.primary_node()?;
        let machine = Zeroizing::new(
            std::fs::read(data.join("machine.key"))
                .map_err(|e| format!("reading the machine key of the Go primary: {e}"))?,
        );
        let (wrapped, nonce) = source
            .keyslot(MACHINE_KEYSLOT, leader)?
            .ok_or("the Go primary holds no keyslot of its machine key")?;
        let key = open(&machine, &nonce, &wrapped, MACHINE_SLOT).ok_or(
            "the secrets of the Go primary are locked: its machine key does not open its master key",
        )?;
        let record = source.founding_record()?.ok_or(
            "the Go primary has not prepared the migration: it holds no founding statement",
        )?;
        let record: serde_json::Value = serde_json::from_slice(&record)?;
        let sealed = &record["sealed_master"];
        let raw = open(
            &key,
            &bytes(&sealed["nonce"], "sealed master")?,
            &bytes(&sealed["ciphertext"], "sealed master")?,
            SEALED_MASTER,
        )
        .ok_or("the master key of the Go primary does not open the master it prepared")?;
        let raw: &[u8; 128] = raw
            .as_slice()
            .try_into()
            .map_err(|_| "the prepared master has another length than four keys")?;
        let master = Master::from_migration(CustodySuite::Standard, raw);
        if master.signing_public_key().0
            != bytes(&record["leader_signing_public_key"], "leader signing key")?
        {
            return Err("the prepared master is not the leader of the founding statement".into());
        }
        let mut recovery = vec![];
        for slot in record["recovery_slots"]
            .as_array()
            .ok_or("the founding record states no recovery slots")?
        {
            let purpose = match slot["purpose"].as_u64() {
                Some(1) => KeyPurpose::PrimaryMaster,
                Some(2) => KeyPurpose::Keeper,
                _ => return Err("the founding record states a slot of no purpose".into()),
            };
            recovery.push(SecretKeyslot::from(LogicalSecretKeyslot {
                id: recovery.len() as u64 + 1,
                purpose,
                key_version: PositiveU32(1),
                recipient: SecretKeyslotRecipient::Recovery(Recovery {
                    root_key_id: root.id,
                    wrap: RecoveryWrap::SymmetricWrap(SymmetricWrap {
                        nonce: NonEmptyBytes(bytes(&slot["nonce"], "slot")?),
                        ciphertext: NonEmptyBytes(bytes(&slot["ciphertext"], "slot")?),
                    }),
                }),
            }));
        }
        if recovery.len() != 2 {
            return Err("the founding record does not state two recovery slots".into());
        }
        Ok(Self {
            master,
            source: key,
            root,
            recovery,
        })
    }

    /// Makes the files the Rust primary keeps beside its log: the machine
    /// credential and the directory of the shares it holds.
    pub(crate) fn attach(&self, out: &Path) -> Result<()> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(out.join("master.key"))?;
        file.write_all(&self.master.local_file().0)?;
        file.sync_all()?;
        self.master.attach_store(&out.join("custody"))?;
        Ok(())
    }

    /// The identifier of the member the Rust primary is of its own cluster,
    /// which its master gives. The primary node states it in place of the
    /// identifier of the Go primary.
    pub(crate) fn member(&self) -> String {
        use ring::{digest, hmac, signature::KeyPair};
        const ED25519_SPKI: [u8; 12] = [
            0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
        ];
        let seed = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, &self.master.member_seed().0),
            b"opendeploy:primary-local-member:v1",
        );
        let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(seed.as_ref()).unwrap();
        let spki = [&ED25519_SPKI[..], pair.public_key().as_ref()].concat();
        digest::digest(&digest::SHA256, &spki)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// The root key and the slots that open the master with it.
    pub(crate) fn access(&self) -> Vec<Entity> {
        let mut entities: Vec<Entity> = vec![self.root.clone().into()];
        entities.extend(self.recovery.iter().cloned().map(Entity::from));
        entities
    }

    /// The slots that open the master with the machine credential.
    pub(crate) fn machine_slots(&self, tenant: [u8; 32], leader: u64) -> Result<Vec<Entity>> {
        let slots = self
            .master
            .machine_slots(tenant, leader)
            .ok_or("sealing the machine slots")?;
        Ok(slots
            .into_iter()
            .zip(self.recovery.len() as u64 + 1..)
            .map(|(mut slot, id)| {
                slot.unredacted.id = id;
                slot.into()
            })
            .collect())
    }

    /// Mints key `id` of a space, or of no space, as the leader offers and
    /// accepts it alone, and keeps the share.
    pub(crate) fn mint(
        &self,
        tenant: [u8; 32],
        leader: u64,
        id: u64,
        space: Option<u64>,
        at: i64,
    ) -> Result<Minted> {
        let pending = CustodialKey {
            id,
            space_id: space.map(SpaceNumber),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Pending(Pending {}),
        };
        let context = CustodyKeyContext {
            cluster: tenant,
            suite: self.master.suite,
            key: pending.clone(),
        };
        let signer = self.master.signer();
        let (_, mut offer) = custody::mint_offer(context, &self.root, leader, 1, ASSIGNMENT)
            .ok_or("offering a key")?;
        offer.signature = Some(NonEmptyBytes(
            signer.sign(&offer.terms.digest()).as_ref().to_vec(),
        ));
        let (share, context, confirmation) =
            auth::vault::accept_mint(&offer, &self.root, leader, at, &signer)
                .ok_or("accepting a key")?;
        self.master.keep(share)?;
        let mut contribution = confirmation
            .write
            .mint_contribution(&confirmation.recovery)
            .ok_or("the contribution of a key")?;
        contribution.id = id;
        let mut recovery = auth::vault::mint_recovery(
            &offer,
            &self.root,
            &context,
            confirmation.recovery,
            None,
            None,
        )
        .ok_or("the recovery copy of a key")?;
        recovery.unredacted.id = id;
        Ok(Minted {
            pending,
            context,
            contribution,
            signature: confirmation.write.signature,
            recovery,
        })
    }

    /// Whether a secret is sealed to the key of its space, or of no space.
    pub(crate) fn custodial(secret: &old::Secret) -> bool {
        secret.space_id != 0
            || secret
                .fs
                .as_ref()
                .is_some_and(|fs| fs.key.starts_with(ACME_CERTIFICATE))
    }

    /// The value of a secret of the source.
    pub(crate) fn value(&self, id: u64, sealed: &old::SealedSecret) -> Result<Zeroizing<Vec<u8>>> {
        open(
            &self.source,
            &sealed.nonce,
            &sealed.ciphertext,
            format!("opendeploy-secret:s{id}").as_bytes(),
        )
        .ok_or_else(|| format!("the master key of the Go primary does not open secret {id}").into())
    }

    /// Seals a value again: to the key of its space, or under the master.
    pub(crate) fn seal(
        &self,
        id: u64,
        key: Option<&CustodyKeyContext>,
        value: &[u8],
    ) -> Result<SecretSealed> {
        let sealed = match key {
            Some(_) if value.is_empty() => {
                return Err(format!(
                    "secret {id} holds an empty value, which the key of a space does not seal"
                )
                .into());
            }
            Some(key) => custody::encrypt(key.clone(), [0; 32], value)
                .and_then(|parts| self.master.protect(id, &parts)),
            None => self.master.seal(id, value),
        };
        sealed.ok_or_else(|| format!("sealing secret {id}").into())
    }

    /// Opens a secret of the new history as the Rust primary and the holder
    /// of the share open it.
    pub(crate) fn reveal(
        &self,
        leader: u64,
        reference: SecretRef,
        key: Option<&CustodyKeyContext>,
        sealed: &SecretSealed,
    ) -> Option<Zeroizing<Vec<u8>>> {
        let id = reference.secret_id;
        let SecretSealed::CustodialSealed(c) = sealed else {
            return self.master.unseal(id, sealed).map(Zeroizing::new);
        };
        let key = key?;
        let parts = self.master.unwrap_key(id, key.clone(), c)?;
        let recipient = custody::Recipient::new()?;
        let context = ReleaseContext {
            cluster: key.cluster,
            requester: Requester::Node,
            requester_id: leader,
            reference,
            content_hash: custody::content_hash(c.key_id, &c.encrypted_value.0, c.wrap_hash),
            expires_at: i64::MAX,
            observed_core_head: [0; 32],
            purpose: ReleasePurpose::RuntimeInput,
            custodial: true,
            issued_at: 0,
        };
        let share = self.master.share(key.key.public_key()?)?;
        let custodian = share.contribute(
            ShareRole::Custodian,
            CustodySource::CustodyAssignmentId(ASSIGNMENT),
            &recipient.request(context.clone()),
            &parts,
        )?;
        recipient
            .decrypt(
                context,
                CustodialRelease {
                    parts,
                    primary: None,
                    custodian,
                },
            )
            .map(Zeroizing::new)
    }
}

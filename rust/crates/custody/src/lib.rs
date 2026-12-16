//! Unsigned inner custody suites shared by the writer, keeper, holders
//! and recipient. Standard custody decrypts at a holder. Threshold custody
//! combines two proved partials at the recipient.
mod join;
pub use join::{accepts, confirm_mint, join_offer, mint_offer, transfer_request};
mod proof;
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use curve25519_dalek::{
    RistrettoPoint as Point, Scalar, ristretto::CompressedRistretto, traits::IsIdentity,
};
use datamodel::entities::core::CustodySuite::{self, Standard, Tdh2a};
use datamodel::{
    Record,
    entities::core::{CustodialKey, NonEmptyBytes, PositiveU64, SpaceNumber},
    protocols::*,
};
use hkdf::Hkdf;
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroizing;

type Hash = [u8; 32];
const SUITE: &[u8] = b"OpenDeploy/custody/ristretto255-xchacha20poly1305/v3";
fn hash(domain: &[u8], parts: &[&[u8]]) -> Hash {
    let mut h = Sha256::new();
    h.update(SUITE);
    for part in std::iter::once(domain).chain(parts.iter().copied()) {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part);
    }
    h.finalize().into()
}
fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes)
}
fn fresh() -> Option<Zeroizing<Scalar>> {
    let wide = Zeroizing::new(random()?);
    let s = Scalar::from_bytes_mod_order_wide(&wide);
    (s != Scalar::ZERO).then(|| Zeroizing::new(s))
}
fn public(s: &Scalar) -> Hash {
    Point::mul_base(s).compress().to_bytes()
}
fn point(p: Hash) -> Option<Point> {
    let p = CompressedRistretto(p).decompress()?;
    (!p.is_identity()).then_some(p)
}
fn derive<const N: usize>(material: &[u8], context: &Hash) -> Zeroizing<[u8; N]> {
    let mut result = Zeroizing::new([0; N]);
    Hkdf::<Sha256>::new(Some(SUITE), material)
        .expand(context, &mut *result)
        .unwrap();
    result
}
fn shared(p: Point, context: &Hash) -> Option<Zeroizing<Hash>> {
    if p.is_identity() {
        return None;
    }
    Some(derive(p.compress().as_bytes(), context))
}
fn seal(key: &Hash, aad: &Hash, msg: &[u8]) -> Option<Vec<u8>> {
    let nonce = random::<24>()?;
    let mut out = nonce.to_vec();
    out.extend(
        XChaCha20Poly1305::new(key.into())
            .encrypt((&nonce).into(), Payload { msg, aad })
            .ok()?,
    );
    Some(out)
}
fn open(key: &Hash, aad: &Hash, bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (nonce, msg) = bytes.split_at_checked(24)?;
    XChaCha20Poly1305::new(key.into())
        .decrypt(nonce.into(), Payload { msg, aad })
        .ok()
        .map(Zeroizing::new)
}

fn encode(point: Point) -> Hash {
    point.compress().to_bytes()
}

/// The private key of a Standard custodian or one TDH2a share.
pub struct Share {
    suite: CustodySuite,
    secret: Zeroizing<proof::Vector>,
}
pub struct Recipient {
    scalar: Zeroizing<Scalar>,
    pub destination: ReleaseRecipient,
}
impl std::fmt::Debug for Share {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Share([redacted])")
    }
}
impl std::fmt::Debug for Recipient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Recipient([redacted])")
    }
}
impl Share {
    pub fn generate(suite: CustodySuite) -> Option<Self> {
        Some(Self {
            suite,
            secret: proof::sample(suite)?,
        })
    }
    pub fn public(&self) -> Hash {
        encode(proof::verification(&self.secret, self.suite))
    }
    pub fn context(
        &self,
        primary: Option<&Share>,
        cluster: Hash,
        id: u64,
        space_id: Option<SpaceNumber>,
        epoch: u64,
    ) -> Option<CustodyKeyContext> {
        let mut u = point(self.public())?;
        match (self.suite, primary) {
            (Tdh2a, Some(p)) if p.suite == Tdh2a => u += point(p.public())?,
            (Standard, None) => {}
            _ => return None,
        }
        if u.is_identity() {
            return None;
        }
        Some(CustodyKeyContext {
            cluster,
            suite: self.suite,
            key: CustodialKey {
                id,
                space_id,
                epoch: PositiveU64(epoch),
                state: datamodel::entities::core::CustodialKeyState::Established(
                    datamodel::entities::core::Established {
                        public_key: encode(u),
                    },
                ),
            },
        })
    }

    pub fn contribute(
        &self,
        role: ShareRole,
        source: CustodySource,
        request: &ReleaseRequest,
        parts: &CustodialWriteParts,
    ) -> Option<EncryptedContribution> {
        if (self.suite == Standard) != matches!(source, CustodySource::CustodyAssignmentId(_))
            || self.suite != parts.custody.suite
            || !bound(request, parts)
        {
            return None;
        }
        let v = proof::checked(parts)?;
        let verification = self.public();
        let request_hash = request_digest(request);
        let r = fresh()?;
        let ephemeral = public(&r);
        let aad = contribution_context(&request_hash, &source, role, &ephemeral, &verification);
        let encryption = shared(*r * point(request.recipient.public_key)?, &aad)?;
        let answer = if self.suite == Standard {
            if role != ShareRole::Custodian || verification != parts.custody.key.public_key()? {
                return None;
            }
            open_value(parts, proof::dot(&self.secret, &v))?
        } else {
            proof::partial(self, &v, &aad)?
        };
        Some(EncryptedContribution {
            request_hash,
            source,
            role,
            ephemeral,
            verification,
            ciphertext: seal(&encryption, &aad, &answer)?,
            signature: None,
        })
    }
}

fn source_bytes(source: CustodySource) -> [u8; 9] {
    let (tag, id) = match source {
        CustodySource::CustodyAssignmentId(id) => (1, id),
        CustodySource::CustodianPairId(id) => (2, id),
    };
    let mut bytes = [tag; 9];
    bytes[1..].copy_from_slice(&id.to_be_bytes());
    bytes
}
fn contribution_context(
    request: &Hash,
    source: &CustodySource,
    role: ShareRole,
    ephemeral: &Hash,
    verification: &Hash,
) -> Hash {
    hash(
        b"contribution",
        &[
            request,
            &source_bytes(*source),
            &(role as u32).to_be_bytes(),
            ephemeral,
            verification,
        ],
    )
}
pub fn request_digest(request: &ReleaseRequest) -> Hash {
    hash(
        b"release",
        &[&request.context.encoded(), &request.recipient.encoded()],
    )
}
pub fn wrap_hash(parts: &CustodialWriteParts) -> Hash {
    Sha256::digest(parts.wrap.encoded()).into()
}
pub fn content_hash(key_id: u64, value: &[u8], wrap_hash: Hash) -> Hash {
    let [key, value, wrap] = datamodel::signing::part_hashes(key_id, value, wrap_hash);
    hash(b"content", &[&key, &value, &wrap])
}
pub fn contribution_digest(c: &EncryptedContribution) -> Hash {
    hash(
        b"contribution result",
        &[
            &contribution_context(
                &c.request_hash,
                &c.source,
                c.role,
                &c.ephemeral,
                &c.verification,
            ),
            &c.ciphertext,
        ],
    )
}
fn bound(request: &ReleaseRequest, parts: &CustodialWriteParts) -> bool {
    request.context.custodial
        && request.context.cluster == parts.custody.cluster
        && request.context.content_hash
            == content_hash(
                parts.custody.key.id,
                &parts.encrypted_value.0,
                wrap_hash(parts),
            )
}
fn wrap_context(key: &CustodyKeyContext, value: &[u8], w: &DataKeyWrap) -> Hash {
    hash(
        b"wrap",
        &[
            &key.encoded(),
            &Sha256::digest(value),
            &w.point,
            w.second.as_ref().map_or(&[][..], |p| p.as_slice()),
            &w.origin,
        ],
    )
}
pub fn encrypt(
    key: CustodyKeyContext,
    origin: Hash,
    plaintext: &[u8],
) -> Option<CustodialWriteParts> {
    if plaintext.is_empty() {
        return None;
    }
    let dek = Zeroizing::new(random()?);
    let value = seal(&dek, &hash(b"value", &[&key.encoded(), &origin]), plaintext)?;
    let wrap = proof::wrap(&key, &value, origin, &dek)?;
    Some(CustodialWriteParts {
        custody: key,
        encrypted_value: NonEmptyBytes(value),
        wrap,
    })
}
pub fn valid(parts: &CustodialWriteParts) -> bool {
    proof::checked(parts).is_some()
}

fn open_value(parts: &CustodialWriteParts, w: Point) -> Option<Zeroizing<Vec<u8>>> {
    let aad = wrap_context(&parts.custody, &parts.encrypted_value.0, &parts.wrap);
    let key = shared(w, &aad)?;
    let dek = open(&key, &aad, &parts.wrap.ciphertext)?;
    open(
        dek.as_slice().try_into().ok()?,
        &hash(b"value", &[&parts.custody.encoded(), &parts.wrap.origin]),
        &parts.encrypted_value.0,
    )
}

impl Recipient {
    pub fn new() -> Option<Self> {
        let scalar = fresh()?;
        let destination = ReleaseRecipient {
            public_key: public(&scalar),
            request_id: random()?,
        };
        Some(Self {
            scalar,
            destination,
        })
    }
    pub fn request(&self, context: ReleaseContext) -> ReleaseRequest {
        ReleaseRequest {
            context,
            recipient: self.destination.clone(),
            signature: None,
        }
    }
    fn answer(
        &self,
        c: &EncryptedContribution,
        digest: &Hash,
        role: ShareRole,
    ) -> Option<(Hash, Zeroizing<Vec<u8>>)> {
        if c.role != role || &c.request_hash != digest {
            return None;
        }
        let aad = contribution_context(digest, &c.source, role, &c.ephemeral, &c.verification);
        let key = shared(*self.scalar * point(c.ephemeral)?, &aad)?;
        Some((aad, open(&key, &aad, &c.ciphertext)?))
    }
    /// A workload node holding the matching customer material can compute
    /// its own partial directly. No reverse call to itself is necessary.
    pub fn open_input(
        &self,
        context: ReleaseContext,
        input: LocalInput,
        holder: &Share,
    ) -> Option<Vec<u8>> {
        let LocalInput {
            parts,
            primary,
            source,
        } = input;
        let request = self.request(context);
        if holder.suite != parts.custody.suite || !bound(&request, &parts) {
            return None;
        }
        let v = proof::checked(&parts)?;
        let w = proof::dot(&holder.secret, &v);
        let mut value = if holder.suite == Standard {
            if primary.is_some()
                || !matches!(source, CustodySource::CustodyAssignmentId(_))
                || holder.public() != parts.custody.key.public_key()?
            {
                return None;
            }
            open_value(&parts, w)?
        } else {
            let primary = primary?;
            if primary.source != source {
                return None;
            }
            self.combine(
                &parts,
                &v,
                &request_digest(&request),
                &primary,
                holder.public(),
                w,
            )?
        };
        Some(std::mem::take(&mut value))
    }

    fn combine(
        &self,
        parts: &CustodialWriteParts,
        v: &proof::Bases,
        digest: &Hash,
        primary: &EncryptedContribution,
        holder: Hash,
        partial: Point,
    ) -> Option<Zeroizing<Vec<u8>>> {
        let b = point(primary.verification)?;
        if encode(point(holder)? + b) != parts.custody.key.public_key()?
            || !matches!(primary.source, CustodySource::CustodianPairId(_))
        {
            return None;
        }
        let (aad, answer) = self.answer(primary, digest, ShareRole::Primary)?;
        let other = proof::check_partial(v, b, &aad, &answer)?;
        open_value(parts, partial + other)
    }
    pub fn decrypt(&self, context: ReleaseContext, result: CustodialRelease) -> Option<Vec<u8>> {
        let request = self.request(context);
        let CustodialRelease {
            parts,
            primary,
            custodian,
        } = result;
        if !bound(&request, &parts) {
            return None;
        }
        let v = proof::checked(&parts)?;
        let digest = request_digest(&request);
        let (aad, answer) = self.answer(&custodian, &digest, ShareRole::Custodian)?;
        let suite = parts.custody.suite;
        let mut value = if suite == Standard {
            if primary.is_some()
                || !matches!(custodian.source, CustodySource::CustodyAssignmentId(_))
                || custodian.verification != parts.custody.key.public_key()?
            {
                return None;
            }
            answer
        } else {
            let primary = primary?;
            if primary.source != custodian.source {
                return None;
            }
            let wa = proof::check_partial(&v, point(custodian.verification)?, &aad, &answer)?;
            self.combine(&parts, &v, &digest, &primary, custodian.verification, wa)?
        };
        Some(std::mem::take(&mut value))
    }
}

pub fn primary_hash(sealed: &[u8]) -> Hash {
    hash(b"primary", &[sealed])
}

#[cfg(test)]
mod tests;

/// The request digest binds the tenant, both members, item and fresh recipient.
pub fn encrypt_primary(
    recipient: &ReleaseRecipient,
    digest: &[u8; 32],
    bytes: &[u8],
) -> Option<PrimaryMaterialTransfer> {
    let r = fresh()?;
    let key = shared(*r * point(recipient.public_key)?, digest)?;
    Some(PrimaryMaterialTransfer {
        request_hash: *digest,
        ephemeral: public(&r),
        ciphertext: NonEmptyBytes(seal(&key, digest, bytes)?),
        signature: None,
    })
}

impl Recipient {
    pub fn open_primary(&self, transfer: &PrimaryMaterialTransfer) -> Option<Zeroizing<Vec<u8>>> {
        let key = shared(
            *self.scalar * point(transfer.ephemeral)?,
            &transfer.request_hash,
        )?;
        open(&key, &transfer.request_hash, &transfer.ciphertext.0)
    }
}

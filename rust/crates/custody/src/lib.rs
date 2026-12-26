//! Unsigned inner custody suites shared by the writer, secret guard, holders
//! and recipient. Standard custody decrypts at a holder. Threshold custody
//! combines two proved partials at the recipient.
mod join;
pub use join::{
    accepts, confirm_mint, join_offer, mint_offer, minted, transfer_request, valid_pair,
};
mod envelope;
mod proof;
mod recovery;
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
    custody::Scope,
    entities::core::{CustodialKey, NonEmptyBytes, PositiveU64},
    protocols::*,
};
pub use envelope::{Receiver, seal_transfer};
use hkdf::Hkdf;
pub use recovery::{
    RecoverySecret, guard_commitment, guard_copy_context, recovery_copy, rewrap_guard_copy,
    rewrap_key_copy, scope_copy_context, seal_copy, seal_guard_copy, seal_share_copy, valid_key,
};
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroizing;

type Hash = [u8; 32];
const SUITE: &[u8] = b"OpenDeploy/custody/ristretto255-xchacha20poly1305/v4";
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
        leader: Option<&Share>,
        cluster: Hash,
        id: u64,
        scope: Scope,
        epoch: u64,
    ) -> Option<CustodyKeyContext> {
        let mut u = point(self.public())?;
        match (self.suite, leader) {
            (Tdh2a, Some(l)) if l.suite == Tdh2a => u += point(l.public())?,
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
                scope: scope.into(),
                epoch: PositiveU64(epoch),
                state: datamodel::entities::core::CustodialKeyState::Established(
                    datamodel::entities::core::Established {
                        public_key: encode(u),
                    },
                ),
            },
        })
    }

    /// A holder of the whole key opens a value itself: with the private key
    /// under Standard, and under TDH2a with the leader share beside its own.
    pub fn open(
        &self,
        leader: Option<&Share>,
        parts: &CustodialWriteParts,
    ) -> Option<Zeroizing<Vec<u8>>> {
        if self.suite != parts.custody.suite {
            return None;
        }
        let v = proof::checked(parts)?;
        let mut key = point(self.public())?;
        let mut partial = proof::dot(&self.secret, &v);
        match (self.suite, leader) {
            (Standard, None) => {}
            (Tdh2a, Some(l)) if l.suite == Tdh2a => {
                key += point(l.public())?;
                partial += proof::dot(&l.secret, &v);
            }
            _ => return None,
        }
        if encode(key) != parts.custody.key.public_key()? {
            return None;
        }
        open_value(parts, partial)
    }

    /// `sign` signs the digest of the contribution with the Ed25519 key of
    /// the principal `author`.
    pub fn contribute(
        &self,
        role: ShareRole,
        source: CustodySource,
        author: u32,
        request: &ReleaseRequest,
        parts: &CustodialWriteParts,
        sign: impl FnOnce(&Hash) -> [u8; 64],
    ) -> Option<ReleaseContribution> {
        if (self.suite == Tdh2a) != of_pair(&source)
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
        let mut contribution = ReleaseContribution {
            request_hash,
            source,
            role,
            ephemeral,
            verification,
            ciphertext: seal(&encryption, &aad, &answer)?,
            author,
            signature: [0; 64],
        };
        contribution.signature = sign(&contribution_digest(&contribution));
        Some(contribution)
    }
}

fn of_pair(source: &CustodySource) -> bool {
    matches!(source.holder, CustodySourceHolder::CustodianPairId(_))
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
            &source.encoded(),
            &(role as u32).to_be_bytes(),
            ephemeral,
            verification,
        ],
    )
}
pub fn request_digest(request: &ReleaseRequest) -> Hash {
    request.digest()
}
pub fn wrap_hash(parts: &CustodialWriteParts) -> Hash {
    Sha256::digest(parts.wrap.encoded()).into()
}
pub fn content_hash(key_id: u64, value: &[u8], wrap_hash: Hash) -> Hash {
    let [key, value, wrap] = datamodel::signing::part_hashes(key_id, value, wrap_hash);
    hash(b"content", &[&key, &value, &wrap])
}
pub fn contribution_digest(c: &ReleaseContribution) -> Hash {
    hash(
        b"contribution signature",
        &[
            &c.request_hash,
            &c.source.encoded(),
            &(c.role as u32).to_be_bytes(),
            &c.author.to_be_bytes(),
            &c.ephemeral,
            &c.verification,
            &c.ciphertext,
        ],
    )
}
/// What a party that cannot open a contribution checks of it: the request,
/// the source and the role that it answers, and through `signed` the
/// signature over its digest under the key of the author that the source
/// and the role call for, for the key that the release is under.
pub fn valid_contribution(
    c: &ReleaseContribution,
    request: &ReleaseRequest,
    key: &CustodyKeyContext,
    source: CustodySource,
    role: ShareRole,
    signed: impl FnOnce(&CustodyKeyContext, &ReleaseContribution, &Hash) -> bool,
) -> bool {
    c.request_hash == request_digest(request)
        && c.source == source
        && c.role == role
        && signed(key, c, &contribution_digest(c))
}
fn bound(request: &ReleaseRequest, parts: &CustodialWriteParts) -> bool {
    // Custodians check the pinned version against their own history.
    // The requester need not know the ciphertext before requesting it.
    request.context.cluster == parts.custody.cluster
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
        };
        Some(Self {
            scalar,
            destination,
        })
    }
    /// Build the digest input. Sign it before sending the request to the leader.
    pub fn request(&self, context: ReleaseContext) -> ReleaseRequest {
        ReleaseRequest {
            context,
            recipient: self.destination.clone(),
            signature: [0; 64],
        }
    }
    fn answer(
        &self,
        c: &ReleaseContribution,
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
    /// `signed` checks the signature of the leader's contribution as in
    /// `decrypt`.
    pub fn open_input(
        &self,
        context: ReleaseContext,
        input: LocalInput,
        holder: &Share,
        signed: impl Fn(&CustodyKeyContext, &ReleaseContribution, &Hash) -> bool,
    ) -> Option<Vec<u8>> {
        let LocalInput {
            parts,
            leader,
            source,
        } = input;
        let request = self.request(context);
        if holder.suite != parts.custody.suite
            || !bound(&request, &parts)
            || leader
                .as_ref()
                .is_some_and(|l| !signed(&parts.custody, l, &contribution_digest(l)))
        {
            return None;
        }
        let v = proof::checked(&parts)?;
        let w = proof::dot(&holder.secret, &v);
        let mut value = if holder.suite == Standard {
            if leader.is_some()
                || of_pair(&source)
                || holder.public() != parts.custody.key.public_key()?
            {
                return None;
            }
            open_value(&parts, w)?
        } else {
            let leader = leader?;
            if leader.source != source {
                return None;
            }
            self.combine(
                &parts,
                &v,
                &request_digest(&request),
                &leader,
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
        leader: &ReleaseContribution,
        holder: Hash,
        partial: Point,
    ) -> Option<Zeroizing<Vec<u8>>> {
        let b = point(leader.verification)?;
        if encode(point(holder)? + b) != parts.custody.key.public_key()? || !of_pair(&leader.source)
        {
            return None;
        }
        let (aad, answer) = self.answer(leader, digest, ShareRole::Leader)?;
        let other = proof::check_partial(v, b, &aad, &answer)?;
        open_value(parts, partial + other)
    }
    /// `signed` checks the signature of a contribution over its digest:
    /// it verifies under the Ed25519 key of the author, and the author is
    /// the principal that the source and the role call for, for the key
    /// that the release is under.
    pub fn decrypt(
        &self,
        context: ReleaseContext,
        result: CustodialRelease,
        signed: impl Fn(&CustodyKeyContext, &ReleaseContribution, &Hash) -> bool,
    ) -> Option<Vec<u8>> {
        let request = self.request(context);
        let CustodialRelease {
            parts,
            leader,
            custodian,
        } = result;
        if !bound(&request, &parts)
            || std::iter::once(&custodian)
                .chain(&leader)
                .any(|c| !signed(&parts.custody, c, &contribution_digest(c)))
        {
            return None;
        }
        let v = proof::checked(&parts)?;
        let digest = request_digest(&request);
        let (aad, answer) = self.answer(&custodian, &digest, ShareRole::Custodian)?;
        let suite = parts.custody.suite;
        let mut value = if suite == Standard {
            if leader.is_some()
                || of_pair(&custodian.source)
                || custodian.verification != parts.custody.key.public_key()?
            {
                return None;
            }
            answer
        } else {
            let leader = leader?;
            if leader.source != custodian.source {
                return None;
            }
            let wa = proof::check_partial(&v, point(custodian.verification)?, &aad, &answer)?;
            self.combine(&parts, &v, &digest, &leader, custodian.verification, wa)?
        };
        Some(std::mem::take(&mut value))
    }
}

#[cfg(test)]
mod tests;

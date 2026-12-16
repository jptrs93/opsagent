//! Custody establishment. A donor encrypts the transfer for the new
//! holder. The primary keeps the joining holder's offset from the donor.
use super::*;
use datamodel::entities::core::{CustodianPair, MintOffer, MintTerms};

fn binding(key: &CustodyKeyContext, node: u64, join: &AcquireRequest) -> Hash {
    hash(
        b"join",
        &[&key.encoded(), &node.to_be_bytes(), &join.encoded()],
    )
}

fn proof_context(
    key: &CustodyKeyContext,
    assignment: u64,
    primary: Hash,
    holder: Hash,
    role: ShareRole,
) -> Hash {
    hash(
        b"share proof",
        &[
            &key.encoded(),
            &assignment.to_be_bytes(),
            &primary,
            &holder,
            &(role as u32).to_be_bytes(),
        ],
    )
}

fn offset(
    join: &AcquireRequest,
    key: &CustodyKeyContext,
    node: u64,
) -> Option<Zeroizing<proof::Vector>> {
    Some(proof::offset(
        join.offset_seed.as_ref()?,
        &binding(key, node, join),
    ))
}

impl Share {
    pub fn material(&self) -> Zeroizing<Vec<u8>> {
        let mut out = Zeroizing::new(Vec::with_capacity(64));
        out.extend_from_slice(self.secret[0].as_bytes());
        if self.suite == Tdh2a {
            out.extend_from_slice(self.secret[1].as_bytes());
        }
        out
    }

    pub fn restore(suite: CustodySuite, bytes: &[u8]) -> Option<Self> {
        let (x, y) = bytes.split_at_checked(32)?;
        let secret = Zeroizing::new([
            proof::scalar(x.try_into().ok()?)?,
            match suite {
                Standard if y.is_empty() => Scalar::ZERO,
                Standard => return None,
                Tdh2a => proof::scalar(y.try_into().ok()?)?,
            },
        ]);
        let share = Self { suite, secret };
        point(share.public())?;
        Some(share)
    }

    /// Re-share recovered coordinates before installing either side.
    /// Only the new points are published. The public scope key is unchanged.
    pub fn refresh(mut self, mut primary: Share) -> Option<(Share, Share)> {
        if self.suite != Tdh2a || primary.suite != Tdh2a {
            return None;
        }
        let offset = proof::sample(Tdh2a)?;
        for i in 0..2 {
            self.secret[i] -= offset[i];
            primary.secret[i] += offset[i];
        }
        Some((self, primary))
    }

    pub fn initial_record(
        &self,
        holder: &Share,
        key: &CustodyKeyContext,
        assignment: u64,
    ) -> Option<CustodianPair> {
        let p = self.public();
        let h = holder.public();
        if key.suite != Tdh2a || encode(point(p)? + point(h)?) != key.key.public_key()? {
            return None;
        }
        let context = |r| proof_context(key, assignment, p, h, r);
        Some(CustodianPair {
            id: 0,
            key_id: key.key.id,
            assignment_id: assignment,
            primary_point: p,
            custodian_point: h,
            primary_proof: proof::possession(self, context(ShareRole::Primary))?.proof,
            custodian_proof: proof::possession(holder, context(ShareRole::Custodian))?.proof,
        })
    }

    pub fn transfer(&self, request: &TransferRequest) -> Option<CustodyTransfer> {
        if self.suite != request.custody.suite {
            return None;
        }
        let mut transfer = Self {
            secret: self.secret.clone(),
            suite: self.suite,
        };
        let mask = match self.suite {
            Standard => None,
            Tdh2a => {
                let mask = Self::generate(Tdh2a)?;
                for i in 0..2 {
                    transfer.secret[i] -= mask.secret[i];
                }
                Some(mask.material().to_vec())
            }
        };
        let r = fresh()?;
        let ephemeral = public(&r);
        let id = &request.join_id;
        let encryption = shared(*r * point(request.recipient.public_key)?, id)?;
        let ciphertext = seal(&encryption, id, &transfer.material())?;
        Some(CustodyTransfer {
            ephemeral,
            ciphertext,
            mask,
        })
    }

    pub fn mint(
        offer: &MintOffer,
        assignment: u64,
    ) -> Option<(Self, CustodyKeyContext, JoinConfirmation)> {
        let share = Self::generate(offer.terms.suite)?;
        let key = established(offer, share.public())?;
        let context = match offer.terms.primary_point {
            Some(p) => proof_context(&key, assignment, p, share.public(), ShareRole::Custodian),
            None => offer.terms.attempt,
        };
        let custodian = proof::possession(&share, context)?;
        Some((
            share,
            key,
            JoinConfirmation {
                join_id: offer.terms.attempt,
                custodian,
            },
        ))
    }
}

pub fn transfer_request(
    key: CustodyKeyContext,
    node: u64,
    join: &AcquireRequest,
    source: CustodySource,
) -> TransferRequest {
    TransferRequest {
        join_id: binding(&key, node, join),
        custody: key,
        node,
        source,
        assignment_id: join.assignment_id,
        recipient: join.recipient.clone(),
    }
}

pub fn join_offer(
    primary: Option<&Share>,
    key: CustodyKeyContext,
    node: u64,
    join: &AcquireRequest,
    mut transfer: CustodyTransfer,
) -> Option<(Option<Share>, JoinOffer)> {
    if key.key.id != join.key_id || join.offset_seed.is_some() != (key.suite == Tdh2a) {
        return None;
    }
    let join_id = binding(&key, node, join);
    let (matched, primary) = match (key.suite, primary, transfer.mask.as_mut()) {
        (Standard, None, None) => (None, None),
        (Tdh2a, Some(old), Some(bytes)) => {
            let mut share = Share::restore(Tdh2a, bytes)?;
            bytes.fill(0);
            let u = offset(join, &key, node)?;
            for i in 0..2 {
                share.secret[i] += old.secret[i] + u[i];
            }
            let p = share.public();
            let h = encode(point(key.key.public_key()?)? - point(p)?);
            let witness = proof::possession(
                &share,
                proof_context(&key, join.assignment_id, p, h, ShareRole::Primary),
            )?;
            (Some(share), Some(witness))
        }
        _ => return None,
    };
    Some((
        matched,
        JoinOffer {
            custody: key,
            node,
            join_id,
            primary,
            ephemeral: transfer.ephemeral,
            ciphertext: transfer.ciphertext,
        },
    ))
}

pub fn mint_offer(
    custody: CustodyKeyContext,
    root: &datamodel::entities::core::RootKey,
    leader: u64,
    leadership_epoch: u64,
    assignment_id: u64,
) -> Option<(Option<Share>, MintOffer)> {
    let primary = match custody.suite {
        Standard => None,
        Tdh2a => Some(Share::generate(Tdh2a)?),
    };
    let offer = MintOffer {
        signature: None,
        terms: MintTerms {
            cluster: custody.cluster,
            suite: custody.suite,
            leader,
            leadership_epoch,
            assignment_id,
            key_id: custody.key.id,
            space_id: custody.key.space_id,
            key_epoch: custody.key.epoch,
            root_id: root.id,
            recovery_key_hash: Sha256::digest(root.recovery_public_key.encoded()).into(),
            primary_point: primary.as_ref().map(Share::public),
            attempt: random()?,
        },
    };
    Some((primary, offer))
}

fn established(offer: &MintOffer, holder: Hash) -> Option<CustodyKeyContext> {
    use datamodel::entities::core::{CustodialKeyState, Established};
    let t = &offer.terms;
    let mut key = CustodyKeyContext {
        cluster: t.cluster,
        suite: t.suite,
        key: CustodialKey {
            id: t.key_id,
            space_id: t.space_id,
            epoch: t.key_epoch,
            state: CustodialKeyState::Established(Established { public_key: holder }),
        },
    };
    if (key.suite == Tdh2a) != offer.terms.primary_point.is_some() {
        return None;
    }
    let mut u = point(holder)?;
    if let Some(p) = offer.terms.primary_point {
        u += point(p)?;
    }
    if u.is_identity() {
        return None;
    }
    key.key.state = CustodialKeyState::Established(Established {
        public_key: encode(u),
    });
    Some(key)
}

pub fn confirm_mint(
    offer: &MintOffer,
    primary: Option<&Share>,
    assignment: u64,
    proof: &JoinConfirmation,
) -> Option<(CustodyKeyContext, Option<CustodianPair>)> {
    if proof.join_id != offer.terms.attempt
        || primary.map(Share::public) != offer.terms.primary_point
    {
        return None;
    }
    let h = proof.custodian.point;
    let key = established(offer, h)?;
    let pair = if let Some(primary) = primary {
        let p = primary.public();
        let context = |r| proof_context(&key, assignment, p, h, r);
        proof::check_possession(Tdh2a, &proof.custodian, context(ShareRole::Custodian))?;
        Some(CustodianPair {
            id: 0,
            key_id: key.key.id,
            assignment_id: assignment,
            primary_point: p,
            custodian_point: h,
            primary_proof: proof::possession(primary, context(ShareRole::Primary))?.proof,
            custodian_proof: proof.custodian.proof.clone(),
        })
    } else {
        proof::check_possession(Standard, &proof.custodian, offer.terms.attempt)?;
        None
    };
    Some((key, pair))
}

pub fn accepts(offer: &JoinOffer, assignment: u64, confirmation: &JoinConfirmation) -> bool {
    let Some(public) = offer.custody.key.public_key() else {
        return false;
    };
    if offer.join_id != confirmation.join_id {
        return false;
    }
    let key = &offer.custody;
    let holder = &confirmation.custodian;
    let context = match (&offer.primary, key.suite) {
        (None, Standard) if holder.point == public => offer.join_id,
        (Some(p), Tdh2a) => {
            let (Some(b), Some(a)) = (point(p.point), point(holder.point)) else {
                return false;
            };
            if encode(a + b) != public {
                return false;
            }
            proof_context(key, assignment, p.point, holder.point, ShareRole::Custodian)
        }
        _ => return false,
    };
    proof::check_possession(key.suite, holder, context).is_some()
}

impl Recipient {
    pub fn join(
        &self,
        assignment_id: u64,
        key_id: u64,
        suite: CustodySuite,
    ) -> Option<AcquireRequest> {
        Some(AcquireRequest {
            assignment_id,
            key_id,
            recipient: self.destination.clone(),
            offset_seed: match suite {
                Standard => None,
                Tdh2a => Some(random()?),
            },
        })
    }
    pub fn accept(
        &self,
        node: u64,
        join: &AcquireRequest,
        offer: &JoinOffer,
    ) -> Option<(Share, JoinConfirmation)> {
        let key = &offer.custody;
        let id = offer.join_id;
        if offer.node != node
            || key.key.id != join.key_id
            || self.destination != join.recipient
            || binding(key, node, join) != id
        {
            return None;
        }
        let encryption = shared(*self.scalar * point(offer.ephemeral)?, &id)?;
        let bytes = open(&encryption, &id, &offer.ciphertext)?;
        let mut share = Share::restore(key.suite, &bytes)?;
        let context = match (&offer.primary, key.suite) {
            (None, Standard) if share.public() == key.key.public_key()? => id,
            (Some(primary), Tdh2a) => {
                let u = offset(join, key, node)?;
                for i in 0..2 {
                    share.secret[i] -= u[i];
                }
                let h = share.public();
                let context = |r| proof_context(key, join.assignment_id, primary.point, h, r);
                let p = proof::check_possession(Tdh2a, primary, context(ShareRole::Primary))?;
                if encode(p + point(h)?) != key.key.public_key()? {
                    return None;
                }
                context(ShareRole::Custodian)
            }
            _ => return None,
        };
        let custodian = proof::possession(&share, context)?;
        Some((
            share,
            JoinConfirmation {
                join_id: id,
                custodian,
            },
        ))
    }
}

impl Share {
    pub fn seal_local(&self, machine: &[u8; 32], key: &CustodyKeyContext) -> Option<Vec<u8>> {
        seal(
            machine,
            &hash(b"local custody", &[&key.encoded()]),
            &self.material(),
        )
    }
    pub fn open_local(machine: &[u8; 32], key: &CustodyKeyContext, bytes: &[u8]) -> Option<Self> {
        let data = open(machine, &hash(b"local custody", &[&key.encoded()]), bytes)?;
        Self::restore(key.suite, &data)
    }
}

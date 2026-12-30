//! Custody establishment. A donor encrypts the transfer for the new
//! holder. The leader keeps the joining holder's offset from the donor.
use super::*;
use datamodel::{
    control::{EntityVersion, RecipientEntry},
    custody::Holder,
    entities::core::{CustodianPair, MintOffer, MintTerms},
};

fn binding(key: &CustodyKeyContext, principal: u32, join: &AcquireRequest) -> Hash {
    hash(
        b"join",
        &[&key.encoded(), &principal.to_be_bytes(), &join.encoded()],
    )
}

fn named(join: &AcquireRequest) -> Option<(u32, u64)> {
    join.scope_share().map(|s| (s.entitlement_id, s.key_id))
}

fn proof_context(
    control_head: Hash,
    key: &CustodyKeyContext,
    of: Holder,
    leader: Hash,
    holder: Hash,
    role: ShareRole,
) -> Hash {
    let id;
    let of: &[u8] = match of {
        Holder::Entitlement(entitlement) => {
            id = entitlement.to_be_bytes();
            &id
        }
        Holder::LeaderAndStandbys => b"leader and standbys",
    };
    hash(
        b"share proof",
        &[
            &control_head,
            &key.encoded(),
            of,
            &leader,
            &holder,
            &(role as u32).to_be_bytes(),
        ],
    )
}

fn offset(
    join: &AcquireRequest,
    key: &CustodyKeyContext,
    principal: u32,
) -> Option<Zeroizing<proof::Vector>> {
    Some(proof::offset(
        join.offset_seed.as_ref()?,
        &binding(key, principal, join),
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
    pub fn refresh(mut self, mut leader: Share) -> Option<(Share, Share)> {
        if self.suite != Tdh2a || leader.suite != Tdh2a {
            return None;
        }
        let offset = proof::sample(Tdh2a)?;
        for i in 0..2 {
            self.secret[i] -= offset[i];
            leader.secret[i] += offset[i];
        }
        Some((self, leader))
    }

    /// The whole key of a pair that the root recovered. As a donor it needs
    /// no leader share beside it.
    pub fn combine(mut self, leader: &Share) -> Option<Share> {
        if self.suite != Tdh2a || leader.suite != Tdh2a {
            return None;
        }
        for i in 0..2 {
            self.secret[i] += leader.secret[i];
        }
        Some(self)
    }

    pub fn initial_record(
        &self,
        holder: &Share,
        key: &CustodyKeyContext,
        of: Holder,
        control_head: Hash,
    ) -> Option<CustodianPair> {
        let l = self.public();
        let h = holder.public();
        if key.suite != Tdh2a || encode(point(l)? + point(h)?) != key.key.public_key()? {
            return None;
        }
        let context = |r| proof_context(control_head, key, of, l, h, r);
        Some(CustodianPair {
            id: 0,
            key_id: key.key.id,
            holder: of.into(),
            leader_point: l,
            custodian_point: h,
            leader_proof: proof::possession(self, context(ShareRole::Leader))?.proof,
            custodian_proof: proof::possession(holder, context(ShareRole::Custodian))?.proof,
        })
    }

    /// The transfer of a donor that has not named itself or signed yet.
    /// Check the request before giving a share.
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
        let digest = request.request.digest(&request.custody.cluster);
        Some(CustodyTransfer {
            transfer: seal_transfer(&request.request.recipient, &digest, &transfer.material())?,
            mask,
        })
    }

    pub fn mint(
        offer: &MintOffer,
        control_head: Hash,
    ) -> Option<(Self, CustodyKeyContext, JoinConfirmation)> {
        let share = Self::generate(offer.terms.suite)?;
        let key = established(offer, share.public())?;
        let context = match offer.terms.leader_point {
            Some(l) => proof_context(
                control_head,
                &key,
                offer.terms.holder(),
                l,
                share.public(),
                ShareRole::Custodian,
            ),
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
    principal: u32,
    join: &AcquireRequest,
    source: CustodySource,
) -> TransferRequest {
    TransferRequest {
        join_id: binding(&key, principal, join),
        custody: key,
        source,
        request: join.request.clone(),
    }
}

/// Under TDH2a no leader share means that the donor sent the whole key.
pub fn join_offer(
    leader: Option<&Share>,
    key: CustodyKeyContext,
    principal: u32,
    join: &AcquireRequest,
    mut transfer: CustodyTransfer,
) -> Option<(Option<Share>, JoinOffer)> {
    let (entitlement, id) = named(join)?;
    if key.key.id != id
        || join.offset_seed.is_some() != (key.suite == Tdh2a)
        || transfer.transfer.request_hash != join.request.digest(&key.cluster)
    {
        return None;
    }
    let join_id = binding(&key, principal, join);
    let (matched, leader) = match (key.suite, leader, transfer.mask.as_mut()) {
        (Standard, None, None) => (None, None),
        (Tdh2a, old, Some(bytes)) => {
            let mut share = Share::restore(Tdh2a, bytes)?;
            bytes.fill(0);
            let u = offset(join, &key, principal)?;
            for i in 0..2 {
                share.secret[i] += u[i];
                if let Some(old) = old {
                    share.secret[i] += old.secret[i];
                }
            }
            let l = share.public();
            let h = encode(point(key.key.public_key()?)? - point(l)?);
            let witness = proof::possession(
                &share,
                proof_context(
                    join.request.control_head,
                    &key,
                    Holder::Entitlement(entitlement),
                    l,
                    h,
                    ShareRole::Leader,
                ),
            )?;
            (Some(share), Some(witness))
        }
        _ => return None,
    };
    Some((
        matched,
        JoinOffer {
            custody: key,
            principal_id: principal,
            join_id,
            leader,
            transfer: transfer.transfer,
        },
    ))
}

/// The offer has a signature of zeros until the leader signs the digest of
/// its terms.
pub fn mint_offer(
    custody: CustodyKeyContext,
    recipient: &RecipientEntry,
    leader: u32,
    leadership_epoch: EntityVersion,
    holder: Holder,
) -> Option<(Option<Share>, MintOffer)> {
    let share = match custody.suite {
        Standard => None,
        Tdh2a => Some(Share::generate(Tdh2a)?),
    };
    let offer = MintOffer {
        signature: [0; 64],
        terms: MintTerms {
            cluster: custody.cluster,
            suite: custody.suite,
            leader,
            leadership_epoch,
            holder: holder.into(),
            key_id: custody.key.id,
            scope: custody.key.scope().into(),
            key_epoch: custody.key.epoch,
            recovery_recipient: recipient.into(),
            recovery_key_hash: Sha256::digest(&recipient.value.wrapping_key.public_key).into(),
            leader_point: share.as_ref().map(Share::public),
            attempt: random()?,
        },
    };
    Some((share, offer))
}

fn established(offer: &MintOffer, holder: Hash) -> Option<CustodyKeyContext> {
    use datamodel::entities::core::{CustodialKeyState, Established};
    let t = &offer.terms;
    let mut key = CustodyKeyContext {
        cluster: t.cluster,
        suite: t.suite,
        key: CustodialKey {
            id: t.key_id,
            scope: t.scope().into(),
            epoch: t.key_epoch,
            state: CustodialKeyState::Established(Established { public_key: holder }),
        },
    };
    if (key.suite == Tdh2a) != offer.terms.leader_point.is_some() {
        return None;
    }
    let mut u = point(holder)?;
    if let Some(l) = offer.terms.leader_point {
        u += point(l)?;
    }
    if u.is_identity() {
        return None;
    }
    key.key.state = CustodialKeyState::Established(Established {
        public_key: encode(u),
    });
    Some(key)
}

/// The key that a mint establishes, from what is public of it: the offer
/// and the point and proof of its first holder. The proof shows possession
/// over the attempt under Standard, and under TDH2a over the context of the
/// custodian share of the first pair.
pub fn minted(
    offer: &MintOffer,
    proof: &JoinConfirmation,
    control_head: Hash,
) -> Option<CustodyKeyContext> {
    if proof.join_id != offer.terms.attempt {
        return None;
    }
    let h = proof.custodian.point;
    let key = established(offer, h)?;
    let context = match offer.terms.leader_point {
        Some(l) => proof_context(
            control_head,
            &key,
            offer.terms.holder(),
            l,
            h,
            ShareRole::Custodian,
        ),
        None => offer.terms.attempt,
    };
    proof::check_possession(key.suite, &proof.custodian, context)?;
    Some(key)
}

pub fn confirm_mint(
    offer: &MintOffer,
    leader: Option<&Share>,
    proof: &JoinConfirmation,
    control_head: Hash,
) -> Option<(CustodyKeyContext, Option<CustodianPair>)> {
    if leader.map(Share::public) != offer.terms.leader_point {
        return None;
    }
    let key = minted(offer, proof, control_head)?;
    let pair = match leader {
        Some(leader) => {
            let (l, h) = (leader.public(), proof.custodian.point);
            let of = offer.terms.holder();
            let context = proof_context(control_head, &key, of, l, h, ShareRole::Leader);
            Some(CustodianPair {
                id: 0,
                key_id: key.key.id,
                holder: of.into(),
                leader_point: l,
                custodian_point: h,
                leader_proof: proof::possession(leader, context)?.proof,
                custodian_proof: proof.custodian.proof.clone(),
            })
        }
        None => None,
    };
    Some((key, pair))
}

/// What anyone checks of a pair against the established key that it names:
/// the two points sum to the public key, and each proof shows possession
/// of the share behind its point for this cluster, suite, key and holder
/// under this control head.
pub fn valid_pair(key: &CustodyKeyContext, pair: &CustodianPair, control_head: Hash) -> bool {
    let (l, h) = (pair.leader_point, pair.custodian_point);
    let (Some(public), Some(a), Some(b)) = (key.key.public_key(), point(l), point(h)) else {
        return false;
    };
    let proved = |at, proof: &datamodel::entities::core::ShareProof, role| {
        let proof = ShareProof {
            point: at,
            proof: proof.clone(),
        };
        let context = proof_context(control_head, key, pair.holder(), l, h, role);
        proof::check_possession(Tdh2a, &proof, context).is_some()
    };
    key.suite == Tdh2a
        && pair.key_id == key.key.id
        && encode(a + b) == public
        && proved(l, &pair.leader_proof, ShareRole::Leader)
        && proved(h, &pair.custodian_proof, ShareRole::Custodian)
}

pub fn accepts(
    offer: &JoinOffer,
    entitlement: u32,
    confirmation: &JoinConfirmation,
    control_head: Hash,
) -> bool {
    let Some(public) = offer.custody.key.public_key() else {
        return false;
    };
    if offer.join_id != confirmation.join_id {
        return false;
    }
    let key = &offer.custody;
    let holder = &confirmation.custodian;
    let context = match (&offer.leader, key.suite) {
        (None, Standard) if holder.point == public => offer.join_id,
        (Some(l), Tdh2a) => {
            let (Some(b), Some(a)) = (point(l.point), point(holder.point)) else {
                return false;
            };
            if encode(a + b) != public {
                return false;
            }
            proof_context(
                control_head,
                key,
                Holder::Entitlement(entitlement),
                l.point,
                holder.point,
                ShareRole::Custodian,
            )
        }
        _ => return false,
    };
    proof::check_possession(key.suite, holder, context).is_some()
}

impl Receiver {
    /// The request of a principal for the share of its entitlement, under
    /// the control head that it holds. The principal signs its digest
    /// before sending it.
    pub fn join(
        &self,
        control_head: Hash,
        principal: u32,
        entitlement: u32,
        key_id: u64,
        suite: CustodySuite,
    ) -> Option<AcquireRequest> {
        Some(AcquireRequest {
            request: KeyRequest {
                control_head,
                principal_id: principal,
                material: KeyRequestMaterial::ScopeShare(ScopeShare {
                    entitlement_id: entitlement,
                    key_id,
                }),
                standby_assignment_id: None,
                recipient: self.destination.clone(),
                signature: [0; 64],
            },
            offset_seed: match suite {
                Standard => None,
                Tdh2a => Some(random()?),
            },
        })
    }
    pub fn accept(
        &self,
        principal: u32,
        join: &AcquireRequest,
        offer: &JoinOffer,
    ) -> Option<(Share, JoinConfirmation)> {
        let key = &offer.custody;
        let id = offer.join_id;
        let (entitlement, key_id) = named(join)?;
        if offer.principal_id != principal
            || join.request.principal_id != principal
            || key.key.id != key_id
            || self.destination != join.request.recipient
            || binding(key, principal, join) != id
            || offer.transfer.request_hash != join.request.digest(&key.cluster)
        {
            return None;
        }
        let bytes = self.open(&offer.transfer)?;
        let mut share = Share::restore(key.suite, &bytes)?;
        let context = match (&offer.leader, key.suite) {
            (None, Standard) if share.public() == key.key.public_key()? => id,
            (Some(leader), Tdh2a) => {
                let u = offset(join, key, principal)?;
                for i in 0..2 {
                    share.secret[i] -= u[i];
                }
                let h = share.public();
                let of = Holder::Entitlement(entitlement);
                let head = join.request.control_head;
                let context = |r| proof_context(head, key, of, leader.point, h, r);
                let l = proof::check_possession(Tdh2a, leader, context(ShareRole::Leader))?;
                if encode(l + point(h)?) != key.key.public_key()? {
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

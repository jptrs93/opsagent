/// The first holder's public evidence for a mint, in either suite.
/// Its event signature authenticates the holder. The possession proof
/// establishes control of the private material behind custodian_point.
/// The recovery ciphertext travels separately and is stored only once.
type CustodianContribution@R41 {
    id@1: u64 [key]
    offer@2: MintOffer
    /// Standard uses the scope public key. TDH2a uses the holder's point.
    custodian_point@3: [32]u8
    proof@4: CustodianPair.ShareProof
    /// SHA-256 of the canonical AsymmetricWrap supplied with confirmation.
    recovery_hash@5: [32]u8
    laws value {
        suite@1 {
            assert (offer.terms.suite == Tdh2a) == (offer.terms.primary_point is present)
            assert (offer.terms.suite == Tdh2a) == (proof.second_response is present)
        }
    }
    laws instance {
        immutable_evidence@2 on update {
            forbid true
        }
    }
    laws entity {
        one_mint@3 {
            unique (offer.terms.key_id)
        }
    }
    laws global {
        pending_epoch@4 on create {
            assert after.offer.terms.key_id->state is Pending
            assert after.offer.terms.key_id->epoch == after.offer.terms.key_epoch
            assert after.offer.terms.key_id->space_id == after.offer.terms.space_id
            assert after.offer.terms.root_id->revoked_at is absent
        }
        establishment@5 on create {
            prose "Accept the contribution and the immediately following primary establishment together in one core block. Verify possession against the offer. Standard establishes the custodian point as the public key. TDH2a establishes the sum of both points and records the matching proofs in the first pair. The holder's recovery wrap must match recovery_hash."
        }
        historical_evidence@6 {
            prose "Retain the contribution with its key. Check the leader, assignment and recovery root at the mint. A later change of leader, root or holder or retirement of a pair leaves the original evidence intact. It grants no current authority."
        }
    }
    laws access {
        mint@1 {
            prose "Only the member node named by the covering assignment may author this create through AcquireCustody. Verify the offer with the authorised leader's Node.signing_public_key and the event with the holder's Node.signing_public_key. Both checks apply when the leader is also the custodian."
        }
    }
}

/// Sign SHA-256 over the UTF-8 domain OpenDeploy/custody-mint/v1
/// followed by the canonical MintTerms in tag order. Resolve the
/// verification key from the leader authorised for this cluster and
/// leadership epoch. Absence is confined to development without signing.
type MintOffer {
    terms@1: type MintTerms {
        cluster@1: [32]u8
        leader@2: Node.id
        leadership_epoch@3: u64
        assignment_id@4: CustodyAssignment.id
        suite@5: CustodySuite
        key_id@6: CustodialKey.id
        space_id@7: ?Space.id
        key_epoch@8: PositiveU64
        root_id@9: RootKey.id
        /// SHA-256 of the active root's canonical recovery_public_key.
        recovery_key_hash@10: [32]u8
        primary_point@11: ?[32]u8
        /// Fresh random challenge for this single reservation.
        attempt@12: [32]u8
    }
    signature@2: ?NonEmptyBytes
}

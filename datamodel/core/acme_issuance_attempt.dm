// Proposed. Not built. From the discussion of 2026-11-30. The plan is
// docs/future-work/acme-issuance-attempts.md.
//
// One attempt to obtain a certificate for one hostname from an ACME CA. It
// replaces the ACME state the primary holds in memory today: the pending
// challenges and the hostname to certificate bindings. The primary opens no
// order and holds no ACME account.
//
// - The root has no tag while it is a proposal. It takes the next free root
//   tag of core when it is built.
// - The primary creates an attempt when a hostname needs a certificate or a
//   renewal. It names the initiator, the answering nodes and the method, and
//   none of them changes afterwards. A retry or a change of initiator is a
//   new attempt, so a late report from an old initiator names an attempt
//   that is already closed.
// - The answering nodes are the nodes that publish the hostname when the
//   attempt is created. The initiator is one of them.
// - The initiator opens the order, asks the CA to validate, generates the
//   certificate key, finalises the order and registers the certificate.
// - The ACME account key of a node is generated on the node and never leaves
//   it. No field refers to it. The key authorisation ends with the
//   thumbprint of the account, so a posted challenge names its account.
// - For a renewal the primary names the initiator of the last issued attempt
//   while that node still publishes the hostname, so the renewal is made
//   under the account that holds the certificate. A renewal takes the same
//   states as a first certificate.
// - The method is the one the routes of the hostname state. Every route of a
//   hostname states the same method, in every deployment, and a write that
//   would break this is refused. A route that states none takes the default.
//   A retry uses the same method. No attempt tries another.
// - The answer of both methods is derived from the key authorisation: the
//   body of the HTTP-01 response, or the self-signed certificate of the
//   TLS-ALPN-01 handshake.
// - The certificate and its key are one secret in space 0, with a version for
//   each certificate. Its name has the prefix internal., which is reserved
//   in space 0 for what the primary writes. No deployment can bind it and no
//   user can reveal it.
//   The primary gives it to a node that publishes the hostname and to
//   nothing else. It is found by the reference in the issued attempt and
//   never by a name.
// - Requested: written by the primary.
// - ChallengePosted: the initiator has opened the order and reported the
//   challenge.
// - ChallengeReady: written by the primary once every connected answering
//   node has an entry in ready_reports. The initiator asks the CA to validate
//   only in this state.
// - ready_reports: an answering node reports that it serves the answer, and
//   the primary adds an entry with the node and the time. An entry names an
//   answering node, a node has one entry, and an entry is added in
//   ChallengePosted alone. The mutation that adds an entry writes
//   ChallengeReady in the same commit when it completes the set.
// - Issued: the initiator has registered the certificate.
// - Failed: reported by the initiator, or written by the primary when the
//   initiator is lost, the attempt has run past its deadline, or the routes
//   of the hostname no longer state this method. The primary creates no
//   attempt for the hostname before retry_after.
// - Requested goes straight to Issued when the CA still holds a valid
//   authorisation for the account and sets no challenge.
// - attempt is 1 for a hostname with no failure since its last certificate
//   and one more after each failure. The delay before the next attempt and
//   the choice of the next initiator are functions of it.
// - Kept for a hostname: its last issued attempt, which is the binding of
//   the hostname to its certificate, and its last attempt. Older ones are
//   deleted. Every attempt of a hostname is deleted once no route claims it.
// - A node reads the attempts of a hostname from its projection, under acme
//   in materialised_projection_tree. It stores the projection and reads it
//   at agent start. What a node does for a hostname is a function of that
//   projection and of the certificate secrets it holds, and it starts
//   nothing of its own:
//       no attempt                            nothing
//       Requested, the node is the initiator  open the order, report the challenge
//       ChallengePosted or ChallengeReady     serve the answer
//       ChallengePosted, answering node       report that it serves the answer
//       ChallengeReady, initiator             validate, finalise, register
//       Issued                                stop serving the answer, serve the certificate
//                                             once the node holds its secret
//       Failed                                stop serving the answer
//   A node that finds itself the initiator of an open attempt it holds no
//   order for reports the attempt failed.
//
// Open:
// - One entity, or the fields the initiator reports as a record of their own
//   in the way of Instance and InstanceStatus. It matters once a write is
//   signed by its author: an answering node could then check that the
//   challenge came from the initiator and not from the primary.
// - Once a secret is encrypted to space keys: which spaces can open the
//   certificate of a hostname, and who wraps the key for a space that is
//   added later. The candidates are a key for each hostname wrapped to the
//   spaces the domain policies allow, and a wrap to the spaces that publish
//   the hostname. Whoever wraps has to hold the key already.
// - Which users see an attempt. It is under no space.
// - A Domain entity with an id. hostname would become a reference to it, and
//   attempt and retry_after would move there. It would also be the place for
//   the spaces of a hostname and for a key of its own.
// - TlsAlpn01 is not a case of the method enum of a route yet.

type AcmeIssuanceAttempt root {
    id@1: u64 [key]
    hostname@2: string [max_length = 253, min_length = 1, mutable = false]
    attempt@3: u32 [min = 1, mutable = false]
    method@4: Deployment.DeploymentSpec.NetworkingConfig.Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge [mutable = false]
    initiator@5: Node.id [mutable = false]
    answering_nodes@6: []Node.id [min_items = 1, mutable = false]
    state@7: enum AcmeIssuanceState {
        Requested@1
        ChallengePosted@2
        ChallengeReady@3
        Issued@4
        Failed@5
        transitions {
            start -> Requested
            Requested -> ChallengePosted | Issued | Failed
            ChallengePosted -> ChallengeReady | Failed
            ChallengeReady -> Issued | Failed
        }
    }
    challenge@8: ?type AcmeChallengeAnswer {
        token@1: string [min_length = 1]
        key_authorization@2: string [min_length = 1]
    }
    certificate@9: ?type AcmeIssuedCertificate {
        secret@1: SecretRef
        not_after@2: i64
        not_before@3: i64
    }
    failure@10: ?type AcmeIssuanceFailure {
        reason@1: string
        retry_after@2: i64
    }
    ready_reports@11: []type AcmeChallengeReadyReport {
        node@1: Node.id
        time@2: i64
    }
    laws {
        one_open_attempt where state in [Requested, ChallengePosted, ChallengeReady] {
            unique (hostname)
        }
        initiator_answers {
            assert answering_nodes.contains(initiator)
        }
        challenge_when_posted {
            assert state not in [ChallengePosted, ChallengeReady] || challenge is present
        }
        certificate_when_issued {
            assert state != Issued || certificate is present
            forbid state != Issued && certificate is present
        }
        failure_when_failed {
            assert state != Failed || failure is present
            forbid state != Failed && failure is present
        }
    }
}

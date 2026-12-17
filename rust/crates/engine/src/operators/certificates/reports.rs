//! Authored ACME writes. Each node may change only its part of an attempt.
use super::*;
use crate::{Entity, Error, Mutation, Operation, VaultEntry, submission::*};
use crate::{Rule, law};
use datamodel::block::{AuthorKind, MutationHeader};

impl WriteContext<'_> {
    pub(crate) fn attempt_report(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [
            Mutation::Update {
                entity: Entity::AcmeIssuanceAttempt(a),
                ..
            },
        ] = op.changes.as_slice()
        else {
            return Err(Error::Rule(
                if op.header.operation_id == ACME_ATTEMPT_FAILURE {
                    Rule::AcmeFailureShape
                } else {
                    Rule::AcmeReportShape
                },
            ));
        };
        let primary = op.header.operation_id == ACME_ATTEMPT_FAILURE;
        if primary && a.state != Failed {
            return Err(Error::Rule(Rule::AcmeFailureShape));
        }
        authorize(self, &op)?;
        let node = op.header.author;
        if op.header.author_kind != AuthorKind::Node {
            return Err(Error::Denied);
        }
        let row = self
            .latest::<AcmeIssuanceAttempt>(a.id)?
            .ok_or(Error::Denied)?;
        let mut expected = row.value.ok_or(Error::Denied)?;
        if primary {
            if node != self.engine.scheduler.as_ref().unwrap().primary {
                return Err(Error::Denied);
            }
        } else if self.current_publisher(&expected.hostname)? != Some((expected.method, node))
            || !expected.answering_nodes.contains(&node)
            || (node != expected.initiator
                && (expected.state, a.state) != (ChallengePosted, ChallengePosted))
        {
            return Err(Error::Denied);
        }
        match (expected.state, a.state) {
            (Requested, ChallengePosted) => expected.challenge.clone_from(&a.challenge),
            (ChallengePosted, ChallengePosted) => {
                let Some(report) = a.ready_reports.last() else {
                    return Err(Error::Rule(Rule::AcmeReportChangesMore));
                };
                if report.node != node || expected.ready_reports.iter().any(|r| r.node == node) {
                    return Err(Error::Rule(Rule::AcmeReportChangesMore));
                }
                expected.ready_reports.push(report.clone());
            }
            (Requested | ChallengePosted | ChallengeReady, Failed) => {
                let latest = row
                    .metadata
                    .acceptance
                    .time
                    .saturating_add(TIMEOUT + retry(expected.attempt));
                if !primary && a.failure.as_ref().is_some_and(|f| f.retry_after > latest) {
                    return Err(Error::Rule(Rule::AcmeReportRetryTooLate));
                }
                expected.failure.clone_from(&a.failure);
            }
            _ if primary => return Err(Error::Law(&law::ACME_ISSUANCE_STATE_TRANSITIONS)),
            _ => return Err(Error::Rule(Rule::AcmeReportChangesMore)),
        }
        expected.state = a.state;
        if expected != **a {
            return Err(Error::Rule(if primary {
                Rule::AcmeFailureChangesMore
            } else {
                Rule::AcmeReportChangesMore
            }));
        }
        let (name, id) = (a.hostname.clone(), a.id);
        let delta = self.prepare_changes(op.changes)?;
        let accepted = self.apply(op.header, op.signature, delta)?;
        self.attempt_changed(name, id)?;
        Ok(accepted)
    }
}

impl Engine {
    /// Verify the certificate, hostname, key and validity interval and seal
    /// the secret with application-held keys. Only ciphertext is staged.
    pub fn submit_certificate(
        &mut self,
        now: i64,
        caller: crate::Caller,
        op: Operation,
        verify_and_seal: impl FnOnce(u64, &Hostname, &AcmeIssuedCertificate) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        self.write(now, |w| {
            if op.header.operation_id != ACME_ATTEMPT_CERTIFICATE || !certificate_write(&op.changes)
            {
                return Err(Error::Rule(Rule::AcmeCertificateShape));
            }
            w.authorize(caller, &op)?;
            w.issue_certificate(op, verify_and_seal)
        })
    }
}

fn certificate_write(changes: &[Mutation]) -> bool {
    matches!(changes, [
        Mutation::Create(Entity::Secret(_)) | Mutation::Update {entity: Entity::Secret(_),..},
        Mutation::Update { entity: Entity::AcmeIssuanceAttempt(a), .. }
    ] if a.state == Issued && a.certificate.is_some())
}

impl WriteContext<'_> {
    fn issue_certificate(
        &mut self,
        mut op: Operation,
        verify_and_seal: impl FnOnce(u64, &Hostname, &AcmeIssuedCertificate) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        let [
            change,
            Mutation::Update {
                entity: Entity::AcmeIssuanceAttempt(a),
                ..
            },
        ] = op.changes.as_mut_slice()
        else {
            unreachable!()
        };
        let mut expected = self.view().require::<AcmeIssuanceAttempt>(a.id)?;
        if op.header.author_kind != AuthorKind::Node
            || op.header.author != expected.initiator
            || self.current_publisher(&expected.hostname)?
                != Some((expected.method, expected.initiator))
        {
            return Err(Error::Denied);
        }
        if !matches!(expected.state, Requested | ChallengeReady) {
            return Err(Error::Law(&law::ACME_ISSUANCE_STATE_TRANSITIONS));
        }
        expected.state = Issued;
        expected.certificate.clone_from(&a.certificate);
        if **a != expected {
            return Err(Error::Rule(Rule::AcmeCertificateChangesMore));
        }
        let key = FileName(format!("internal.acme.cert.{}", a.hostname.0));
        let existing = self.view().vault_entry(&(None, None, key.clone()));
        let (secret, reference, version) = match (change, existing) {
            (Mutation::Create(Entity::Secret(s)), None) if s.unredacted.id == 0 => {
                s.unredacted.id = self.next_id(SECRET);
                // The first mutation's placeholder in the authored request.
                (s, 1 << 52, 1)
            }
            (
                Mutation::Update {
                    entity: Entity::Secret(s),
                    version,
                },
                Some(VaultEntry::Secret(id)),
            ) if s.unredacted.id == id => (s, id, *version),
            _ => return Err(Error::Rule(Rule::AcmeCertificateChangesMore)),
        };
        let cert = a.certificate.as_mut().unwrap();
        if secret.redacted.sealed.is_some() || secret.redacted.value.is_some() {
            return Err(Error::Rule(Rule::AcmeCertificateShape));
        }
        if cert.certificate_chain.is_empty() {
            return Err(Error::Rule(Rule::AcmeCertificateInvalid));
        }
        if secret.unredacted.space_id.is_some()
            || secret.unredacted.key != key
            || secret.unredacted.directory_id.is_some()
            || cert.secret.secret_id != reference
            || cert.secret.version.0 != version
        {
            return Err(Error::Rule(Rule::AcmeCertificateChangesMore));
        }
        cert.secret.secret_id = secret.unredacted.id;
        secret.redacted.sealed = Some(verify_and_seal(secret.unredacted.id, &a.hostname, cert)?);
        let (name, id) = (a.hostname.clone(), a.id);
        let delta = self.prepare_changes(op.changes)?;
        let accepted = self.apply(op.header, op.signature, delta)?;
        self.attempt_changed(name, id)?;
        Ok(accepted)
    }
}

//! Authored ACME writes. Each node may change only its part of an attempt.
use super::*;
use crate::{Change, EntityView, Error, Operation, submission::*};
use crate::{Rule, law};
use datamodel::block::{AuthorKind, MutationHeader};
use datamodel::views::of;

impl WriteContext<'_> {
    pub(crate) fn attempt_report(
        &mut self,
        op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
    ) -> Result<Vec<MutationHeader>> {
        let [
            Change::Update {
                entity: EntityView::AcmeIssuanceAttempt(a),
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
        if primary && a.state() != Failed {
            return Err(Error::Rule(Rule::AcmeFailureShape));
        }
        authorize(self, &op)?;
        let node = op.header.author;
        if op.header.author_kind
            != if primary {
                AuthorKind::ControlPrincipal
            } else {
                AuthorKind::Node
            }
        {
            return Err(Error::Denied);
        }
        let row = self
            .latest::<AcmeIssuanceAttempt>(a.id())?
            .ok_or(Error::Denied)?;
        let mut expected = row.value.ok_or(Error::Denied)?;
        if primary {
            if node != u64::from(::control::leader(&self.verified().state).id) {
                return Err(Error::Denied);
            }
        } else if self.current_publisher(&expected.hostname)? != Some((expected.method, node))
            || !expected.answering_nodes.contains(&node)
            || (node != expected.initiator
                && (expected.state, a.state()) != (ChallengePosted, ChallengePosted))
        {
            return Err(Error::Denied);
        }
        match (expected.state, a.state()) {
            (Requested, ChallengePosted) => {
                expected.challenge = a.challenge().map(|c| c.to_owned_record()).transpose()?;
            }
            (ChallengePosted, ChallengePosted) => {
                let Some(report) = a.ready_reports().last() else {
                    return Err(Error::Rule(Rule::AcmeReportChangesMore));
                };
                if report.node() != node || expected.ready_reports.iter().any(|r| r.node == node) {
                    return Err(Error::Rule(Rule::AcmeReportChangesMore));
                }
                expected.ready_reports.push(report.to_owned_record()?);
            }
            (Requested | ChallengePosted | ChallengeReady, Failed) => {
                let latest = row
                    .metadata
                    .acceptance
                    .time
                    .saturating_add(TIMEOUT + retry(expected.attempt));
                if !primary && a.failure().is_some_and(|f| f.retry_after() > latest) {
                    return Err(Error::Rule(Rule::AcmeReportRetryTooLate));
                }
                expected.failure = a.failure().map(|f| f.to_owned_record()).transpose()?;
            }
            _ if primary => return Err(Error::Law(&law::ACME_ISSUANCE_STATE_TRANSITIONS)),
            _ => return Err(Error::Rule(Rule::AcmeReportChangesMore)),
        }
        expected.state = a.state();
        if of(&expected) != *a {
            return Err(Error::Rule(if primary {
                Rule::AcmeFailureChangesMore
            } else {
                Rule::AcmeReportChangesMore
            }));
        }
        let (name, id) = (expected.hostname, expected.id);
        let delta = self.prepare_changes(op.changes)?;
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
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
        verify_and_seal: impl FnOnce(u64, &Hostname, &AcmeIssuedCertificate) -> Result<CustodialSealed>,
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

fn certificate_write(changes: &[Change]) -> bool {
    matches!(changes, [
        Change::Create(EntityView::Secret(_)) | Change::Update {entity: EntityView::Secret(_),..},
        Change::Update { entity: EntityView::AcmeIssuanceAttempt(a), .. }
    ] if a.state() == Issued && a.certificate().is_some())
}

impl WriteContext<'_> {
    fn issue_certificate(
        &mut self,
        mut op: Operation,
        verify_and_seal: impl FnOnce(u64, &Hostname, &AcmeIssuedCertificate) -> Result<CustodialSealed>,
    ) -> Result<Vec<MutationHeader>> {
        let [
            change,
            Change::Update {
                entity: EntityView::AcmeIssuanceAttempt(a),
                ..
            },
        ] = op.changes.as_slice()
        else {
            unreachable!()
        };
        let mut expected = self.view().require::<AcmeIssuanceAttempt>(a.id())?;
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
        expected.certificate = a.certificate().map(|c| c.to_owned_record()).transpose()?;
        if of(&expected) != *a {
            return Err(Error::Rule(Rule::AcmeCertificateChangesMore));
        }
        let purpose = SystemSecretPurpose::IngressCertificate;
        let existing = self
            .view()
            .laws()
            .files
            .internal_secret(purpose, Some(expected.hostname.clone()));
        let (mut secret, reference, version) = match (change, existing) {
            (Change::Create(EntityView::Secret(s)), None) if s.unredacted().id() == 0 => {
                let mut s = s.to_owned_record()?;
                s.unredacted.id = self.next_id(SECRET);
                // The first mutation's placeholder in the authored request.
                (s, 1 << 52, 1)
            }
            (
                Change::Update {
                    entity: EntityView::Secret(s),
                    version,
                },
                Some(id),
            ) if s.unredacted().id() == id => (s.to_owned_record()?, id, *version),
            _ => return Err(Error::Rule(Rule::AcmeCertificateChangesMore)),
        };
        let cert = expected.certificate.as_mut().unwrap();
        if secret.redacted.sealed.is_some() {
            return Err(Error::Rule(Rule::AcmeCertificateShape));
        }
        if cert.certificate_chain.is_empty() {
            return Err(Error::Rule(Rule::AcmeCertificateInvalid));
        }
        if secret.unredacted.space_id.is_some()
            || secret.unredacted.purpose != Some(purpose)
            || secret.unredacted.ingress_hostname.as_ref() != Some(&expected.hostname)
            || cert.secret.secret_id != reference
            || cert.secret.version.0 != version
        {
            return Err(Error::Rule(Rule::AcmeCertificateChangesMore));
        }
        cert.secret.secret_id = secret.unredacted.id;
        secret.redacted.sealed = Some(verify_and_seal(
            secret.unredacted.id,
            &expected.hostname,
            cert,
        )?);
        let (name, id) = (expected.hostname.clone(), expected.id);
        let (secret, attempt) = (of(&secret), of(&expected));
        for (change, stated) in op.changes.iter_mut().zip([
            EntityView::Secret(secret),
            EntityView::AcmeIssuanceAttempt(attempt),
        ]) {
            let (Change::Create(v) | Change::Update { entity: v, .. }) = change else {
                unreachable!()
            };
            *v = stated;
        }
        let delta = self.prepare_changes(op.changes)?;
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        self.attempt_changed(name, id)?;
        Ok(accepted)
    }
}

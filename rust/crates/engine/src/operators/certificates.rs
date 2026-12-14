//! The primary schedules issuance and renewal. Issuers perform ACME I/O
//! externally and submit the resulting changes through the writer.
use crate::operations::system;
use crate::{Engine, EntityType, Result, WriteContext, series::*};
use AcmeIssuanceState::*;
use datamodel::entities::{core::*, reported::NodeObservedStatus};
use std::collections::{BTreeMap, BTreeSet};

mod reports;
pub(crate) mod routes;

const TIMEOUT: i64 = 5 * 60_000;
fn retry(attempt: PositiveU32) -> i64 {
    [1, 5, 30, 120, 360, 1440][(attempt.0.saturating_sub(1) as usize).min(5)] * 60_000
}

#[derive(Debug, Default)]
pub(crate) struct CertificateManager {
    unlocked: bool,
    pub(super) connected: BTreeSet<u64>,

    deployments: BTreeMap<u64, BTreeSet<Hostname>>,
    hosts: BTreeMap<Hostname, Host>,
    deadlines: BTreeSet<(i64, Hostname)>,
}

#[derive(Debug, Default)]
struct Host {
    // Current routes take precedence over routes pinned by older instances.
    claims: BTreeMap<(bool, u32, u64), (AcmeChallenge, BTreeSet<u64>)>,
    attempts: BTreeSet<u64>,
    next: Option<i64>,
}

impl CertificateManager {
    pub(crate) fn next_wakeup(&self) -> Option<i64> {
        self.deadlines.first().map(|(at, _)| *at)
    }

    fn schedule(&mut self, name: &Hostname, at: Option<i64>) {
        let host = self.hosts.get_mut(name).unwrap();
        if host.next == at {
            return;
        }
        if let Some(old) = host.next {
            self.deadlines.remove(&(old, name.clone()));
        }
        if let Some(next) = at {
            self.deadlines.insert((next, name.clone()));
        }
        host.next = at;
    }
}

impl Engine {
    /// Key custody belongs to the application. Unlocking can make issuance due immediately.
    pub fn set_secrets_unlocked(&mut self, now: i64, unlocked: bool) -> Result<()> {
        self.write(now, |w| {
            w.engine.certificates.unlocked = unlocked;
            w.reschedule_certificates()
                .inspect_err(|_| w.abort_on_error = true)
        })
    }
}

enum Decision {
    Wait(Option<i64>),
    Request(AcmeIssuanceAttempt),
    Fail(AcmeIssuanceAttempt),
}

fn fail(mut a: AcmeIssuanceAttempt, reason: &str, retry_after: i64) -> AcmeIssuanceAttempt {
    a.state = Failed;
    a.failure = Some(AcmeIssuanceFailure {
        reason: reason.into(),
        retry_after,
    });
    a
}

impl WriteContext<'_> {
    pub(crate) fn rebuild_certificates(&mut self) -> Result<()> {
        let mut index = CertificateManager {
            unlocked: self.engine.certificates.unlocked,
            ..Default::default()
        };
        let entities = &self.engine.indexes().entities;
        for id in entities
            .ids(NODE_OBSERVED_STATUS)
            .filter(|&id| entities.live(NODE_OBSERVED_STATUS, id))
        {
            if self
                .view()
                .latest::<NodeObservedStatus>(id)?
                .is_some_and(|s| s.is_connected)
            {
                index.connected.insert(id);
            }
        }
        for id in entities
            .ids(ACME_ISSUANCE)
            .filter(|&id| entities.live(ACME_ISSUANCE, id))
        {
            let a = self.view().require::<AcmeIssuanceAttempt>(id)?;
            index
                .hosts
                .entry(a.hostname)
                .or_default()
                .attempts
                .insert(id);
        }
        self.engine.certificates = index;
        // schedule_all visits every current or pinned deployment next.
        self.reschedule_certificates()
    }

    fn reschedule_certificates(&mut self) -> Result<()> {
        let names: Vec<_> = self.engine.certificates.hosts.keys().cloned().collect();
        for name in names {
            self.reschedule(&name)?;
        }
        Ok(())
    }

    fn reschedule(&mut self, name: &Hostname) -> Result<()> {
        let at = match self.certificate_decision(name)? {
            Decision::Wait(at) => at,
            Decision::Request(_) | Decision::Fail(_) => Some(self.now),
        };
        self.engine.certificates.schedule(name, at);
        let host = &self.engine.certificates.hosts[name];
        if host.attempts.is_empty() && host.claims.is_empty() {
            self.engine.certificates.hosts.remove(name);
        }
        Ok(())
    }

    fn certificate_decision(&self, name: &Hostname) -> Result<Decision> {
        let index = &self.engine.certificates;
        let host = &index.hosts[name];
        let method = host.claims.last_key_value().map(|(_, (method, _))| *method);
        let mut after = None;
        let mut previous = None;
        let mut attempt = 1;
        let mut due = None;
        for &id in host.attempts.iter().rev() {
            let row = self.latest::<AcmeIssuanceAttempt>(id)?.unwrap();
            let a = row.value.unwrap();
            match a.state {
                Requested | ChallengePosted | ChallengeReady => {
                    let deadline = row.metadata.acceptance.time.saturating_add(TIMEOUT);
                    if method.is_none() {
                        return Ok(Decision::Fail(fail(
                            a,
                            "no route claims the hostname",
                            self.now,
                        )));
                    }
                    if method != Some(a.method) {
                        return Ok(Decision::Fail(fail(
                            a,
                            "the challenge method changed",
                            self.now,
                        )));
                    }
                    if self.now >= deadline {
                        let next = self.now.saturating_add(retry(a.attempt));
                        return Ok(Decision::Fail(fail(
                            a,
                            "the attempt passed its deadline",
                            next,
                        )));
                    }
                    return Ok(Decision::Wait(Some(deadline)));
                }
                Failed => {
                    due = Some(a.failure.unwrap().retry_after);
                    if method == Some(a.method) {
                        after = Some(a.initiator);
                        attempt = a.attempt.0.saturating_add(1);
                    }
                }
                Issued => {
                    previous = Some(a.initiator);
                    let cert = a.certificate.unwrap();
                    let renew = cert.not_after - cert.not_after.saturating_sub(cert.not_before) / 3;
                    due = Some(due.map_or(renew, |at| at.max(renew)));
                    break;
                }
            }
        }
        let Some(method) = method else {
            return Ok(Decision::Wait(None));
        };
        if !index.unlocked {
            return Ok(Decision::Wait(None));
        }
        if due.is_some_and(|at| at > self.now) {
            return Ok(Decision::Wait(due));
        }
        let publishers: BTreeSet<_> = host
            .claims
            .values()
            .flat_map(|(_, publishers)| publishers.iter().copied())
            .collect();
        let mut candidates = publishers.intersection(&index.connected).copied();
        let Some(first) = candidates.next() else {
            return Ok(Decision::Wait(None));
        };
        let initiator = if let Some(failed) = after {
            std::iter::once(first)
                .chain(candidates)
                .find(|&id| id > failed)
                .unwrap_or(first)
        } else {
            previous
                .filter(|id| publishers.contains(id) && index.connected.contains(id))
                .unwrap_or(first)
        };
        Ok(Decision::Request(AcmeIssuanceAttempt {
            id: self.next_id(ACME_ISSUANCE),
            hostname: name.clone(),
            attempt: PositiveU32(attempt),
            initiator,
            answering_nodes: publishers.into_iter().collect(),
            method,
            state: Requested,
            challenge: None,
            certificate: None,
            failure: None,
            ready_reports: vec![],
        }))
    }

    pub(crate) fn reconcile_certificates(&mut self) -> Result<()> {
        let due: Vec<_> = self
            .engine
            .certificates
            .deadlines
            .iter()
            .take_while(|(at, _)| *at <= self.now)
            .map(|(_, name)| name.clone())
            .collect();
        for name in due {
            match self.certificate_decision(&name)? {
                Decision::Wait(at) => self.engine.certificates.schedule(&name, at),
                Decision::Request(a) | Decision::Fail(a) => self.write_attempt(a)?,
            }
        }
        Ok(())
    }

    fn write_attempt(&mut self, a: AcmeIssuanceAttempt) -> Result<()> {
        let id = a.id;
        let name = a.hostname.clone();
        let delta = self.prepare_changes([self.put(a)?])?;
        self.apply(
            self.primary_header(system::RECONCILE_CERTIFICATES),
            None,
            delta,
        )?;
        self.attempt_changed(name, id)
    }

    fn attempt_changed(&mut self, name: Hostname, id: u64) -> Result<()> {
        let host = self
            .engine
            .certificates
            .hosts
            .entry(name.clone())
            .or_default();
        host.attempts.insert(id);
        let mut a = self.view().require::<AcmeIssuanceAttempt>(id)?;
        if a.state == ChallengePosted && self.challenge_ready(&a) {
            a.state = ChallengeReady;
            let delta = self.prepare_changes([self.put(a)?])?;
            self.apply(
                self.primary_header(system::RECONCILE_CERTIFICATES),
                None,
                delta,
            )?;
        } else if matches!(a.state, Requested | Issued) {
            // Keep the newest attempt and the last successfully issued one.
            let mut issued = a.state == Issued;
            let mut old = Vec::new();
            for &other in self.engine.certificates.hosts[&name].attempts.iter().rev() {
                if other == id {
                    continue;
                }
                if !issued && self.view().require::<AcmeIssuanceAttempt>(other)?.state == Issued {
                    issued = true;
                } else {
                    old.push(other);
                }
            }
            if !old.is_empty() {
                let changes = old
                    .iter()
                    .map(|&other| self.delete(EntityType::AcmeIssuanceAttempt, other))
                    .collect::<Result<Vec<_>>>()?;
                let delta = self.prepare_changes(changes)?;
                self.apply(
                    self.primary_header(system::RECONCILE_CERTIFICATES),
                    None,
                    delta,
                )?;
                let host = self.engine.certificates.hosts.get_mut(&name).unwrap();
                for other in old {
                    host.attempts.remove(&other);
                }
            }
        }
        self.reschedule(&name)
    }

    fn challenge_ready(&self, a: &AcmeIssuanceAttempt) -> bool {
        a.answering_nodes.iter().all(|id| {
            !self.engine.certificates.connected.contains(id)
                || a.ready_reports.iter().any(|r| r.node == *id)
        })
    }

    pub(crate) fn connection_changed(&mut self, node: u64, connected: bool) -> Result<()> {
        if connected {
            self.engine.certificates.connected.insert(node);
        } else {
            self.engine.certificates.connected.remove(&node);
            let attempts: BTreeSet<_> = self
                .view()
                .referring_to(NODE, node)
                .filter_map(|(s, id)| (s == ACME_ISSUANCE).then_some(id))
                .collect();
            for id in attempts {
                let mut a = self.view().require::<AcmeIssuanceAttempt>(id)?;
                if matches!(a.state, Issued | Failed) {
                    continue;
                }
                if a.initiator == node {
                    let next = self.now.saturating_add(retry(a.attempt));
                    self.write_attempt(fail(a, "the initiator disconnected", next))?;
                } else if a.state == ChallengePosted && self.challenge_ready(&a) {
                    a.state = ChallengeReady;
                    self.write_attempt(a)?;
                }
            }
        }
        // A deleted deployment may still be published by a placed instance.
        let view = self.view();
        let placements = &view.laws().deployments;
        let names: BTreeSet<_> = placements
            .deployments_on(node)
            .chain(placements.reservations(node).map(|(id, _)| id))
            .filter_map(|id| self.engine.certificates.deployments.get(&id))
            .flatten()
            .cloned()
            .collect();
        for name in names {
            self.reschedule(&name)?;
        }
        Ok(())
    }
}

impl Engine {
    /// A publisher needs the newest issued certificate even while its
    /// replacement is being challenged.
    pub(crate) fn published_certificates(
        &self,
        node: u64,
        mut add: impl FnMut(SecretRef),
    ) -> Result<()> {
        for host in self.certificates.hosts.values() {
            if !host.claims.values().any(|(_, nodes)| nodes.contains(&node)) {
                continue;
            }
            for &id in host.attempts.iter().rev() {
                let a = self
                    .latest::<AcmeIssuanceAttempt>(id)?
                    .unwrap()
                    .value
                    .unwrap();
                if a.state == Issued {
                    add(a.certificate.unwrap().secret);
                    break;
                }
            }
        }
        Ok(())
    }
}

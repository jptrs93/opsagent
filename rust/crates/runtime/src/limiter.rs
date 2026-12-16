//! Request rates of one tenant. Its engine thread is the only owner.
use crate::ConnectionId;
use ::application::limits::{Bucket, Limits};
use engine::{Caller, Identity};
use std::collections::HashMap;

/// An agent spends from its user and an instance from its service account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Principal {
    User(u64),
    ServiceAccount(u64),
    Anonymous(ConnectionId),
}

impl Principal {
    pub(super) fn of(connection: ConnectionId, identity: Option<Identity>) -> Self {
        match identity.map(|i| (i.caller, i.principal_id)) {
            Some((Caller::UserSession(_) | Caller::AgentSession(_), id)) => Self::User(id),
            Some((Caller::InstanceSession(_), id)) => Self::ServiceAccount(id),
            Some(_) => unreachable!("a tunnel binds a session"),
            None => Self::Anonymous(connection),
        }
    }
}

#[derive(Debug)]
struct Meter {
    requests: Bucket,
    write_bytes: Bucket,
}

#[derive(Debug, Default)]
pub(super) struct RequestLimiter {
    tenant: Option<Meter>,
    principals: HashMap<Principal, Meter>,
    sweep_at: usize,
}

impl RequestLimiter {
    /// One external operation, and the bytes of its message when it writes.
    /// Every budget is checked before any is spent.
    pub(super) fn admit(
        &mut self,
        limits: &Limits,
        principal: Principal,
        write_bytes: Option<usize>,
        now: i64,
    ) -> bool {
        let (requests, bytes) = (
            limits.requests_per_principal,
            limits.write_bytes_per_principal,
        );
        if self.principals.len() >= self.sweep_at {
            self.principals.retain(|_, m| {
                m.requests.level(requests, now) < requests.burst
                    || m.write_bytes.level(bytes, now) < bytes.burst
            });
            self.sweep_at = (self.principals.len() * 2).max(1024);
        }
        let tenant = self.tenant.get_or_insert_with(|| Meter {
            requests: Bucket::full(limits.requests_per_tenant, now),
            write_bytes: Bucket::full(limits.write_bytes_per_tenant, now),
        });
        let own = self.principals.entry(principal).or_insert_with(|| Meter {
            requests: Bucket::full(requests, now),
            write_bytes: Bucket::full(bytes, now),
        });
        let cost = write_bytes.unwrap_or(0) as f64;
        let admitted = tenant.requests.level(limits.requests_per_tenant, now) >= 1.0
            && own.requests.level(requests, now) >= 1.0
            && tenant.write_bytes.level(limits.write_bytes_per_tenant, now) >= cost
            && own.write_bytes.level(bytes, now) >= cost;
        if admitted {
            for meter in [tenant, own] {
                meter.requests.spend(1.0);
                meter.write_bytes.spend(cost);
            }
        }
        admitted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::application::limits::Rate;

    fn rate(burst: f64, per_second: f64) -> Rate {
        Rate { burst, per_second }
    }

    #[test]
    fn a_refusal_spends_nothing_and_one_principal_leaves_room_for_another() {
        let limits = Limits {
            requests_per_tenant: rate(4.0, 1.0),
            requests_per_principal: rate(2.0, 1.0),
            write_bytes_per_tenant: rate(100.0, 0.0),
            write_bytes_per_principal: rate(60.0, 0.0),
            ..Default::default()
        };
        let (alice, bob) = (Principal::User(1), Principal::ServiceAccount(1));
        let mut limiter = RequestLimiter::default();
        assert!(limiter.admit(&limits, alice, Some(60), 0));
        assert!(!limiter.admit(&limits, alice, Some(1), 0));
        assert!(limiter.admit(&limits, alice, None, 0));
        assert!(!limiter.admit(&limits, alice, None, 0));
        assert!(!limiter.admit(&limits, bob, Some(41), 0));
        assert!(limiter.admit(&limits, bob, Some(40), 0));
        assert!(limiter.admit(&limits, bob, None, 0));
        assert!(!limiter.admit(&limits, Principal::User(2), None, 0));
        assert!(limiter.admit(&limits, alice, None, 1000));
        assert!(!limiter.admit(&limits, Principal::User(2), None, 1000));
    }

    #[test]
    fn an_agent_spends_from_its_user_and_a_guest_from_its_tunnel() {
        let connection = ConnectionId {
            application: 0,
            id: 7,
        };
        let bound = |caller| {
            Some(Identity {
                caller,
                principal_id: 3,
                expires_at: 0,
            })
        };
        let of = |identity| Principal::of(connection, identity);
        assert_eq!(of(bound(Caller::UserSession(8))), Principal::User(3));
        assert_eq!(of(bound(Caller::AgentSession(9))), Principal::User(3));
        assert_eq!(
            of(bound(Caller::InstanceSession(9))),
            Principal::ServiceAccount(3)
        );
        assert_eq!(of(None), Principal::Anonymous(connection));
    }
}

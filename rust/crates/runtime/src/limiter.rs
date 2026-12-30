//! Request rates of one tenant. Its engine thread is the only owner.
use crate::ConnectionId;
use ::application::limits::{Bucket, Limits, Rate};
use engine::Identity;
use std::{collections::HashMap, net::IpAddr};

/// What a member draws on: a request on one of the three rates of a member
/// in the limits, in their order, and a tunnel it opens on a rate of its
/// own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Traffic {
    Statuses,
    Chunks,
    Other,
    Connections,
}

/// An agent spends from its user and an instance from its service account.
/// A tunnel without a session spends from its address block, and from
/// itself when it has no address. A member spends from its node, whatever
/// tunnel it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Principal {
    User(u64),
    SpaceServiceAccount(u64),
    ClusterServiceAccount(u64),
    Guests(IpAddr),
    Anonymous(ConnectionId),
    Member(u64, Traffic),
}

impl Principal {
    pub(super) fn of(
        connection: ConnectionId,
        block: Option<IpAddr>,
        identity: Option<Identity>,
    ) -> Self {
        use datamodel::protocols::SessionKind;
        match identity.map(|i| (i.kind, i.principal_id)) {
            Some((SessionKind::User | SessionKind::Agent, id)) => Self::User(id),
            Some((SessionKind::Instance, id)) => Self::SpaceServiceAccount(id),
            Some((SessionKind::ClusterInstance, id)) => Self::ClusterServiceAccount(id),
            None => block.map_or(Self::Anonymous(connection), Self::Guests),
        }
    }

    // Requests, then write bytes.
    fn rates(self, limits: &Limits) -> (Rate, Rate) {
        match self {
            Self::Member(_, Traffic::Connections) => (
                limits.member_connections,
                Rate {
                    burst: 0.0,
                    per_second: 0.0,
                },
            ),
            Self::Member(_, traffic) => (
                limits.member_requests[traffic as usize],
                limits.member_write_bytes[traffic as usize],
            ),
            _ => (
                limits.requests_per_principal,
                limits.write_bytes_per_principal,
            ),
        }
    }

    // The budget of the tenant that the principal also spends from, with
    // its rates. A member spends from none.
    fn shared(self, limits: &Limits) -> Option<(usize, Rate, Rate)> {
        match self {
            Self::User(_) | Self::SpaceServiceAccount(_) | Self::ClusterServiceAccount(_) => {
                Some((0, limits.requests_per_tenant, limits.write_bytes_per_tenant))
            }
            Self::Guests(_) | Self::Anonymous(_) => Some((
                1,
                limits.guest_requests_per_tenant,
                limits.guest_write_bytes_per_tenant,
            )),
            Self::Member(..) => None,
        }
    }
}

#[derive(Debug)]
struct Meter {
    requests: Bucket,
    write_bytes: Bucket,
}

impl Meter {
    fn full(requests: Rate, write_bytes: Rate, now: i64) -> Self {
        Self {
            requests: Bucket::full(requests, now),
            write_bytes: Bucket::full(write_bytes, now),
        }
    }

    fn admits(&mut self, requests: Rate, write_bytes: Rate, cost: f64, now: i64) -> bool {
        self.requests.level(requests, now) >= 1.0
            && self.write_bytes.level(write_bytes, now) >= cost
    }

    fn spend(&mut self, cost: f64) {
        self.requests.spend(1.0);
        self.write_bytes.spend(cost);
    }
}

#[derive(Debug, Default)]
pub(super) struct RequestLimiter {
    // The sessions of the tenant, then its tunnels without a session.
    tenant: [Option<Meter>; 2],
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
        if self.principals.len() >= self.sweep_at {
            self.principals.retain(|principal, m| {
                let (requests, bytes) = principal.rates(limits);
                m.requests.level(requests, now) < requests.burst
                    || m.write_bytes.level(bytes, now) < bytes.burst
            });
            self.sweep_at = (self.principals.len() * 2).max(1024);
        }
        let cost = write_bytes.unwrap_or(0) as f64;
        let (requests, bytes) = principal.rates(limits);
        let own = self
            .principals
            .entry(principal)
            .or_insert_with(|| Meter::full(requests, bytes, now));
        let mut admitted = own.admits(requests, bytes, cost, now);
        let tenant = principal.shared(limits).map(|(class, requests, bytes)| {
            let meter = self.tenant[class].get_or_insert_with(|| Meter::full(requests, bytes, now));
            admitted &= meter.admits(requests, bytes, cost, now);
            meter
        });
        if admitted {
            own.spend(cost);
            if let Some(meter) = tenant {
                meter.spend(cost);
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
        let (alice, bob) = (Principal::User(1), Principal::SpaceServiceAccount(1));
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
    fn an_agent_spends_from_its_user_and_a_guest_from_its_address_block() {
        let connection = ConnectionId {
            application: 0,
            id: 7,
        };
        use datamodel::protocols::SessionKind;
        use engine::Caller;
        let bound = |caller| {
            Some(Identity {
                cluster: [0; 32],
                write_trust: datamodel::control::WriteTrust::TrustedLeader,
                observed_block: 0,
                kind: match caller {
                    Caller::UserSession(_) => SessionKind::User,
                    Caller::AgentSession(_) => SessionKind::Agent,
                    Caller::InstanceSession(_) => SessionKind::Instance,
                    _ => unreachable!(),
                },
                caller,
                principal_id: 3,
                expires_at: 0,
            })
        };
        let block: IpAddr = [192, 0, 2, 0].into();
        let of = |identity| Principal::of(connection, Some(block), identity);
        assert_eq!(of(bound(Caller::UserSession(8))), Principal::User(3));
        assert_eq!(of(bound(Caller::AgentSession(9))), Principal::User(3));
        assert_eq!(
            of(bound(Caller::InstanceSession(9))),
            Principal::SpaceServiceAccount(3)
        );
        let mut cluster = bound(Caller::InstanceSession(10)).unwrap();
        cluster.kind = SessionKind::ClusterInstance;
        assert_eq!(of(Some(cluster)), Principal::ClusterServiceAccount(3));
        assert_eq!(of(None), Principal::Guests(block));
        assert_eq!(
            Principal::of(connection, None, None),
            Principal::Anonymous(connection)
        );
    }

    #[test]
    fn guests_spend_a_budget_of_their_own_and_leave_the_sessions_theirs() {
        let limits = Limits {
            requests_per_tenant: rate(3.0, 0.0),
            guest_requests_per_tenant: rate(4.0, 0.0),
            requests_per_principal: rate(3.0, 0.0),
            write_bytes_per_tenant: rate(100.0, 0.0),
            guest_write_bytes_per_tenant: rate(30.0, 0.0),
            write_bytes_per_principal: rate(100.0, 0.0),
            ..Default::default()
        };
        let tunnel = |id| ConnectionId { application: 0, id };
        let block: IpAddr = [192, 0, 2, 0].into();
        let guest = |id| Principal::of(tunnel(id), Some(block), None);
        let mut limiter = RequestLimiter::default();

        // A fresh tunnel of the same address block gets no fresh bucket.
        for id in 1..=3 {
            assert!(limiter.admit(&limits, guest(id), None, 0));
        }
        assert!(!limiter.admit(&limits, guest(4), None, 0));

        // Another block and a tunnel with no address draw on the guests of
        // the tenant, which the first block has left one request of.
        let far = Principal::Guests([198, 51, 100, 0].into());
        assert!(!limiter.admit(&limits, far, Some(31), 0));
        assert!(limiter.admit(&limits, far, Some(30), 0));
        assert!(!limiter.admit(&limits, far, None, 0));
        assert!(!limiter.admit(&limits, Principal::Anonymous(tunnel(9)), None, 0));

        // The sessions still have every request and byte of their budget.
        let (alice, bob) = (Principal::User(1), Principal::SpaceServiceAccount(1));
        assert!(limiter.admit(&limits, alice, Some(100), 0));
        assert!(limiter.admit(&limits, bob, None, 0));
        assert!(limiter.admit(&limits, bob, None, 0));
        assert!(!limiter.admit(&limits, bob, None, 0));
    }

    #[test]
    fn a_member_spends_from_its_node_alone_and_each_kind_of_traffic_apart() {
        use Traffic::*;
        let limits = Limits {
            requests_per_tenant: rate(1.0, 0.0),
            member_requests: [rate(2.0, 1.0), rate(1.0, 0.0), rate(3.0, 0.0)],
            member_write_bytes: [rate(100.0, 10.0), rate(50.0, 0.0), rate(80.0, 0.0)],
            ..Default::default()
        };
        let member = Principal::Member;
        let mut limiter = RequestLimiter::default();

        // Over its write bytes, then over its requests.
        assert!(limiter.admit(&limits, member(7, Statuses), Some(100), 0));
        assert!(!limiter.admit(&limits, member(7, Statuses), Some(1), 0));
        assert!(limiter.admit(&limits, member(7, Statuses), None, 0));
        assert!(!limiter.admit(&limits, member(7, Statuses), None, 0));

        // The other traffic of the node, another node and a user have theirs.
        assert!(limiter.admit(&limits, member(7, Other), Some(80), 0));
        assert!(limiter.admit(&limits, member(7, Chunks), Some(50), 0));
        assert!(!limiter.admit(&limits, member(7, Chunks), None, 0));
        assert!(limiter.admit(&limits, Principal::User(1), None, 0));

        assert!(limiter.admit(&limits, member(7, Connections), None, 0));

        // The members of a tenant share no budget.
        for node in 8..1008 {
            assert!(limiter.admit(&limits, member(node, Statuses), Some(100), 0));
        }

        assert!(!limiter.admit(&limits, member(7, Statuses), Some(11), 1000));
        assert!(limiter.admit(&limits, member(7, Statuses), Some(10), 1000));
        assert!(!limiter.admit(&limits, member(7, Statuses), None, 1000));
    }

    #[test]
    fn a_sweep_refills_each_principal_at_its_own_rates() {
        let limits = Limits {
            requests_per_principal: rate(200.0, 50.0),
            member_requests: [rate(5.0, 1.0); 3],
            ..Default::default()
        };
        let member = Principal::Member(7, Traffic::Statuses);
        let mut limiter = RequestLimiter::default();
        for _ in 0..5 {
            assert!(limiter.admit(&limits, member, None, 0));
        }
        assert!(limiter.admit(&limits, Principal::User(1), None, 0));

        // The user is full again and leaves. The member regained one request.
        limiter.sweep_at = 0;
        assert!(limiter.admit(&limits, Principal::User(2), None, 1000));
        assert!(!limiter.principals.contains_key(&Principal::User(1)));
        assert!(limiter.admit(&limits, member, None, 1000));
        assert!(!limiter.admit(&limits, member, None, 1000));

        limiter.sweep_at = 0;
        assert!(limiter.admit(&limits, Principal::User(2), None, 10_000));
        assert!(!limiter.principals.contains_key(&member));
    }
}

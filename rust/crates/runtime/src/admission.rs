//! Admission of sockets, tunnels and queued openings. The listeners and the
//! application threads share one instance. Nothing here reads tenant state.
use ::application::limits::{Bucket, Limits};
use blocklog::TenantId;
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Instant,
};

#[derive(Debug, Clone, Copy)]
pub enum Listener {
    Public,
    Member,
}

/// Selects the pool of a tenant that an opening is charged to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Class {
    Guest,
    Session,
    Member,
}

/// Bytes of openings waiting for an engine, over all tenants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Queued {
    pub bytes: usize,
    pub peak_bytes: usize,
    pub refused: usize,
}

#[derive(Debug, Default)]
struct Pool {
    used: AtomicUsize,
    peak: AtomicUsize,
}

impl Pool {
    fn reserve(&self, bytes: usize, limit: usize) -> bool {
        let reserved = self.used.try_update(Relaxed, Relaxed, |used| {
            (used + bytes <= limit).then_some(used + bytes)
        });
        if let Ok(used) = reserved {
            self.peak.fetch_max(used + bytes, Relaxed);
        }
        reserved.is_ok()
    }
}

fn enter(count: &AtomicUsize, limit: usize) -> bool {
    count
        .try_update(Relaxed, Relaxed, |n| (n < limit).then_some(n + 1))
        .is_ok()
}

#[derive(Debug)]
struct Address {
    connections: usize,
    accepts: Bucket,
    credentials: Bucket,
}

#[derive(Debug, Default)]
struct Addresses {
    blocks: HashMap<IpAddr, Address>,
    sweep_at: usize,
}

impl Addresses {
    fn entry(&mut self, block: IpAddr, limits: &Limits, now: i64) -> &mut Address {
        let (accepts, credentials) = (
            limits.accepts_per_address,
            limits.credential_attempts_per_address,
        );
        if self.blocks.len() >= self.sweep_at {
            self.blocks.retain(|_, a| {
                a.connections > 0
                    || a.accepts.level(accepts, now) < accepts.burst
                    || a.credentials.level(credentials, now) < credentials.burst
            });
            self.sweep_at = (self.blocks.len() * 2).max(1024);
        }
        self.blocks.entry(block).or_insert_with(|| Address {
            connections: 0,
            accepts: Bucket::full(accepts, now),
            credentials: Bucket::full(credentials, now),
        })
    }
}

// One client of an IPv6 network holds a whole /64. Hosts of an IPv4 /24
// usually share one operator.
fn block(source: IpAddr) -> IpAddr {
    match source.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            Ipv4Addr::new(a, b, c, 0).into()
        }
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0).into()
        }
    }
}

#[derive(Debug)]
pub(crate) struct Tenant {
    pub engine: usize,
    tunnels: AtomicUsize,
    queue: [Pool; 3],
}

#[derive(Debug)]
pub(crate) struct Admission {
    limits: Limits,
    started: Instant,
    addresses: Mutex<Addresses>,
    connections: [AtomicUsize; 2],
    queue: Pool,
    refused: AtomicUsize,
    pub tenants: HashMap<TenantId, Tenant>,
}

impl Admission {
    pub(crate) fn new(limits: Limits, engines: impl Iterator<Item = (TenantId, usize)>) -> Self {
        Self {
            limits,
            started: Instant::now(),
            addresses: Default::default(),
            connections: Default::default(),
            queue: Pool::default(),
            refused: AtomicUsize::new(0),
            tenants: engines
                .map(|(tenant, engine)| {
                    let state = Tenant {
                        engine,
                        tunnels: AtomicUsize::new(0),
                        queue: Default::default(),
                    };
                    (tenant, state)
                })
                .collect(),
        }
    }

    fn now(&self) -> i64 {
        self.started.elapsed().as_millis() as i64
    }

    pub(crate) fn accept(self: &Arc<Self>, listener: Listener, source: IpAddr) -> Option<Accepted> {
        let block = block(source);
        let now = self.now();
        let mut addresses = self.addresses.lock().unwrap();
        let address = addresses.entry(block, &self.limits, now);
        if address.connections >= self.limits.connections_per_address
            || !address.accepts.take(self.limits.accepts_per_address, now)
            || !enter(
                &self.connections[listener as usize],
                self.limits.connections,
            )
        {
            return None;
        }
        address.connections += 1;
        Some(Accepted {
            admission: self.clone(),
            listener,
            block,
        })
    }

    pub(crate) fn credential_attempt(&self, source: IpAddr) -> bool {
        let now = self.now();
        let mut addresses = self.addresses.lock().unwrap();
        addresses
            .entry(block(source), &self.limits, now)
            .credentials
            .take(self.limits.credential_attempts_per_address, now)
    }

    pub(crate) fn tunnel(self: &Arc<Self>, tenant: TenantId) -> Option<TunnelSlot> {
        enter(
            &self.tenants[&tenant].tunnels,
            self.limits.tunnels_per_tenant,
        )
        .then(|| TunnelSlot {
            admission: self.clone(),
            tenant,
        })
    }

    pub(crate) fn reserve(
        self: &Arc<Self>,
        tenant: TenantId,
        class: Class,
        bytes: usize,
    ) -> Option<Charge> {
        let bytes = bytes.max(self.limits.queue_charge);
        let pool = &self.tenants[&tenant].queue[class as usize];
        let reserved = pool.reserve(bytes, self.limits.queue_bytes_per_tenant[class as usize])
            && (self.queue.reserve(bytes, self.limits.queue_bytes) || {
                pool.used.fetch_sub(bytes, Relaxed);
                false
            });
        if !reserved {
            self.refused.fetch_add(1, Relaxed);
            return None;
        }
        Some(Charge {
            admission: self.clone(),
            tenant,
            class,
            bytes,
        })
    }

    pub(crate) fn queued(&self) -> Queued {
        Queued {
            bytes: self.queue.used.load(Relaxed),
            peak_bytes: self.queue.peak.load(Relaxed),
            refused: self.refused.load(Relaxed),
        }
    }
}

/// One socket of a listener. Hold it until the socket closes.
#[derive(Debug)]
pub struct Accepted {
    admission: Arc<Admission>,
    listener: Listener,
    block: IpAddr,
}

impl Drop for Accepted {
    fn drop(&mut self) {
        self.admission.connections[self.listener as usize].fetch_sub(1, Relaxed);
        let mut addresses = self.admission.addresses.lock().unwrap();
        addresses.blocks.get_mut(&self.block).unwrap().connections -= 1;
    }
}

#[derive(Debug)]
pub(crate) struct TunnelSlot {
    admission: Arc<Admission>,
    tenant: TenantId,
}

impl Drop for TunnelSlot {
    fn drop(&mut self) {
        self.admission.tenants[&self.tenant]
            .tunnels
            .fetch_sub(1, Relaxed);
    }
}

/// The room one client opening holds from the application thread until its
/// engine takes it from the queue of the tenant.
#[derive(Debug)]
pub struct Charge {
    admission: Arc<Admission>,
    tenant: TenantId,
    class: Class,
    bytes: usize,
}

impl Charge {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn limits(&self) -> &Limits {
        &self.admission.limits
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.admission.queue.used.fetch_sub(self.bytes, Relaxed);
        self.admission.tenants[&self.tenant].queue[self.class as usize]
            .used
            .fetch_sub(self.bytes, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::application::limits::Rate;

    const A: TenantId = [1; 32];
    const B: TenantId = [2; 32];

    fn admission(limits: Limits) -> Arc<Admission> {
        Arc::new(Admission::new(limits, [(A, 0), (B, 0)].into_iter()))
    }

    #[test]
    fn sockets_are_counted_by_address_block_and_by_listener() {
        let admission = admission(Limits {
            connections: 3,
            connections_per_address: 2,
            ..Default::default()
        });
        let near = |last| IpAddr::from([10, 0, 0, last]);
        let first = admission.accept(Listener::Public, near(1)).unwrap();
        let _second = admission.accept(Listener::Public, near(2)).unwrap();
        assert!(admission.accept(Listener::Public, near(3)).is_none());
        let other: IpAddr = "2001:db8:0:1::7".parse().unwrap();
        let _third = admission.accept(Listener::Public, other).unwrap();
        let far = IpAddr::from([10, 0, 1, 1]);
        assert!(admission.accept(Listener::Public, far).is_none());
        let _member = admission.accept(Listener::Member, far).unwrap();
        drop(first);
        admission.accept(Listener::Public, near(3)).unwrap();
        assert_eq!(admission.addresses.lock().unwrap().blocks.len(), 3);
    }

    #[test]
    fn an_address_block_shares_its_accept_and_credential_rates() {
        let admission = admission(Limits {
            accepts_per_address: Rate {
                burst: 3.0,
                per_second: 0.0,
            },
            ..Default::default()
        });
        let source = |last| IpAddr::from([192, 0, 2, last]);
        for last in 0..10 {
            assert!(admission.credential_attempt(source(last)));
        }
        assert!(!admission.credential_attempt(source(10)));
        assert!(admission.credential_attempt([192, 0, 3, 1].into()));
        let mapped: IpAddr = "::ffff:192.0.2.9".parse().unwrap();
        assert!(!admission.credential_attempt(mapped));
        for last in 0..3 {
            admission.accept(Listener::Public, source(last)).unwrap();
        }
        assert!(admission.accept(Listener::Public, source(3)).is_none());
    }

    #[test]
    fn a_charge_holds_room_of_its_class_and_of_the_host_until_dropped() {
        let admission = admission(Limits {
            queue_bytes: 5000,
            queue_bytes_per_tenant: [1000, 3000, 3000],
            queue_charge: 1000,
            ..Default::default()
        });
        let guest = admission.reserve(A, Class::Guest, 1).unwrap();
        assert_eq!(guest.bytes(), 1000);
        assert!(admission.reserve(A, Class::Guest, 1).is_none());
        let _session = admission.reserve(A, Class::Session, 3000).unwrap();
        let _other = admission.reserve(B, Class::Guest, 1000).unwrap();
        assert!(admission.reserve(B, Class::Member, 1000).is_none());
        assert_eq!(admission.tenants[&B].queue[2].used.load(Relaxed), 0);
        drop(guest);
        admission.reserve(B, Class::Member, 1000).unwrap();
        assert_eq!(
            admission.queued(),
            Queued {
                bytes: 4000,
                peak_bytes: 5000,
                refused: 2
            }
        );
    }

    #[test]
    fn client_tunnels_are_counted_by_tenant() {
        let admission = admission(Limits {
            tunnels_per_tenant: 1,
            ..Default::default()
        });
        let slot = admission.tunnel(A).unwrap();
        assert!(admission.tunnel(A).is_none());
        admission.tunnel(B).unwrap();
        drop(slot);
        admission.tunnel(A).unwrap();
    }
}

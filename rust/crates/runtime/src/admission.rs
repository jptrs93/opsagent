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

#[derive(Debug, Default)]
struct Guests {
    open: usize,
    blocks: HashMap<IpAddr, usize>,
}

impl Guests {
    fn enter(&mut self, block: Option<IpAddr>) {
        self.open += 1;
        if let Some(block) = block {
            *self.blocks.entry(block).or_default() += 1;
        }
    }

    fn leave(&mut self, block: Option<IpAddr>) {
        self.open -= 1;
        if let Some(block) = block {
            let count = self.blocks.get_mut(&block).unwrap();
            *count -= 1;
            if *count == 0 {
                self.blocks.remove(&block);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Tenant {
    pub engine: usize,
    guests: Mutex<Guests>,
    sessions: AtomicUsize,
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
                        guests: Default::default(),
                        sessions: AtomicUsize::new(0),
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

    pub(crate) fn tunnel(
        self: &Arc<Self>,
        tenant: TenantId,
        source: Option<IpAddr>,
    ) -> Option<TunnelSlot> {
        let block = source.map(block);
        let mut guests = self.tenants[&tenant].guests.lock().unwrap();
        let near = block.and_then(|block| guests.blocks.get(&block));
        if guests.open >= self.limits.guest_tunnels_per_tenant
            || near.is_some_and(|open| *open >= self.limits.guest_tunnels_per_address)
        {
            return None;
        }
        guests.enter(block);
        Some(TunnelSlot {
            admission: self.clone(),
            tenant,
            block,
            held: Held::Guest,
        })
    }

    pub(crate) fn reserve(
        self: &Arc<Self>,
        tenant: TenantId,
        class: Class,
        bytes: usize,
        source: Option<IpAddr>,
    ) -> Option<Charge> {
        let length = bytes;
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
            length,
            block: source.map(block),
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

#[derive(Debug, Clone, Copy, PartialEq)]
enum Held {
    Guest,
    SigningIn,
    Session,
}

/// One client tunnel among the guests or the sessions of its tenant.
#[derive(Debug)]
pub(crate) struct TunnelSlot {
    admission: Arc<Admission>,
    tenant: TenantId,
    block: Option<IpAddr>,
    held: Held,
}

impl TunnelSlot {
    pub(crate) fn guest(&self) -> bool {
        self.held != Held::Session
    }

    /// Call before the request that binds a session leaves for the engine,
    /// and `signed_in` with its answer. False means the sessions are full.
    pub(crate) fn sign_in(&mut self) -> bool {
        if self.held == Held::Guest {
            let tenant = &self.admission.tenants[&self.tenant];
            if !enter(&tenant.sessions, self.admission.limits.tunnels_per_tenant) {
                return false;
            }
            self.held = Held::SigningIn;
        }
        true
    }

    pub(crate) fn signed_in(&mut self, bound: bool) {
        let tenant = &self.admission.tenants[&self.tenant];
        match (self.held, bound) {
            (Held::SigningIn, false) => {
                tenant.sessions.fetch_sub(1, Relaxed);
                self.held = Held::Guest;
            }
            (Held::SigningIn, true) => {
                tenant.guests.lock().unwrap().leave(self.block);
                self.held = Held::Session;
            }
            // A logout sent ahead of this sign-in returned the place it
            // was admitted with.
            (Held::Guest, true) => {
                tenant.sessions.fetch_add(1, Relaxed);
                tenant.guests.lock().unwrap().leave(self.block);
                self.held = Held::Session;
            }
            (Held::Guest | Held::Session, _) => {}
        }
    }

    // The tunnel stays open, so it is counted as a guest whatever the
    // limits of the guests.
    pub(crate) fn signed_out(&mut self) {
        let tenant = &self.admission.tenants[&self.tenant];
        tenant.sessions.fetch_sub(1, Relaxed);
        tenant.guests.lock().unwrap().enter(self.block);
        self.held = Held::Guest;
    }
}

impl Drop for TunnelSlot {
    fn drop(&mut self) {
        let tenant = &self.admission.tenants[&self.tenant];
        if self.held != Held::Guest {
            tenant.sessions.fetch_sub(1, Relaxed);
        }
        if self.held != Held::Session {
            tenant.guests.lock().unwrap().leave(self.block);
        }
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
    length: usize,
    block: Option<IpAddr>,
}

impl Charge {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// The length of the message, which `bytes` holds raised to the
    /// smallest charge.
    pub(crate) fn length(&self) -> usize {
        self.length
    }

    pub(crate) fn block(&self) -> Option<IpAddr> {
        self.block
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
        let source = Some(IpAddr::from([192, 0, 2, 77]));
        let guest = admission.reserve(A, Class::Guest, 1, source).unwrap();
        assert_eq!((guest.bytes(), guest.length()), (1000, 1));
        assert_eq!(guest.block(), Some([192, 0, 2, 0].into()));
        assert!(admission.reserve(A, Class::Guest, 1, None).is_none());
        let _session = admission.reserve(A, Class::Session, 3000, None).unwrap();
        let _other = admission.reserve(B, Class::Guest, 1000, None).unwrap();
        assert!(admission.reserve(B, Class::Member, 1000, None).is_none());
        assert_eq!(admission.tenants[&B].queue[2].used.load(Relaxed), 0);
        drop(guest);
        admission.reserve(B, Class::Member, 1000, None).unwrap();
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
    fn a_charge_holds_the_length_of_its_message_raised_to_the_smallest_charge() {
        let admission = admission(Limits {
            queue_bytes: 5000,
            queue_bytes_per_tenant: [1000, 3000, 3000],
            queue_charge: 1000,
            ..Default::default()
        });
        let used = |admission: &Admission| admission.tenants[&A].queue[1].used.load(Relaxed);
        let small = admission.reserve(A, Class::Session, 10, None).unwrap();
        assert_eq!(
            (small.bytes(), small.length(), used(&admission)),
            (1000, 10, 1000)
        );
        assert!(admission.reserve(A, Class::Session, 2001, None).is_none());
        let large = admission.reserve(A, Class::Session, 2000, None).unwrap();
        assert_eq!(
            (large.bytes(), large.length(), used(&admission)),
            (2000, 2000, 3000)
        );
        assert_eq!(admission.queued().bytes, 3000);
        drop(large);
        assert_eq!((used(&admission), admission.queued().bytes), (1000, 1000));
        drop(small);
        assert_eq!(admission.queued().bytes, 0);
    }

    // The guests and the sessions of a tenant.
    fn tunnels(admission: &Admission, tenant: TenantId) -> (usize, usize) {
        let tenant = &admission.tenants[&tenant];
        (
            tenant.guests.lock().unwrap().open,
            tenant.sessions.load(Relaxed),
        )
    }

    #[test]
    fn guests_and_sessions_of_a_tenant_are_counted_apart() {
        let admission = admission(Limits {
            tunnels_per_tenant: 1,
            guest_tunnels_per_tenant: 2,
            ..Default::default()
        });
        let mut first = admission.tunnel(A, None).unwrap();
        let mut second = admission.tunnel(A, None).unwrap();
        assert!(admission.tunnel(A, None).is_none());
        assert_eq!(tunnels(&admission, A), (2, 0));
        admission.tunnel(B, None).unwrap();

        // A guest signs in while the guests are full, and leaves them.
        assert!(first.sign_in());
        assert_eq!(tunnels(&admission, A), (2, 1));
        first.signed_in(true);
        assert!(!first.guest());
        assert_eq!(tunnels(&admission, A), (1, 1));
        let third = admission.tunnel(A, None).unwrap();

        // With the sessions full a sign-in is refused and stays a guest.
        assert!(!second.sign_in());
        assert!(second.guest());
        assert_eq!(tunnels(&admission, A), (2, 1));

        // A logout makes a guest again, whatever the limit of the guests.
        first.signed_out();
        assert!(first.guest());
        assert_eq!(tunnels(&admission, A), (3, 0));
        assert!(admission.tunnel(A, None).is_none());

        // A sign-in the engine refuses returns its place among the sessions.
        assert!(second.sign_in());
        assert_eq!(tunnels(&admission, A), (3, 1));
        second.signed_in(false);
        assert_eq!(tunnels(&admission, A), (3, 0));

        // A sign-in sent behind a logout was admitted as a session.
        assert!(first.sign_in());
        first.signed_in(true);
        assert!(first.sign_in());
        first.signed_out();
        first.signed_in(true);
        assert_eq!(tunnels(&admission, A), (2, 1));

        drop(first);
        assert!(second.sign_in());
        assert_eq!(tunnels(&admission, A), (2, 1));
        drop((second, third));
        assert_eq!(tunnels(&admission, A), (0, 0));
    }

    #[test]
    fn guests_are_counted_by_address_block_until_they_sign_in() {
        let admission = admission(Limits::default());
        let near = |last| Some(IpAddr::from([192, 0, 2, last]));
        let open = |admission: &Admission| {
            let guests = admission.tenants[&A].guests.lock().unwrap();
            guests.blocks.get(&block(near(0).unwrap())).copied()
        };
        let mut guests: Vec<_> = (0..16)
            .map(|last| admission.tunnel(A, near(last)).unwrap())
            .collect();
        assert!(admission.tunnel(A, near(16)).is_none());
        assert_eq!(tunnels(&admission, A), (16, 0));
        admission.tunnel(A, Some([192, 0, 3, 1].into())).unwrap();
        admission.tunnel(A, None).unwrap();
        admission.tunnel(B, near(16)).unwrap();

        assert!(guests[0].sign_in());
        assert_eq!(open(&admission), Some(16));
        guests[0].signed_in(true);
        assert_eq!(open(&admission), Some(15));
        let other = admission.tunnel(A, near(16)).unwrap();
        assert!(admission.tunnel(A, near(17)).is_none());

        guests[0].signed_out();
        assert_eq!(open(&admission), Some(17));
        drop(other);
        assert!(admission.tunnel(A, near(17)).is_none());
        guests.pop();
        admission.tunnel(A, near(17)).unwrap();
        drop(guests);
        assert_eq!(open(&admission), None);
        assert_eq!(tunnels(&admission, A), (0, 0));
    }
}

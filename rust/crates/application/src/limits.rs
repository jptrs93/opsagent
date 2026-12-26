//! Fixed admission limits of a running primary. All counts live in memory
//! and a restart resets them.
use std::time::Duration;

/// Tokens of a bucket: its size, and what it regains each second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate {
    pub burst: f64,
    pub per_second: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Open sockets of the public listeners, and of the member listener.
    pub connections: usize,
    /// Open sockets of one address block, over all listeners.
    pub connections_per_address: usize,
    pub accepts_per_address: Rate,
    /// Client tunnels of one tenant that hold a session. Member tunnels
    /// are not counted.
    pub tunnels_per_tenant: usize,
    /// Client tunnels of one tenant without a session, and those of one
    /// address block among them.
    pub guest_tunnels_per_tenant: usize,
    pub guest_tunnels_per_address: usize,
    /// How long a tunnel without a session may stay silent, and how long
    /// while one of its exchanges is open.
    pub guest_idle: Duration,
    pub guest_exchange: Duration,
    /// Openings that verify a login proof, a root signature or a link.
    pub credential_attempts_per_address: Rate,
    /// Bytes of client openings waiting for their engine, over all tenants.
    pub queue_bytes: usize,
    /// The same for one tenant: its guest, session and member tunnels.
    pub queue_bytes_per_tenant: [usize; 3],
    /// What an opening is charged when its message is smaller.
    pub queue_charge: usize,
    /// Requests of the sessions of one tenant, and of its tunnels without
    /// a session.
    pub requests_per_tenant: Rate,
    pub guest_requests_per_tenant: Rate,
    pub requests_per_principal: Rate,
    pub write_bytes_per_tenant: Rate,
    pub guest_write_bytes_per_tenant: Rate,
    pub write_bytes_per_principal: Rate,
    /// Requests of one member, and the bytes of the messages it writes
    /// with. A member has a budget for its instance statuses, one for its
    /// chunk records and one for the rest, in that order. The members of a
    /// tenant share none.
    pub member_requests: [Rate; 3],
    pub member_write_bytes: [Rate; 3],
    /// Tunnels that one member opens. The primary writes that a node
    /// connected and that it left.
    pub member_connections: Rate,
}

impl Default for Limits {
    fn default() -> Self {
        const MIB: usize = 1024 * 1024;
        Self {
            connections: 4096,
            connections_per_address: 256,
            accepts_per_address: Rate {
                burst: 128.0,
                per_second: 32.0,
            },
            tunnels_per_tenant: 1024,
            guest_tunnels_per_tenant: 128,
            guest_tunnels_per_address: 16,
            guest_idle: Duration::from_secs(60),
            guest_exchange: Duration::from_secs(300),
            credential_attempts_per_address: Rate {
                burst: 10.0,
                per_second: 1.0,
            },
            queue_bytes: 256 * MIB,
            queue_bytes_per_tenant: [8 * MIB, 64 * MIB, 64 * MIB],
            queue_charge: 16 * 1024,
            requests_per_tenant: Rate {
                burst: 2000.0,
                per_second: 500.0,
            },
            guest_requests_per_tenant: Rate {
                burst: 400.0,
                per_second: 100.0,
            },
            requests_per_principal: Rate {
                burst: 200.0,
                per_second: 50.0,
            },
            write_bytes_per_tenant: Rate {
                burst: (64 * MIB) as f64,
                per_second: (16 * MIB) as f64,
            },
            guest_write_bytes_per_tenant: Rate {
                burst: (4 * MIB) as f64,
                per_second: MIB as f64,
            },
            write_bytes_per_principal: Rate {
                burst: (32 * MIB) as f64,
                per_second: (4 * MIB) as f64,
            },
            member_requests: [
                Rate {
                    burst: 2000.0,
                    per_second: 1.0,
                },
                Rate {
                    burst: 300.0,
                    per_second: 0.5,
                },
                Rate {
                    burst: 8000.0,
                    per_second: 4.0,
                },
            ],
            member_write_bytes: [
                Rate {
                    burst: (512 * 1024) as f64,
                    per_second: 256.0,
                },
                Rate {
                    burst: (3 * MIB) as f64,
                    per_second: 256.0,
                },
                Rate {
                    burst: (512 * 1024) as f64,
                    per_second: 256.0,
                },
            ],
            member_connections: Rate {
                burst: 30.0,
                per_second: 0.05,
            },
        }
    }
}

/// Mutations of one write of a peer. An operation may state its own.
pub fn mutations_per_write(_operation: u32) -> usize {
    4096
}

/// Items of the lists of one message of a peer that the primary copies
/// into a value of its own. An operation may state its own.
pub fn items_per_message(_operation: u32) -> usize {
    4096
}

/// Refilled when read. Times are milliseconds of any one clock.
#[derive(Debug, Clone, Copy)]
pub struct Bucket {
    tokens: f64,
    at: i64,
}

impl Bucket {
    pub fn full(rate: Rate, now: i64) -> Self {
        Self {
            tokens: rate.burst,
            at: now,
        }
    }

    // A clock that steps back adds nothing.
    pub fn level(&mut self, rate: Rate, now: i64) -> f64 {
        let elapsed = now.saturating_sub(self.at).max(0) as f64;
        self.tokens = (self.tokens + elapsed * rate.per_second / 1000.0).min(rate.burst);
        self.at = now;
        self.tokens
    }

    pub fn spend(&mut self, cost: f64) {
        self.tokens -= cost;
    }

    pub fn take(&mut self, rate: Rate, now: i64) -> bool {
        let available = self.level(rate, now) >= 1.0;
        if available {
            self.spend(1.0);
        }
        available
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_refills_to_its_burst_and_ignores_a_clock_stepping_back() {
        let rate = Rate {
            burst: 2.0,
            per_second: 1.0,
        };
        let mut bucket = Bucket::full(rate, 10_000);
        assert!(bucket.take(rate, 10_000));
        assert!(bucket.take(rate, 10_000));
        assert!(!bucket.take(rate, 10_500));
        assert!(!bucket.take(rate, 4_000));
        assert!(!bucket.take(rate, 4_400));
        assert!(bucket.take(rate, 4_600));
        assert_eq!(bucket.level(rate, 1_000_000), 2.0);
    }
}

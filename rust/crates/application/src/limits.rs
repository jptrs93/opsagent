//! Fixed admission limits of a running primary. All counts live in memory
//! and a restart resets them.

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
    /// Client tunnels of one tenant. Member tunnels are not counted.
    pub tunnels_per_tenant: usize,
    /// Openings that verify a password, a root key or a link.
    pub credential_attempts_per_address: Rate,
    /// Bytes of client openings waiting for their engine, over all tenants.
    pub queue_bytes: usize,
    /// The same for one tenant: its guest, session and member tunnels.
    pub queue_bytes_per_tenant: [usize; 3],
    /// What an opening is charged when its message is smaller.
    pub queue_charge: usize,
    pub requests_per_tenant: Rate,
    pub requests_per_principal: Rate,
    pub write_bytes_per_tenant: Rate,
    pub write_bytes_per_principal: Rate,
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
            requests_per_principal: Rate {
                burst: 200.0,
                per_second: 50.0,
            },
            write_bytes_per_tenant: Rate {
                burst: (64 * MIB) as f64,
                per_second: (16 * MIB) as f64,
            },
            write_bytes_per_principal: Rate {
                burst: (32 * MIB) as f64,
                per_second: (4 * MIB) as f64,
            },
        }
    }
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

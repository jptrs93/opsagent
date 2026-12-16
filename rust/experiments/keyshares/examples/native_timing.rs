use std::time::Instant;

use keyshares::sym::{self, Dek};
use keyshares::{nist, nist_hpke, ristretto, rng};

const N: u32 = 2000;

fn time<T>(label: &str, mut f: impl FnMut() -> T) {
    std::hint::black_box(f());
    let start = Instant::now();
    for _ in 0..N {
        std::hint::black_box(f());
    }
    println!(
        "{label:<34} {:>8.1} µs",
        start.elapsed().as_secs_f64() * 1e6 / N as f64
    );
}

fn main() {
    let context = b"secret 7 version 3".as_slice();
    let dek = Dek(sym::random_key(&mut rng()));

    let (a, b) = (
        nist::random_scalar(&mut rng()),
        nist::random_scalar(&mut rng()),
    );
    let space = nist::public(&a) + nist::public(&b);
    let wrap = nist_hpke::wrap_dek(&space, &dek, context, &mut rng());
    let partial = nist_hpke::primary_partial(&b, &wrap.enc).unwrap();
    time("p256 write (wrap a DEK)", || {
        nist_hpke::wrap_dek(&space, &dek, context, &mut rng())
    });
    time("p256 primary partial", || {
        nist_hpke::primary_partial(&b, &wrap.enc).unwrap()
    });
    time("p256 member completion, by hand", || {
        nist_hpke::open_by_hand(&a, &space, &wrap, &partial, context).unwrap()
    });
    time("p256 member completion, hpke crate", || {
        nist_hpke::open_with_crate(&a, &space, &wrap, &partial, context).unwrap()
    });

    let (a, b) = (
        ristretto::random_scalar(&mut rng()),
        ristretto::random_scalar(&mut rng()),
    );
    let space = ristretto::public(&a) + ristretto::public(&b);
    let wrap = ristretto::wrap_dek(&space, &dek, context, &mut rng());
    let partial = ristretto::primary_partial(&b, &wrap.enc).unwrap();
    time("ristretto write (wrap a DEK)", || {
        ristretto::wrap_dek(&space, &dek, context, &mut rng())
    });
    time("ristretto primary partial", || {
        ristretto::primary_partial(&b, &wrap.enc).unwrap()
    });
    time("ristretto member completion", || {
        ristretto::open(&a, &space, &wrap, &partial, context).unwrap()
    });
}

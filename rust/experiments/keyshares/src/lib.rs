pub mod nist;
pub mod nist_hpke;
pub mod ristretto;
pub mod sym;
#[cfg(feature = "wasm-base")]
pub mod wasm;

use getrandom::SysRng;
use rand_core::UnwrapErr;

pub fn rng() -> UnwrapErr<SysRng> {
    UnwrapErr(SysRng)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    BadPoint,
    BadScalar,
    Identity,
    WrongDelta,
    DoesNotOpen,
}

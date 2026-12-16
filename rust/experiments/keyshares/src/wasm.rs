use wasm_bindgen::prelude::*;

use crate::sym::{self, Dek};
use crate::{Refused, rng};

fn refused(r: Refused) -> JsError {
    JsError::new(&format!("{r:?}"))
}

fn bytes32(bytes: &[u8]) -> Result<[u8; 32], JsError> {
    bytes
        .try_into()
        .map_err(|_| JsError::new("expected 32 bytes"))
}

#[wasm_bindgen]
pub fn open_value(dek: &[u8], sealed: &[u8], context: &[u8]) -> Result<Vec<u8>, JsError> {
    sym::open_value(&Dek(bytes32(dek)?), sealed, context).map_err(refused)
}

#[wasm_bindgen]
pub fn write_value(value: &[u8], context: &[u8]) -> Vec<u8> {
    let (dek, sealed) = new_dek_and_seal(value, context);
    [dek.0.as_slice(), &sealed].concat()
}

fn new_dek_and_seal(value: &[u8], context: &[u8]) -> (Dek, Vec<u8>) {
    let dek = Dek(sym::random_key(&mut rng()));
    let sealed = sym::seal_value(&dek, value, context);
    (dek, sealed)
}

#[cfg(feature = "wasm-p256")]
mod p256_side {
    use super::*;
    use crate::nist;
    use crate::nist_hpke::{self, Wrap};

    #[wasm_bindgen]
    pub fn p256_write(space: &[u8], value: &[u8], context: &[u8]) -> Result<Vec<u8>, JsError> {
        let space = nist::decode(space).map_err(refused)?;
        let (dek, sealed) = new_dek_and_seal(value, context);
        let wrap = nist_hpke::wrap_dek(&space, &dek, context, &mut rng());
        Ok([wrap.enc.as_slice(), &wrap.ct, &sealed].concat())
    }

    #[wasm_bindgen]
    pub fn p256_read(
        a: &[u8],
        space: &[u8],
        enc: &[u8],
        wrap_ct: &[u8],
        partial: &[u8],
        sealed: &[u8],
        context: &[u8],
    ) -> Result<Vec<u8>, JsError> {
        let a = nist::decode_scalar(&bytes32(a)?).map_err(refused)?;
        let space = nist::decode(space).map_err(refused)?;
        let wrap = Wrap {
            enc: enc.try_into().map_err(|_| refused(Refused::BadPoint))?,
            ct: wrap_ct.to_vec(),
        };
        #[cfg(feature = "wasm-p256-crate")]
        let dek = nist_hpke::open_with_crate(&a, &space, &wrap, partial, context);
        #[cfg(not(feature = "wasm-p256-crate"))]
        let dek = nist_hpke::open_by_hand(&a, &space, &wrap, partial, context);
        sym::open_value(&dek.map_err(refused)?, sealed, context).map_err(refused)
    }

    #[wasm_bindgen]
    pub fn p256_apply_delta(a: &[u8], delta: &[u8], commitment: &[u8]) -> Result<Vec<u8>, JsError> {
        let a = nist::decode_scalar(&bytes32(a)?).map_err(refused)?;
        let delta = nist::decode_scalar(&bytes32(delta)?).map_err(refused)?;
        let commitment = nist::decode(commitment).map_err(refused)?;
        Ok(nist::rotate_member(&a, &delta, &commitment)
            .map_err(refused)?
            .to_bytes()
            .to_vec())
    }
}

#[cfg(feature = "wasm-ristretto")]
mod ristretto_side {
    use super::*;
    use crate::ristretto::{self, Wrap};

    #[wasm_bindgen]
    pub fn ristretto_write(space: &[u8], value: &[u8], context: &[u8]) -> Result<Vec<u8>, JsError> {
        let space = ristretto::decode(space).map_err(refused)?;
        let (dek, sealed) = new_dek_and_seal(value, context);
        let wrap = ristretto::wrap_dek(&space, &dek, context, &mut rng());
        Ok([wrap.enc.as_slice(), &wrap.ct, &sealed].concat())
    }

    #[wasm_bindgen]
    pub fn ristretto_read(
        a: &[u8],
        space: &[u8],
        enc: &[u8],
        wrap_ct: &[u8],
        partial: &[u8],
        sealed: &[u8],
        context: &[u8],
    ) -> Result<Vec<u8>, JsError> {
        let a = ristretto::decode_scalar(&bytes32(a)?).map_err(refused)?;
        let space = ristretto::decode(space).map_err(refused)?;
        let wrap = Wrap {
            enc: bytes32(enc)?,
            ct: wrap_ct.to_vec(),
        };
        let dek = ristretto::open(&a, &space, &wrap, partial, context).map_err(refused)?;
        sym::open_value(&dek, sealed, context).map_err(refused)
    }

    #[wasm_bindgen]
    pub fn ristretto_apply_delta(
        a: &[u8],
        delta: &[u8],
        commitment: &[u8],
    ) -> Result<Vec<u8>, JsError> {
        let a = ristretto::decode_scalar(&bytes32(a)?).map_err(refused)?;
        let delta = ristretto::decode_scalar(&bytes32(delta)?).map_err(refused)?;
        let commitment = ristretto::decode(commitment).map_err(refused)?;
        Ok(ristretto::rotate_member(&a, &delta, &commitment)
            .map_err(refused)?
            .to_bytes()
            .to_vec())
    }
}

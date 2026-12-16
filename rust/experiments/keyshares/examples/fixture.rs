use keyshares::sym::{self, Dek};
use keyshares::{nist, nist_hpke, ristretto, rng};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn entry(fields: &[(&str, &[u8])]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("\"{k}\":\"{}\"", hex(v)))
        .collect();
    format!("{{{}}}", fields.join(","))
}

fn main() {
    let context = b"secret 7 version 3".as_slice();
    let value = b"postgres://user:hunter2@db".as_slice();
    let dek = Dek(sym::random_key(&mut rng()));
    let sealed = sym::seal_value(&dek, value, context);

    let (a, b) = (
        nist::random_scalar(&mut rng()),
        nist::random_scalar(&mut rng()),
    );
    let space = nist::public(&a) + nist::public(&b);
    let wrap = nist_hpke::wrap_dek(&space, &dek, context, &mut rng());
    let partial = nist_hpke::primary_partial(&b, &wrap.enc).unwrap();
    let rotation = nist::rotation(&mut rng());
    let p256 = entry(&[
        ("a", &a.to_bytes()),
        ("space", &nist::encode(&space)),
        ("enc", &wrap.enc),
        ("wrap_ct", &wrap.ct),
        ("partial", &partial),
        ("sealed", &sealed),
        ("context", context),
        ("value", value),
        ("delta", &rotation.delta.to_bytes()),
        ("commitment", &nist::encode(&rotation.commitment)),
    ]);

    let (a, b) = (
        ristretto::random_scalar(&mut rng()),
        ristretto::random_scalar(&mut rng()),
    );
    let space = ristretto::public(&a) + ristretto::public(&b);
    let wrap = ristretto::wrap_dek(&space, &dek, context, &mut rng());
    let partial = ristretto::primary_partial(&b, &wrap.enc).unwrap();
    let rotation = ristretto::rotation(&mut rng());
    let ristretto = entry(&[
        ("a", a.as_bytes()),
        ("space", &ristretto::encode(&space)),
        ("enc", &wrap.enc),
        ("wrap_ct", &wrap.ct),
        ("partial", &partial),
        ("sealed", &sealed),
        ("context", context),
        ("value", value),
        ("delta", rotation.delta.as_bytes()),
        ("commitment", &ristretto::encode(&rotation.commitment)),
    ]);
    println!("{{\"p256\":{p256},\"ristretto\":{ristretto}}}");
}
